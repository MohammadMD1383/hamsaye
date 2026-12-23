//! Connections between devices, and the conversation that keeps their logs equal.
use crate::{
    chat::{self, chat_kind, chat_state, entitled, missing, Ingest},
    crypto::{self, Key},
    db::{self, chat_vv, merge_vv, parse_vv, vv_exceeds},
    identity::{self, inbox_id},
    now,
    wire::*,
    Core, DEFAULT_PORT,
};
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use rand::{seq::SliceRandom, Rng};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::{
        atomic::{AtomicI64, AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpListener, TcpStream,
    },
    sync::{mpsc, Notify, Semaphore},
    time::timeout,
};

const NOISE: &str = "Noise_XXpsk0_25519_ChaChaPoly_BLAKE2s";
const MAX_FRAME: usize = 8 << 20;
const COURIER_DAYS: i64 = 14;
const COURIERS_PER_CHAT: usize = 3;

pub struct Reader {
    r: OwnedReadHalf,
    st: Arc<snow::StatelessTransportState>,
    n: u64,
    buf: Vec<u8>,
}
pub struct Writer {
    w: OwnedWriteHalf,
    st: Arc<snow::StatelessTransportState>,
    n: u64,
    out: Vec<u8>,
}

impl Reader {
    async fn fill(&mut self, need: usize) -> Result<()> {
        let mut ct = vec![];
        while self.buf.len() < need {
            let l = self.r.read_u16().await? as usize;
            ct.resize(l, 0);
            self.r.read_exact(&mut ct).await?;
            let at = self.buf.len();
            self.buf.resize(at + l, 0);
            let n = self.st.read_message(self.n, &ct, &mut self.buf[at..])?;
            self.n += 1;
            self.buf.truncate(at + n);
        }
        Ok(())
    }
    /// Next frame; frames from newer versions that this one cannot parse are skipped.
    pub async fn next(&mut self) -> Result<Frame> {
        loop {
            self.fill(4).await?;
            let l = u32::from_be_bytes(self.buf[..4].try_into()?) as usize;
            if l > MAX_FRAME {
                bail!("frame too large");
            }
            self.fill(4 + l).await?;
            let f = from_cbor::<Frame>(&self.buf[4..4 + l]);
            self.buf.drain(..4 + l);
            if self.buf.capacity() > 1 << 18 && self.buf.len() < 1 << 14 {
                self.buf.shrink_to(1 << 14);
            }
            match f {
                Ok(f) => return Ok(f),
                Err(e) => tracing::debug!("skipping unknown frame: {e}"),
            }
        }
    }
}

impl Writer {
    pub async fn send(&mut self, f: &Frame) -> Result<()> {
        let body = to_cbor(f);
        let mut pt = Vec::with_capacity(4 + body.len());
        pt.extend_from_slice(&(body.len() as u32).to_be_bytes());
        pt.extend_from_slice(&body);
        self.out.clear();
        for part in pt.chunks(65_519) {
            let at = self.out.len();
            self.out.resize(at + 2 + part.len() + 16, 0);
            let n = self.st.write_message(self.n, part, &mut self.out[at + 2..])?;
            self.n += 1;
            self.out[at..at + 2].copy_from_slice(&(n as u16).to_be_bytes());
        }
        self.w.write_all(&self.out).await?;
        if self.out.capacity() > 1 << 18 && self.out.len() < 1 << 14 {
            self.out = Vec::new();
        }
        Ok(())
    }
}

pub struct Secure {
    pub r: Reader,
    pub w: Writer,
    pub remote: String,
    pub hash: Vec<u8>,
}

/// Noise handshake. `mode`: M messages, F files, L linking. The team key is mixed in first, so strangers learn nothing.
pub async fn secure(mut s: TcpStream, initiator: bool, mode: u8, noise: &Key, psk: &Key) -> Result<Secure> {
    s.set_nodelay(true)?;
    if initiator {
        s.write_all(&[mode]).await?;
    }
    let prologue = [b"hamsaye1".as_slice(), &[mode]].concat();
    let b = snow::Builder::new(NOISE.parse()?).local_private_key(noise).prologue(&prologue).psk(0, psk);
    let mut hs = if initiator { b.build_initiator()? } else { b.build_responder()? };
    let (mut a, mut p) = (vec![0u8; 1024], vec![0u8; 1024]);
    while !hs.is_handshake_finished() {
        if hs.is_my_turn() {
            let n = hs.write_message(&[], &mut a)?;
            s.write_u16(n as u16).await?;
            s.write_all(&a[..n]).await?;
        } else {
            let n = s.read_u16().await? as usize;
            if n > 1024 {
                bail!("bad handshake");
            }
            s.read_exact(&mut a[..n]).await?;
            hs.read_message(&a[..n], &mut p)?;
        }
    }
    let hash = hs.get_handshake_hash().to_vec();
    let remote = hex::encode(hs.get_remote_static().ok_or_else(|| anyhow!("no remote key"))?);
    let st = Arc::new(hs.into_stateless_transport_mode()?);
    let (r, w) = s.into_split();
    Ok(Secure { r: Reader { r, st: st.clone(), n: 0, buf: vec![] }, w: Writer { w, st, n: 0, out: vec![] }, remote, hash })
}

pub struct Conn {
    pub id: u64,
    pub dev: String,
    pub user: String,
    pub initiator: String,
    pub addr: String,
    pub courier: bool,
    tx: mpsc::UnboundedSender<Frame>,
    last_rx: AtomicI64,
    have: Mutex<HashMap<String, VV>>,
    sent: Mutex<HashMap<String, (VV, i64)>>,
    sent_marks: Mutex<HashMap<String, String>>,
    carried: Mutex<HashMap<String, VV>>,
    pub presence: Mutex<String>,
    stop: Notify,
}

impl Conn {
    pub fn send(&self, f: Frame) {
        let _ = self.tx.send(f);
    }
    pub fn push_env(&self, chat: &str, env: &Env) {
        let mut h = self.have.lock();
        let top = h.entry(chat.into()).or_default().entry(env.h.dev.clone()).or_insert(0);
        if *top < env.h.seq {
            // if the peer turns out to be further behind it answers with what it has, and gets the rest
            if *top + 1 == env.h.seq {
                *top = env.h.seq;
            }
            self.send(Frame::Envs { chat: chat.into(), items: vec![env.clone()], more: false });
        }
    }
    pub fn close(&self) {
        self.stop.notify_one();
    }
    pub fn close_soon(self: &Arc<Self>) {
        let c = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            c.close();
        });
    }
}

