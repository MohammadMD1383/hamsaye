//! Adding a second device: a short one-time code, checked with SPAKE2 so eavesdroppers cannot guess it offline.
use crate::{
    crypto::{self, Key},
    db, identity, net::{own_addrs, secure},
    now,
    wire::*,
    Core,
};
use anyhow::{anyhow, bail, Result};
use serde_json::json;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::{sync::{atomic::Ordering, Arc}, time::Duration};
use tokio::{net::TcpStream, time::timeout};

const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const CODE_TTL: i64 = 10 * 60_000;

pub struct Linking {
    pub code: String,
    pub until: i64,
    pub tries: u32,
}

fn clean(code: &str) -> String {
    code.to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}
fn link_psk() -> Key {
    crypto::derive("hamsaye 2026 linking v1", b"")
}
fn confirm(k: &[u8], hash: &[u8], who: &[u8]) -> Vec<u8> {
    crypto::derive("hamsaye 2026 linking confirm v1", &[k, hash, who].concat()).to_vec()
}
fn pake(code: &str) -> (Spake2<Ed25519Group>, Vec<u8>) {
    Spake2::<Ed25519Group>::start_symmetric(&Password::new(clean(code).as_bytes()), &Identity::new(b"hamsaye link"))
}

impl Core {
    pub fn link_start(self: &Arc<Self>) -> Result<serde_json::Value> {
        self.me.read().as_ref().ok_or_else(|| anyhow!("no identity"))?.root_key()?;
        let r: [u8; 8] = crypto::random();
        let s: String = r.iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
        let code = format!("{}-{}", &s[..4], &s[4..]);
        *self.link.lock() = Some(Linking { code: code.clone(), until: now() + CODE_TTL, tries: 0 });
        let port = self.p2p_port.load(Ordering::Relaxed);
        Ok(json!({"code":code,"until":now()+CODE_TTL,"addrs":own_addrs().iter().map(|a| format!("{a}:{port}")).collect::<Vec<_>>()}))
    }

    pub fn is_linking(&self) -> bool {
        let mut l = self.link.lock();
        if l.as_ref().map_or(false, |x| x.until < now() || x.tries >= 5) {
            *l = None;
        }
        l.is_some()
    }

    /// The existing device's side.
    pub async fn link_serve(self: Arc<Self>, s: TcpStream) -> Result<()> {
        if !self.is_linking() {
            bail!("not linking");
        }
        let noise: Key = crypto::random();
        let mut c = secure(s, false, b'L', &noise, &link_psk()).await?;
        let code = {
            let mut l = self.link.lock();
            let l = l.as_mut().ok_or_else(|| anyhow!("not linking"))?;
            // counted before checking, so parallel guesses cannot exceed the limit
            l.tries += 1;
            l.code.clone()
        };
        let (sp, msg) = pake(&code);
        let Frame::LinkPake(theirs) = c.r.next().await? else { bail!("unexpected") };
        c.w.send(&Frame::LinkPake(msg)).await?;
        let k = sp.finish(&theirs).map_err(|_| anyhow!("bad exchange"))?;
        let Frame::LinkConfirm(m) = c.r.next().await? else { bail!("unexpected") };
        if m != confirm(&k, &c.hash, b"new") {
            c.w.send(&Frame::LinkRefused("bad_code".into())).await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
            bail!("wrong code");
        }
        c.w.send(&Frame::LinkConfirm(confirm(&k, &c.hash, b"old"))).await?;
        let Frame::LinkRequest { mut cert, sig } = c.r.next().await? else { bail!("unexpected") };
        crypto::verify(&cert.id, "link", &c.hash, &sig)?;
        cert.name = cert.name.chars().take(60).collect();
        *self.link.lock() = None;
        self.write(|db, fx| self.publish_user(db, fx, |b| b.devices.push(cert.clone())).map(|_| ()))?;
        let grant = {
            let g = self.db.lock();
            let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
            let (_, rec) = identity::current_user(&g, &me.user)?.ok_or_else(|| anyhow!("no record"))?;
            let profile: Option<Vec<u8>> = g.query_row("SELECT rec FROM profiles WHERE user=?", [&me.user], |r| r.get(0)).ok();
            Frame::LinkGrant { rec, profile: profile.and_then(|p| from_cbor(&p).ok()), secrets: me.enc.into_iter().collect(), team: db::kv_get(&g, "team")?.unwrap_or_default() }
        };
        c.w.send(&grant).await?;
        self.emit(json!({"ev":"linked","name":cert.name}));
        // keep the socket open until the other side has read everything
        let _ = timeout(Duration::from_secs(5), c.r.next()).await;
        Ok(())
    }

    /// The new device's side: tries the given address, or everyone nearby who is waiting for a device.
    pub async fn link_join(self: &Arc<Self>, code: &str, addr: Option<&str>) -> Result<()> {
        if self.me.read().is_some() {
            bail!("already_set_up");
        }
        if clean(code).len() != 8 {
            bail!("bad_code");
        }
        let mut last = anyhow!("no_device_found");
        for round in 0..12 {
            let list: Vec<String> = match addr.map(str::trim).filter(|a| !a.is_empty()) {
                Some(a) => vec![if a.contains(':') { a.into() } else { format!("{a}:{}", crate::DEFAULT_PORT) }],
                None => self.net.linkable.lock().iter().filter(|(_, t)| now() - **t < 15_000).map(|(a, _)| a.clone()).collect(),
            };
            for a in &list {
                match timeout(Duration::from_secs(15), self.link_with(a, code)).await {
                    Ok(Ok(())) => return Ok(()),
                    Ok(Err(e)) => last = e,
                    Err(_) => last = anyhow!("timed_out"),
                }
            }
            if !list.is_empty() && (addr.is_some() || round > 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
        Err(last)
    }

    async fn link_with(self: &Arc<Self>, addr: &str, code: &str) -> Result<()> {
        let s = Self::connect_tcp(addr).await?;
        let d = identity::new_device(&self.cfg.device_name, &self.cfg.platform);
        let mut c = secure(s, true, b'L', &d.noise, &link_psk()).await?;
        let (sp, msg) = pake(code);
        c.w.send(&Frame::LinkPake(msg)).await?;
        let Frame::LinkPake(theirs) = c.r.next().await? else { bail!("unexpected") };
        let k = sp.finish(&theirs).map_err(|_| anyhow!("bad exchange"))?;
        c.w.send(&Frame::LinkConfirm(confirm(&k, &c.hash, b"new"))).await?;
        match c.r.next().await? {
            Frame::LinkConfirm(m) if m == confirm(&k, &c.hash, b"old") => {}
            _ => bail!("bad_code"),
        }
        c.w.send(&Frame::LinkRequest { cert: d.cert.clone(), sig: crypto::sign(&d.seed, "link", &c.hash) }).await?;
        let Frame::LinkGrant { rec, profile, secrets, team } = c.r.next().await? else { bail!("refused") };
        self.setup_linked(d, rec, profile, secrets, team)?;
        self.net.candidate(addr, None, true);
        Ok(())
    }
}