struct Cand {
    dev: Option<String>,
    fails: u32,
    next: i64,
    busy: bool,
}

pub struct Net {
    conns: Mutex<HashMap<String, Arc<Conn>>>,
    cands: Mutex<HashMap<String, Cand>>,
    due: Mutex<HashMap<String, i64>>,
    later: Mutex<Vec<(i64, String, String)>>,
    pub presence: Mutex<String>,
    /// something new is due: work through it now
    poke: Notify,
    /// somebody new was seen: try to reach them now
    pub(crate) dial_now: Notify,
    ids: AtomicU64,
    /// devices seen in linking mode: address -> last seen
    pub linkable: Mutex<HashMap<String, i64>>,
}
impl Default for Net {
    fn default() -> Self {
        Net {
            conns: Default::default(),
            cands: Default::default(),
            due: Default::default(),
            later: Default::default(),
            presence: Mutex::new("on".into()),
            poke: Notify::new(),
            dial_now: Notify::new(),
            ids: AtomicU64::new(1),
            linkable: Default::default(),
        }
    }
}

impl Net {
    pub fn all(&self) -> Vec<Arc<Conn>> {
        self.conns.lock().values().cloned().collect()
    }
    pub fn get(&self, dev: &str) -> Option<Arc<Conn>> {
        self.conns.lock().get(dev).cloned()
    }
    pub fn of_user(&self, user: &str) -> Vec<Arc<Conn>> {
        self.conns.lock().values().filter(|c| c.user == user).cloned().collect()
    }
    pub fn broadcast(&self, f: &Frame, except: Option<&str>) {
        for c in self.conns.lock().values() {
            if Some(c.dev.as_str()) != except {
                c.send(f.clone());
            }
        }
    }
    pub fn close_all(&self) {
        for c in self.conns.lock().values() {
            c.close();
        }
    }
    pub fn online_users(&self) -> HashMap<String, String> {
        let rank = |s: &str| match s { "on" => 3, "dnd" => 2, _ => 1 };
        let mut m: HashMap<String, String> = HashMap::new();
        for c in self.conns.lock().values() {
            let p = c.presence.lock().clone();
            let e = m.entry(c.user.clone()).or_insert_with(|| p.clone());
            if rank(&p) > rank(e) {
                *e = p;
            }
        }
        m
    }
    /// Someone may be reachable at this address.
    pub fn candidate(&self, addr: &str, dev: Option<&str>, fresh: bool) {
        let mut m = self.cands.lock();
        if m.len() > 5000 && !m.contains_key(addr) {
            return;
        }
        let e = m.entry(addr.into()).or_insert(Cand { dev: None, fails: 0, next: 0, busy: false });
        if dev.is_some() {
            e.dev = dev.map(Into::into);
        }
        if fresh && e.fails > 0 {
            e.fails = 0;
            e.next = e.next.min(now() + 500);
        }
        self.dial_now.notify_one();
    }
}

pub fn own_addrs() -> Vec<String> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(v) if !v.is_link_local() => Some(v.to_string()),
            _ => None,
        })
        .collect()
}

pub fn call_id(ev: &Value) -> String {
    serde_json::from_str::<Value>(ev["data"].as_str().unwrap_or("")).unwrap_or_default()["id"].as_str().unwrap_or("").into()
}

pub async fn spawn(core: Arc<Core>) -> Result<()> {
    let want = core.cfg.port;
    let mut l = None;
    for p in if want == 0 { vec![0] } else { (want..want.saturating_add(20)).chain([0]).collect() } {
        if let Ok(x) = TcpListener::bind(("0.0.0.0", p)).await {
            l = Some(x);
            break;
        }
    }
    let l = l.context("no free network port")?;
    core.p2p_port.store(l.local_addr()?.port(), Ordering::Relaxed);
    {
        let c = core.db.lock();
        let mut q = c.prepare("SELECT dev,addrs FROM devices WHERE revoked IS NULL AND addrs<>'[]'")?;
        let v: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (d, a) in v {
            for a in serde_json::from_str::<Vec<String>>(&a).unwrap_or_default() {
                core.net.candidate(&a, Some(&d), false);
            }
        }
        for a in serde_json::from_str::<Vec<String>>(&db::kv_get(&c, "manual")?.unwrap_or_default()).unwrap_or_default() {
            core.net.candidate(&a, None, false);
        }
    }
    let c = core.clone();
    let accept = tokio::spawn(async move {
        let gate = Arc::new(Semaphore::new(128));
        while !c.stopped.load(Ordering::Relaxed) {
            let Ok((s, addr)) = l.accept().await else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let Ok(permit) = gate.clone().try_acquire_owned() else { continue };
            let c = c.clone();
            tokio::spawn(async move {
                if let Err(e) = c.accept(s, addr, permit).await {
                    tracing::debug!("incoming {addr}: {e:#}");
                }
            });
        }
    });
    let t = tokio::spawn(ticker(core.clone()));
    let d = tokio::spawn(dialer(core.clone()));
    core.tasks.lock().extend([accept, t, d]);
    Ok(())
}

async fn ticker(core: Arc<Core>) {
    let (mut second, mut ping, mut repair) = (0i64, now() + 8_000, now() + 60_000);
    while !core.stopped.load(Ordering::Relaxed) {
        // sleep until something is due, so an idle phone stays idle
        let next = {
            let a = core.net.due.lock().values().min().copied();
            let b = core.net.later.lock().iter().map(|x| x.0).min();
            a.into_iter().chain(b).min().unwrap_or(i64::MAX).min(now() + 1000)
        };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis((next - now()).clamp(5, 1000) as u64)) => {}
            _ = core.net.poke.notified() => continue,
        }
        let t = now();
        let due: Vec<String> = {
            let mut d = core.net.due.lock();
            let v: Vec<String> = d.iter().filter(|(_, at)| **at <= t).map(|(k, _)| k.clone()).collect();
            v.iter().for_each(|k| {
                d.remove(k);
            });
            v
        };
        for chat in due {
            if let Err(e) = core.announce(&chat) {
                tracing::debug!("announce: {e:#}");
            }
        }
        let later: Vec<(i64, String, String)> = {
            let mut l = core.net.later.lock();
            let (a, b) = l.drain(..).partition(|x| x.0 <= t);
            *l = b;
            a
        };
        for (_, dev, chat) in later {
            if let Some(conn) = core.net.get(&dev) {
                let _ = core.send_missing(&conn, &chat);
            }
        }
        if core.me.read().is_none() {
            continue;
        }
        if t >= second {
            second = t + 1000;
            if let Err(e) = core.sweep() {
                tracing::warn!("sweep: {e:#}");
            }
        }
        if t >= ping {
            ping = t + 8_000;
            for c in core.net.all() {
                if t - c.last_rx.load(Ordering::Relaxed) > 25_000 {
                    c.close();
                } else {
                    c.send(Frame::Ping);
                    let _ = core.offer_carried(&c);
                }
            }
        }
        if t >= repair {
            repair = t + 60_000;
            // background repair: compare everything with two random neighbours
            let mut v = core.net.all();
            v.shuffle(&mut rand::thread_rng());
            for c in v.iter().take(2) {
                let _ = core.greet(c);
            }
            let _ = core.courier_expire();
        }
    }
}

async fn dialer(core: Arc<Core>) {
    while !core.stopped.load(Ordering::Relaxed) {
        let wait = core.net.cands.lock().values().filter(|c| !c.busy).map(|c| c.next).filter(|n| *n > now()).min().unwrap_or(i64::MAX);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(wait.saturating_sub(now()).clamp(50, 2000) as u64)) => {}
            _ = core.net.dial_now.notified() => {}
        }
        let Some(me) = core.me.read().clone() else { continue };
        let t = now();
        let online: HashSet<String> = core.net.conns.lock().keys().cloned().collect();
        let go: Vec<(String, Option<String>)> = {
            let mut m = core.net.cands.lock();
            m.iter_mut()
                .filter(|(_, c)| !c.busy && c.next <= t && c.dev.as_ref().map_or(true, |d| d != &me.dev && !online.contains(d)))
                .take(32)
                .filter_map(|(a, c)| {
                    // both sides usually discover each other at once; let one of them go first
                    if c.fails == 0 && c.next == 0 && c.dev.as_ref().map_or(false, |d| d < &me.dev) {
                        c.next = t + 2500;
                        return None;
                    }
                    c.busy = true;
                    Some((a.clone(), c.dev.clone()))
                })
                .collect()
        };
        for (addr, _) in go {
            let core = core.clone();
            tokio::spawn(async move {
                let r = core.dial(&addr).await;
                let mut m = core.net.cands.lock();
                if let Some(c) = m.get_mut(&addr) {
                    c.busy = false;
                    match r {
                        Ok(dev) => {
                            c.dev = Some(dev);
                            c.fails = 0;
                            c.next = now() + 1000 + rand::thread_rng().gen_range(0..1500);
                        }
                        Err(e) => {
                            tracing::trace!("dial {addr}: {e:#}");
                            c.fails = (c.fails + 1).min(6);
                            c.next = now() + (1000i64 << c.fails) + rand::thread_rng().gen_range(0..1000);
                        }
                    }
                }
            });
        }
    }
}

impl Core {
    pub fn team_psk(&self) -> Key {
        let t = db::kv_get(&self.db.lock(), "team").ok().flatten().unwrap_or_default();
        crypto::derive("hamsaye 2026 team key v1", t.as_bytes())
    }

    pub fn set_team(self: &Arc<Self>, key: &str) -> Result<()> {
        db::kv_set(&self.db.lock(), "team", key.trim())?;
        self.net.close_all();
        for c in self.net.cands.lock().values_mut() {
            c.next = 0;
            c.fails = 0;
        }
        self.net.dial_now.notify_one();
        Ok(())
    }

    /// The network changed or the device woke up: drop dead connections and look for everyone again.
    pub fn wake(&self) {
        let t = now();
        for c in self.net.all() {
            if t - c.last_rx.load(Ordering::Relaxed) > 20_000 {
                c.close();
            } else {
                c.send(Frame::Ping);
            }
        }
        for c in self.net.cands.lock().values_mut() {
            c.next = c.next.min(t);
            c.fails = 0;
        }
        self.net.dial_now.notify_one();
    }

    pub async fn connect_tcp(addr: &str) -> Result<TcpStream> {
        Ok(timeout(Duration::from_secs(4), TcpStream::connect(addr)).await.context("timed out")??)
    }

    async fn dial(self: &Arc<Self>, addr: &str) -> Result<String> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let s = Self::connect_tcp(addr).await?;
        let sec = timeout(Duration::from_secs(8), secure(s, true, b'M', &me.noise_key(), &self.team_psk())).await.context("handshake timed out")??;
        self.run(sec, addr.into(), true).await
    }

    async fn accept(self: Arc<Self>, mut s: TcpStream, addr: SocketAddr, permit: tokio::sync::OwnedSemaphorePermit) -> Result<()> {
        let mode = timeout(Duration::from_secs(5), s.read_u8()).await??;
        if mode == b'L' {
            return timeout(Duration::from_secs(20), self.link_serve(s)).await?;
        }
        let me = self.me.read().clone().ok_or_else(|| anyhow!("not set up yet"))?;
        if mode != b'M' && mode != b'F' {
            bail!("unknown protocol");
        }
        let sec = timeout(Duration::from_secs(8), secure(s, false, mode, &me.noise_key(), &self.team_psk())).await.context("handshake timed out")??;
        drop(permit);
        if mode == b'F' {
            return self.serve_file(sec).await;
        }
        self.run(sec, addr.to_string(), false).await.map(|_| ())
    }

    fn hello(&self) -> Result<Frame> {
        let c = self.db.lock();
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let (_, rec) = identity::current_user(&c, &me.user)?.ok_or_else(|| anyhow!("no record"))?;
        let map = |sql: &str| -> Result<HashMap<String, i64>> {
            let mut q = c.prepare_cached(sql)?;
            let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(v)
        };
        let profile: Option<Vec<u8>> = c.query_row("SELECT rec FROM profiles WHERE user=?", [&me.user], |r| r.get(0)).ok();
        let courier = db::kv_get(&c, "settings")?.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).map_or(true, |s| s["courier"] != false);
        Ok(Frame::Hello {
            proto: PROTO,
            dev: me.dev,
            rec,
            profile: profile.map(|p| from_cbor(&p)).transpose()?,
            port: self.p2p_port.load(Ordering::Relaxed),
            addrs: own_addrs(),
            courier,
            users: map("SELECT user,ver FROM users")?,
            profiles: map("SELECT user,ts FROM profiles")?,
            presence: self.net.presence.lock().clone(),
        })
    }

    /// Owns one connection until it ends. Returns the device id once the peer has proved who it is.
    async fn run(self: &Arc<Self>, sec: Secure, addr: String, initiator: bool) -> Result<String> {
        let Secure { mut r, mut w, remote, .. } = sec;
        w.send(&self.hello()?).await?;
        let Frame::Hello { proto: _, dev, rec, profile, port, addrs, courier, users, profiles, presence } = timeout(Duration::from_secs(10), r.next()).await.context("no greeting")?? else { bail!("expected a greeting") };
        let body = rec.open_user()?;
        let me = self.my_dev();
        if dev == me {
            // our own address: never dial it again
            return Ok(dev);
        }
        let cert = body.devices.iter().find(|d| d.id == dev).ok_or_else(|| anyhow!("device not in its own record"))?;
        if cert.noise != remote {
            bail!("connection key does not belong to the device");
        }
        self.write(|c, fx| {
            self.apply_user(c, fx, &rec)?;
            if let Some(p) = &profile {
                let _ = self.apply_profile(c, fx, p);
            }
            Ok(())
        })?;
        let known = db::device_user(&self.db.lock(), &dev)?;
        match known {
            Some((u, None)) if u == body.user => {}
            Some((u, Some(_))) => {
                // removed device: hand it the proof so it can clean up after itself
                let cur = identity::current_user(&self.db.lock(), &u)?;
                if let Some((_, s)) = cur {
                    w.send(&Frame::Users(vec![s])).await?;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                bail!("device was removed");
            }
            _ => bail!("device belongs to someone else"),
        }
        let ip = addr.rsplit_once(':').map_or(addr.as_str(), |x| x.0).to_string();
        // an address that we dialled ourselves works as it is, even when a router forwards it from another port
        let mut reach: Vec<String> = vec![if initiator { addr.clone() } else { format!("{ip}:{port}") }];
        reach.extend(addrs.iter().filter(|a| a.parse::<std::net::Ipv4Addr>().is_ok()).take(8).map(|a| format!("{a}:{port}")));
        reach.dedup();
        self.db.lock().execute("UPDATE devices SET seen=?, addrs=? WHERE dev=?", params![now(), serde_json::to_string(&reach)?, dev])?;
        self.net.candidate(&reach[0], Some(&dev), true);

        let (tx, mut rx) = mpsc::unbounded_channel::<Frame>();
        let conn = Arc::new(Conn {
            id: self.net.ids.fetch_add(1, Ordering::Relaxed),
            dev: dev.clone(),
            user: body.user.clone(),
            initiator: if initiator { me.clone() } else { dev.clone() },
            addr: reach[0].clone(),
            courier,
            tx,
            last_rx: AtomicI64::new(now()),
            have: Default::default(),
            sent: Default::default(),
            sent_marks: Default::default(),
            carried: Default::default(),
            presence: Mutex::new(presence),
            stop: Notify::new(),
        });
        {
            let mut m = self.net.conns.lock();
            if let Some(old) = m.get(&dev) {
                let keep_old = old.initiator != conn.initiator && old.initiator < conn.initiator && now() - old.last_rx.load(Ordering::Relaxed) < 20_000;
                if keep_old {
                    return Ok(dev);
                }
                old.close();
            }
            m.insert(dev.clone(), conn.clone());
        }
        self.emit(json!({"ev":"people"}));
        self.introduce(&conn, users, profiles)?;
        self.greet(&conn)?;

        let writer = tokio::spawn(async move {
            while let Some(f) = rx.recv().await {
                if timeout(Duration::from_secs(30), w.send(&f)).await.map_or(true, |r| r.is_err()) {
                    break;
                }
            }
        });
        let res: Result<()> = loop {
            tokio::select! {
                _ = conn.stop.notified() => break Ok(()),
                f = r.next() => match f {
                    Ok(f) => {
                        conn.last_rx.store(now(), Ordering::Relaxed);
                        if let Err(e) = self.handle(&conn, f) {
                            tracing::debug!("from {}: {e:#}", &conn.dev[..8]);
                        }
                    }
                    Err(e) => break Err(e),
                },
            }
        };
        writer.abort();
        {
            let mut m = self.net.conns.lock();
            if m.get(&dev).map_or(false, |c| c.id == conn.id) {
                m.remove(&dev);
                self.net.dial_now.notify_one();
            }
        }
        let _ = self.db.lock().execute("UPDATE devices SET seen=? WHERE dev=?", params![now(), dev]);
        self.emit(json!({"ev":"people"}));
        if let Err(e) = res {
            tracing::debug!("connection to {} ended: {e}", &dev[..8]);
        }
        Ok(dev)
    }

    /// People, rooms and addresses first: log entries can only be checked against known devices.
    fn introduce(&self, conn: &Conn, users: HashMap<String, i64>, profiles: HashMap<String, i64>) -> Result<()> {
        let c = self.db.lock();
        let blobs = |sql: &str, skip: &HashMap<String, i64>, always: &str| -> Result<Vec<Signed>> {
            let mut q = c.prepare_cached(sql)?;
            let mut rows = q.query([])?;
            let mut v = vec![];
            while let Some(r) = rows.next()? {
                let u: String = r.get(0)?;
                if u == always || skip.get(&u).map_or(true, |t| *t < r.get::<_, i64>(1).unwrap_or(0)) {
                    v.push(from_cbor(&r.get::<_, Vec<u8>>(2)?)?);
                }
            }
            Ok(v)
        };
        let mut us = blobs("SELECT user,ver,rec FROM user_old", &HashMap::new(), "")?;
        us.extend(blobs("SELECT user,ver,rec FROM users", &users, &conn.user)?);
        for part in us.chunks(100) {
            conn.send(Frame::Users(part.to_vec()));
        }
        for part in blobs("SELECT user,ts,rec FROM profiles", &profiles, "")?.chunks(20) {
            conn.send(Frame::Profiles(part.to_vec()));
        }
        for part in blobs("SELECT chat,ts,rec FROM rooms", &HashMap::new(), "")?.chunks(20) {
            conn.send(Frame::Rooms(part.to_vec()));
        }
        drop(c);
        let peers: Vec<(String, Vec<String>)> = self.net.all().iter().filter(|x| x.dev != conn.dev).map(|x| (x.dev.clone(), vec![x.addr.clone()])).collect();
        for x in self.net.all() {
            if x.dev != conn.dev {
                x.send(Frame::Peers(vec![(conn.dev.clone(), vec![conn.addr.clone()])]));
            }
        }
        if !peers.is_empty() {
            conn.send(Frame::Peers(peers));
        }
        Ok(())
    }

    /// Tells a person what we still hold for them. They ask for it, or answer that they already have it.
    fn offer_carried(&self, conn: &Conn) -> Result<()> {
        let c = self.db.lock();
        let mut q = c.prepare_cached("SELECT DISTINCT chat FROM carry_to WHERE user=?")?;
        let v: Vec<String> = q.query_map([&conn.user], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for chat in v {
            conn.send(Frame::Have { vv: carry_vv(&c, &chat)?, chat, marks: String::new(), now: true });
        }
        Ok(())
    }

    /// Compares every chat we share with this peer.
    pub fn greet(self: &Arc<Self>, conn: &Arc<Conn>) -> Result<()> {
        let me = self.my_user();
        let mut push = vec![];
        {
            let c = self.db.lock();
            let mut chats: Vec<(String, String)> = {
                let mut q = c.prepare_cached("SELECT chat,kind FROM chats ORDER BY last_ts DESC")?;
                let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                v
            };
            // invitations first, they explain everything that follows
            chats.sort_by_key(|x| x.1 != "inbox");
            for (chat, _) in chats {
                if entitled(&c, &chat, &conn.user, &me)? || chat == inbox_id(&me) {
                    let vv = chat_vv(&c, &chat)?;
                    let marks = if chat == inbox_id(&me) && conn.user != me { String::new() } else { self.marks_digest(&c, &chat)? };
                    conn.sent.lock().insert(chat.clone(), (vv.clone(), now()));
                    conn.send(Frame::Have { chat: chat.clone(), vv, marks, now: true });
                    let want: Vec<String> = {
                        let mut q = c.prepare_cached("SELECT id FROM envs WHERE chat=? AND dec=3 AND (exp IS NULL OR exp>?) AND NOT EXISTS(SELECT 1 FROM ops WHERE target=envs.id AND json LIKE '%\"t\":\"del\"%') LIMIT 100")?;
                        let v = q.query_map(params![chat, now()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                        v
                    };
                    if !want.is_empty() {
                        conn.send(Frame::Want { chat: chat.clone(), ids: want });
                    }
                } else {
                    push.push(chat);
                }
            }
        }
        self.offer_carried(conn)?;
        let ask = {
            let c = self.db.lock();
            match db::kv_get(&c, "restored")? {
                Some(t) if now() - t.parse().unwrap_or(0) < 30 * 86_400_000 => {
                    let mut q = c.prepare_cached("SELECT chat FROM chats")?;
                    let v: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                    Some(v)
                }
                _ => None,
            }
        };
        if let Some(known) = ask {
            conn.send(Frame::Rejoin { known });
        }
        if conn.courier {
            for chat in push {
                self.courier_push(&chat)?;
            }
        }
        Ok(())
    }

    pub fn announce_soon(&self, chat: &str) {
        let at = now() + rand::thread_rng().gen_range(30..180);
        self.net.due.lock().entry(chat.into()).or_insert(at);
        self.net.poke.notify_one();
    }

    pub fn announce_new(self: &Arc<Self>, chat: &str) {
        let vv = chat_vv(&self.db.lock(), chat).unwrap_or_default();
        self.net.broadcast(&Frame::Have { chat: chat.into(), vv, marks: String::new(), now: true }, None);
    }

    /// Tells others how far we are. In big groups only the authors, my own devices and a few random members hear it.
    fn announce(self: &Arc<Self>, chat: &str) -> Result<()> {
        let me = self.my_user();
        {
            let c = self.db.lock();
            let Some((kind, _)) = chat_kind(&c, chat)? else { return Ok(()) };
            let mut t: Vec<Arc<Conn>> = vec![];
            for x in self.net.all() {
                if entitled(&c, chat, &x.user, &me)? || (kind == "inbox" && chat == inbox_id(&me)) {
                    t.push(x);
                }
            }
            if t.len() > 12 {
                let authors: HashSet<String> = {
                    let mut q = c.prepare_cached("SELECT dev FROM msgs WHERE chat=? ORDER BY ts DESC LIMIT 20")?;
                    let v = q.query_map([chat], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                    v
                };
                t.shuffle(&mut rand::thread_rng());
                let mut extra = 3;
                t.retain(|x| x.user == me || authors.contains(&x.dev) || {
                    extra -= 1;
                    extra >= 0
                });
            }
            if !t.is_empty() {
                let vv = chat_vv(&c, chat)?;
                let mark = self.own_mark(&c, chat)?;
                for x in t {
                    x.sent.lock().insert(chat.into(), (vv.clone(), now()));
                    x.send(Frame::Have { chat: chat.into(), vv: vv.clone(), marks: String::new(), now: false });
                    x.send(Frame::Marks { items: vec![mark.clone()] });
                }
            }
        }
        self.courier_push(chat)
    }

    fn send_missing(&self, conn: &Conn, chat: &str) -> Result<()> {
        let have = conn.have.lock().get(chat).cloned().unwrap_or_default();
        let c = self.db.lock();
        if !entitled(&c, chat, &conn.user, &self.my_user())? {
            return Ok(());
        }
        let (items, more) = missing(&c, chat, &have)?;
        if items.is_empty() {
            return Ok(());
        }
        {
            let mut h = conn.have.lock();
            let v = h.entry(chat.into()).or_default();
            for e in &items {
                let t = v.entry(e.h.dev.clone()).or_insert(0);
                *t = (*t).max(e.h.seq);
            }
        }
        conn.send(Frame::Envs { chat: chat.into(), items, more });
        Ok(())
    }

    fn send_have(&self, conn: &Conn, chat: &str) -> Result<()> {
        let vv = chat_vv(&self.db.lock(), chat)?;
        conn.sent.lock().insert(chat.into(), (vv.clone(), now()));
        conn.send(Frame::Have { chat: chat.into(), vv, marks: String::new(), now: true });
        Ok(())
    }

    fn handle(self: &Arc<Self>, conn: &Arc<Conn>, f: Frame) -> Result<()> {
        let me = self.my_user();
        match f {
            Frame::Ping => conn.send(Frame::Pong),
            Frame::Users(v) => {
                for r in v {
                    // one bad record must not hide the others
                    if let Err(e) = self.write(|c, fx| self.apply_user(c, fx, &r)) {
                        tracing::debug!("record refused: {e:#}");
                    }
                }
            }
            Frame::Profiles(v) => {
                let mut fresh = vec![];
                self.write(|c, fx| {
                    for r in v {
                        if self.apply_profile(c, fx, &r).unwrap_or(false) {
                            fresh.push(r);
                        }
                    }
                    Ok(())
                })?;
                if !fresh.is_empty() {
                    self.net.broadcast(&Frame::Profiles(fresh), Some(&conn.dev));
                }
            }
            Frame::Rooms(v) => {
                let mut fresh = vec![];
                self.write(|c, fx| {
                    for r in v {
                        if self.apply_room(c, fx, &r).unwrap_or(false) {
                            fresh.push(r);
                        }
                    }
                    Ok(())
                })?;
                if !fresh.is_empty() {
                    self.net.broadcast(&Frame::Rooms(fresh), Some(&conn.dev));
                }
            }
            Frame::Peers(v) => {
                for (d, addrs) in v.into_iter().take(1000) {
                    for a in addrs.into_iter().take(4) {
                        if a.parse::<SocketAddr>().is_ok() {
                            self.net.candidate(&a, Some(&d), true);
                        }
                    }
                }
            }
            Frame::Have { chat, vv, marks, now: at_once } => {
                self.serve_carry(conn, &chat, &vv)?;
                let (known, ok, mine) = {
                    let c = self.db.lock();
                    (chat_kind(&c, &chat)?.is_some(), entitled(&c, &chat, &conn.user, &me)?, chat_vv(&c, &chat)?)
                };
                if !known {
                    return Ok(());
                }
                conn.have.lock().insert(chat.clone(), vv.clone());
                if !ok && !vv.is_empty() {
                    // a courier asks what is left to deliver; our earlier answer may have been lost with the connection.
                    // Say no more than it already knows.
                    let have: VV = vv.iter().filter_map(|(d, s)| mine.get(d).map(|m| (d.clone(), *s.min(m)))).collect();
                    let said = format!("{have:?}");
                    if conn.sent_marks.lock().insert(format!("courier:{chat}"), said.clone()) != Some(said) {
                        conn.send(Frame::Have { chat: chat.clone(), vv: have, marks: String::new(), now: true });
                    }
                }
                if ok && vv_exceeds(&mine, &vv) {
                    if at_once {
                        self.send_missing(conn, &chat)?;
                    } else {
                        // the author is probably already sending it; step in only if it is still missing shortly
                        let at = now() + rand::thread_rng().gen_range(300..900);
                        self.net.later.lock().push((at, conn.dev.clone(), chat.clone()));
                        self.net.poke.notify_one();
                    }
                }
                if vv_exceeds(&vv, &mine) {
                    let recently = conn.sent.lock().get(&chat).map_or(false, |(v, t)| *v == mine && now() - t < 3000);
                    if !recently || !at_once {
                        self.send_have(conn, &chat)?;
                    }
                }
                if ok && !marks.is_empty() {
                    let c = self.db.lock();
                    let d = self.marks_digest(&c, &chat)?;
                    if d != marks && conn.sent_marks.lock().insert(chat.clone(), d.clone()) != Some(d) {
                        let mut q = c.prepare_cached("SELECT rec FROM marks WHERE chat=? AND rec IS NOT NULL")?;
                        let v: Vec<Vec<u8>> = q.query_map([&chat], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                        for part in v.chunks(200) {
                            conn.send(Frame::Marks { items: part.iter().filter_map(|b| from_cbor(b).ok()).collect() });
                        }
                    }
                }
            }
            Frame::Envs { chat, items, more } => {
                let mut again = more;
                {
                    let mut h = conn.have.lock();
                    let v = h.entry(chat.clone()).or_default();
                    for e in &items {
                        let t = v.entry(e.h.dev.clone()).or_insert(0);
                        *t = (*t).max(e.h.seq);
                    }
                }
                let mut stuck = false;
                self.write(|c, fx| {
                    for e in &items {
                        if e.h.chat != chat {
                            bail!("mixed batch");
                        }
                        match self.ingest(c, fx, e) {
                            Ok(Ingest::Gap) => again = true,
                            Ok(_) => {}
                            Err(e) => {
                                stuck = true;
                                tracing::debug!("entry refused: {e:#}");
                            }
                        }
                    }
                    Ok(())
                })?;
                // a courier only learns from our answer that it can let go of these
                let courier = !entitled(&self.db.lock(), &chat, &conn.user, &me)?;
                if again && !stuck || courier {
                    // two devices can connect to each other twice; answer on the connection that stays
                    match self.net.get(&conn.dev) {
                        Some(live) => self.send_have(&live, &chat)?,
                        None => self.send_have(conn, &chat)?,
                    }
                }
            }
            Frame::Marks { items } => self.write(|c, fx| {
                for m in &items {
                    if let Err(e) = self.apply_mark(c, fx, m) {
                        tracing::debug!("receipt refused: {e:#}");
                    }
                }
                Ok(())
            })?,
            Frame::Want { chat, ids } => {
                let c = self.db.lock();
                if entitled(&c, &chat, &conn.user, &me)? {
                    let mut items = vec![];
                    for i in ids.iter().take(100) {
                        items.extend(chat::env_by_id(&c, &chat, i)?.filter(|e| e.ct.is_some()));
                    }
                    if !items.is_empty() {
                        conn.send(Frame::Envs { chat, items, more: false });
                    }
                }
            }
            Frame::Carry { chat, to, items } => self.accept_carry(conn, &chat, to, items)?,
            Frame::Carried { chat, vv } => {
                merge_vv(conn.carried.lock().entry(chat.clone()).or_default(), &vv);
                let c = self.db.lock();
                for (d, s) in &vv {
                    c.execute("INSERT INTO carried(chat,dev,seq) VALUES(?1,?2,?3) ON CONFLICT(chat,dev) DO UPDATE SET seq=max(seq,?3)", params![chat, d, *s as i64])?;
                }
                drop(c);
                self.emit(json!({"ev":"marks","chat":chat}));
            }
            Frame::Rejoin { known } => {
                let known: HashSet<String> = known.into_iter().collect();
                self.write(|c, fx| {
                    let all: Vec<(String, String)> = {
                        let mut q = c.prepare_cached("SELECT chat,kind FROM chats WHERE kind IN ('dm','group','channel','public')")?;
                        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                        v
                    };
                    for (chat, kind) in all {
                        let member = if kind == "dm" { entitled(c, &chat, &conn.user, "")? } else { chat_state(c, &chat)?.members.contains_key(&conn.user) };
                        if member && !known.contains(&chat) {
                            self.invite(c, fx, &chat, &[conn.user.clone()])?;
                        }
                    }
                    Ok(())
                })?;
            }
            Frame::Typing { chat, on } => {
                if entitled(&self.db.lock(), &chat, &conn.user, &me)? {
                    self.emit(json!({"ev":"typing","chat":chat,"user":conn.user,"on":on}));
                }
            }
            Frame::Presence(p) => {
                *conn.presence.lock() = p.chars().take(8).collect();
                self.emit(json!({"ev":"people"}));
            }
            Frame::Signal { data } => {
                if data.len() < 200_000 && !db::state_get(&self.db.lock(), &format!("block:{}", conn.user))?.map_or(false, |v| v == true) {
                    self.on_signal(&conn.user, &conn.dev, data);
                }
            }
            Frame::FileWho { root } => self.file_who(conn, root)?,
            Frame::FileHas { root, bits } => self.file_has(&conn.dev, root, bits),
            _ => {}
        }
        Ok(())
    }

    // ---- calls ----

    /// Hands a call set-up message to the interface. If none is open the call still rings:
    /// a notification goes out, and the messages wait for the window it opens.
    fn on_signal(&self, user: &str, dev: &str, data: String) {
        let ev = json!({"ev":"signal","user":user,"dev":dev,"data":data});
        let d: Value = serde_json::from_str(&data).unwrap_or_default();
        let id = d["id"].as_str().unwrap_or("").to_string();
        {
            let mut r = self.ringing.lock();
            match d["k"].as_str() {
                Some("offer") => *r = vec![(now(), ev.clone())],
                Some("ice") if r.first().map_or(false, |(_, o)| call_id(o) == id) && r.len() < 100 => r.push((now(), ev.clone())),
                Some("end" | "taken") if r.first().map_or(false, |(_, o)| call_id(o) == id) => r.clear(),
                _ => {}
            }
        }
        let seen = self.focused.lock().values().any(|f| f.is_some());
        if d["k"] == "offer" && !seen && self.settings()["notify"] != false {
            let name: String = self.db.lock().query_row("SELECT name FROM profiles WHERE user=?", [user], |r| r.get(0)).unwrap_or_default();
            let text = match (self.persian(), d["video"] == true) {
                (true, false) => "تماس صوتی",
                (true, true) => "تماس تصویری",
                (false, false) => "is calling you",
                (false, true) => "is calling you with video",
            };
            self.shell.read().clone().notify(&name, text, &crate::identity::dm_id(&self.my_user(), user));
        }
        self.emit(ev);
    }

    // ---- couriers ----

    /// If someone who should get this chat is away, leave sealed copies with a few colleagues who are here.
    fn courier_push(self: &Arc<Self>, chat: &str) -> Result<()> {
        let me = self.my_user();
        let conns = self.net.all();
        if conns.is_empty() {
            return Ok(());
        }
        let c = self.db.lock();
        let Some((kind, peer)) = chat_kind(&c, chat)? else { return Ok(()) };
        let people: Vec<String> = match kind.as_str() {
            "dm" | "inbox" if peer.as_deref() != Some(&me) => peer.into_iter().collect(),
            "group" | "channel" | "public" => chat_state(&c, chat)?.members.into_keys().filter(|u| u != &me).collect(),
            _ => return Ok(()),
        };
        let here: HashSet<&str> = conns.iter().map(|x| x.user.as_str()).collect();
        // the invitation must be with the courier before anything that depends on it counts as handed over
        if kind != "inbox" {
            let away: Vec<String> = people.iter().filter(|u| !here.contains(u.as_str())).map(|u| inbox_id(u)).collect();
            drop(c);
            for i in away {
                self.courier_push(&i)?;
            }
        } else {
            drop(c);
        }
        let c = self.db.lock();
        let relays = conns.iter().filter(|x| people.contains(&x.user) || x.user == me).count();
        if kind != "inbox" && relays >= 2 {
            return Ok(());
        }
        let mine = chat_vv(&c, chat)?;
        let (mut away, mut base): (Vec<String>, Option<VV>) = (vec![], None);
        for u in people.iter().filter(|u| !here.contains(u.as_str())) {
            let mut got = VV::new();
            let mut q = c.prepare_cached("SELECT vv FROM marks WHERE chat=? AND user=?")?;
            let mut rows = q.query([chat, u])?;
            while let Some(r) = rows.next()? {
                merge_vv(&mut got, &parse_vv(&r.get::<_, String>(0)?));
            }
            // nobody needs their own words carried back to them
            for (d, n) in &mine {
                if db::device_user(&c, d)?.map_or(false, |x| &x.0 == u) {
                    got.insert(d.clone(), *n);
                }
            }
            if vv_exceeds(&mine, &got) {
                away.push(u.clone());
                base = Some(match base {
                    None => got,
                    Some(b) => b.into_iter().filter_map(|(d, s)| got.get(&d).map(|g| (d, s.min(*g)))).collect(),
                });
            }
        }
        let Some(base) = base else { return Ok(()) };
        let mut k: Vec<&Arc<Conn>> = vec![];
        for x in conns.iter().filter(|x| x.courier) {
            if !entitled(&c, chat, &x.user, &me)? {
                k.push(x);
            }
        }
        k.sort_by_key(|x| crypto::hash_hex(&[chat.as_bytes(), x.dev.as_bytes()]));
        for x in k.into_iter().take(COURIERS_PER_CHAT) {
            for _ in 0..6 {
                let mut from = base.clone();
                merge_vv(&mut from, x.carried.lock().get(chat).unwrap_or(&VV::new()));
                let (mut items, more) = missing(&c, chat, &from)?;
                if items.is_empty() {
                    break;
                }
                let mut top = VV::new();
                for e in &items {
                    top.insert(e.h.dev.clone(), e.h.seq);
                }
                merge_vv(x.carried.lock().entry(chat.into()).or_default(), &top);
                items.retain(|e| now() - e.h.ts < COURIER_DAYS * 86_400_000);
                x.send(Frame::Carry { chat: chat.into(), to: away.clone(), items });
                if !more {
                    break;
                }
            }
        }
        Ok(())
    }

    fn accept_carry(self: &Arc<Self>, conn: &Arc<Conn>, chat: &str, to: Vec<String>, items: Vec<Env>) -> Result<()> {
        let s = self.settings();
        if s["courier"] == false || to.len() > 1000 {
            return Ok(());
        }
        let limit = s["courierMb"].as_i64().unwrap_or(256) << 20;
        let mut top = VV::new();
        let mut g = self.db.lock();
        let tx = g.transaction()?;
        let mut used = db::count(&tx, "SELECT coalesce(sum(size),0) FROM carry", &[])?;
        let mut theirs = db::count(&tx, "SELECT coalesce(sum(size),0) FROM carry WHERE src=?", &[&conn.user])?;
        for e in &items {
            let size = e.size() as i64;
            if e.h.chat != chat || e.check().is_err() || size > 1 << 20 {
                continue;
            }
            if used + size > limit || theirs + size > limit / 4 {
                break;
            }
            let n = tx.prepare_cached("INSERT OR IGNORE INTO carry(chat,dev,seq,env,size,added,src) VALUES(?,?,?,?,?,?,?)")?.execute(params![chat, e.h.dev, e.h.seq as i64, to_cbor(e), size, now(), conn.user])?;
            if n > 0 {
                used += size;
                theirs += size;
            }
            for u in &to {
                tx.prepare_cached("INSERT OR IGNORE INTO carry_to(user,chat,dev,seq) VALUES(?,?,?,?)")?.execute(params![u, chat, e.h.dev, e.h.seq as i64])?;
            }
            top.insert(e.h.dev.clone(), e.h.seq);
        }
        let vv = carry_vv(&tx, chat)?;
        tx.commit()?;
        drop(g);
        if !top.is_empty() {
            conn.send(Frame::Carried { chat: chat.into(), vv: top });
        }
        for x in self.net.all() {
            if to.contains(&x.user) {
                x.send(Frame::Have { chat: chat.into(), vv: vv.clone(), marks: String::new(), now: true });
            }
        }
        Ok(())
    }

    /// The recipient told us how far it is: hand over what we carry for it and forget what it already has.
    fn serve_carry(&self, conn: &Conn, chat: &str, have: &VV) -> Result<()> {
        let c = self.db.lock();
        let rows: Vec<(String, i64, Vec<u8>)> = {
            let mut q = c.prepare_cached("SELECT c.dev,c.seq,c.env FROM carry_to t JOIN carry c ON c.chat=t.chat AND c.dev=t.dev AND c.seq=t.seq WHERE t.user=? AND t.chat=? ORDER BY c.dev,c.seq LIMIT 2000")?;
            let v = q.query_map([&conn.user, chat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        if rows.is_empty() {
            return Ok(());
        }
        let mut items: Vec<Env> = vec![];
        let mut done = false;
        for (dev, seq, blob) in rows {
            if have.get(&dev).copied().unwrap_or(0) as i64 >= seq {
                c.prepare_cached("DELETE FROM carry_to WHERE user=? AND chat=? AND dev=? AND seq=?")?.execute(params![conn.user, chat, dev, seq])?;
                done = true;
            } else {
                items.push(from_cbor(&blob)?);
            }
        }
        if done {
            c.execute("DELETE FROM carry WHERE chat=?1 AND NOT EXISTS(SELECT 1 FROM carry_to t WHERE t.chat=carry.chat AND t.dev=carry.dev AND t.seq=carry.seq)", [chat])?;
        }
        items.sort_by_key(|e| (e.h.ts, e.h.seq));
        for part in items.chunks(200) {
            conn.send(Frame::Envs { chat: chat.into(), items: part.to_vec(), more: false });
        }
        Ok(())
    }

    fn courier_expire(&self) -> Result<()> {
        let c = self.db.lock();
        let n = c.execute("DELETE FROM carry WHERE added<?", [now() - COURIER_DAYS * 86_400_000])?;
        if n > 0 {
            c.execute("DELETE FROM carry_to WHERE NOT EXISTS(SELECT 1 FROM carry c WHERE c.chat=carry_to.chat AND c.dev=carry_to.dev AND c.seq=carry_to.seq)", [])?;
        }
        Ok(())
    }

    // ---- manual addresses ----

    pub fn add_peer(&self, addr: &str) -> Result<()> {
        let a = addr.trim();
        let a = if a.contains(':') { a.to_string() } else { format!("{a}:{DEFAULT_PORT}") };
        let c = self.db.lock();
        let mut v: Vec<String> = serde_json::from_str(&db::kv_get(&c, "manual")?.unwrap_or_default()).unwrap_or_default();
        if a.rsplit_once(':').map_or(true, |(h, p)| h.is_empty() || p.parse::<u16>().is_err()) {
            bail!("bad_address");
        }
        if !v.contains(&a) {
            v.push(a.clone());
            db::kv_set(&c, "manual", &serde_json::to_string(&v)?)?;
        }
        drop(c);
        self.net.candidate(&a, None, true);
        Ok(())
    }

    /// For networks that block announcements: tries the usual port on every address of the local /24.
    pub async fn scan(self: &Arc<Self>) -> usize {
        let mut set = tokio::task::JoinSet::new();
        let gate = Arc::new(Semaphore::new(64));
        for ip in own_addrs() {
            let Some((net, _)) = ip.rsplit_once('.') else { continue };
            for i in 1..255 {
                let a = format!("{net}.{i}:{DEFAULT_PORT}");
                if a.starts_with(&format!("{ip}:")) {
                    continue;
                }
                let gate = gate.clone();
                set.spawn(async move {
                    let _p = gate.acquire_owned().await;
                    timeout(Duration::from_millis(700), TcpStream::connect(&a)).await.ok().and_then(|r| r.ok()).map(|_| a)
                });
            }
        }
        let mut n = 0;
        while let Some(r) = set.join_next().await {
            if let Ok(Some(a)) = r {
                self.net.candidate(&a, None, true);
                n += 1;
            }
        }
        n
    }
}

fn carry_vv(c: &Connection, chat: &str) -> Result<VV> {
    let mut q = c.prepare_cached("SELECT dev,max(seq) FROM carry WHERE chat=? GROUP BY dev")?;
    let v = q.query_map([chat], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}
