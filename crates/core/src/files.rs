//! Files travel as references. Bytes move only on request, in verified pieces, from everyone who has them.
use crate::{
    chat::{entitled, FileRef},
    crypto, db,
    net::{secure, Conn, Secure},
    now,
    wire::*,
    Core,
};
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use rand::seq::SliceRandom;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};

pub const CHUNK: u64 = 1 << 20;
const PIPELINE: usize = 3;
const MAX_SOURCES: usize = 6;

pub struct Active {
    pub cancel: AtomicBool,
    pub done: AtomicU64,
    pub size: u64,
    pub bps: AtomicU64,
    pub sources: AtomicU64,
    holders: Mutex<HashMap<String, Vec<u8>>>,
}

pub struct Files {
    active: Mutex<HashMap<String, Arc<Active>>>,
    slots: Arc<Semaphore>,
    bucket: Mutex<(f64, i64)>,
    pub sent: AtomicU64,
    limit: AtomicI64,
}
impl Default for Files {
    fn default() -> Self {
        Files { active: Default::default(), slots: Arc::new(Semaphore::new(12)), bucket: Mutex::new((0.0, 0)), sent: AtomicU64::new(0), limit: AtomicI64::new(0) }
    }
}

fn chunks(size: u64) -> usize {
    size.div_ceil(CHUNK) as usize
}
fn bit(b: &[u8], i: usize) -> bool {
    b.get(i / 8).map_or(false, |x| x & (1 << (i % 8)) != 0)
}
fn set_bit(b: &mut [u8], i: usize) {
    b[i / 8] |= 1 << (i % 8);
}
fn full(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n.div_ceil(8)];
    (0..n).for_each(|i| set_bit(&mut b, i));
    b
}
fn root_of(size: u64, manifest: &[u8]) -> String {
    crypto::hash_hex(&[b"file", &size.to_le_bytes(), manifest])
}
fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// Incremental hasher used while a file is read or uploaded.
#[derive(Default)]
pub struct Manifest {
    h: blake3::Hasher,
    in_chunk: u64,
    pub size: u64,
    out: Vec<u8>,
}
impl Manifest {
    pub fn update(&mut self, mut d: &[u8]) {
        while !d.is_empty() {
            let n = ((CHUNK - self.in_chunk) as usize).min(d.len());
            self.h.update(&d[..n]);
            self.in_chunk += n as u64;
            self.size += n as u64;
            d = &d[n..];
            if self.in_chunk == CHUNK {
                self.flush();
            }
        }
    }
    fn flush(&mut self) {
        self.out.extend_from_slice(self.h.finalize().as_bytes());
        self.h.reset();
        self.in_chunk = 0;
    }
    pub fn finish(mut self) -> (String, u64, Vec<u8>) {
        if self.in_chunk > 0 {
            self.flush();
        }
        (root_of(self.size, &self.out), self.size, self.out)
    }
}

/// Keeps only what is safe as a file name on every system.
pub fn safe_name(n: &str) -> String {
    let s: String = n.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    let s: String = if s.chars().count() > 120 {
        let ext = s.rsplit_once('.').map(|x| x.1.chars().take(12).collect::<String>()).unwrap_or_default();
        format!("{}.{ext}", s.chars().take(100).collect::<String>())
    } else {
        s
    };
    let stem = s.split('.').next().unwrap_or("").to_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    if s.is_empty() || reserved {
        format!("file_{s}")
    } else {
        s
    }
}

pub fn guess_mime(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" | "md" | "log" | "csv" => "text/plain",
        _ => "application/octet-stream",
    }
}

struct Row {
    name: String,
    size: u64,
    path: Option<String>,
    state: String,
    bits: Vec<u8>,
    manifest: Vec<u8>,
    mtime: i64,
}
fn row(c: &Connection, root: &str) -> Result<Option<Row>> {
    Ok(c.prepare_cached("SELECT name,size,path,state,bits,manifest,mtime FROM files WHERE root=?")?
        .query_row([root], |r| {
            Ok(Row {
                name: r.get(0)?,
                size: r.get::<_, i64>(1)? as u64,
                path: r.get(2)?,
                state: r.get(3)?,
                bits: r.get::<_, Option<Vec<u8>>>(4)?.unwrap_or_default(),
                manifest: r.get::<_, Option<Vec<u8>>>(5)?.unwrap_or_default(),
                mtime: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
            })
        })
        .optional()?)
}

impl Core {
    pub fn cache_dir(&self) -> PathBuf {
        self.cfg.data.join("files")
    }

    pub fn files_startup(self: &Arc<Self>) -> Result<()> {
        std::fs::create_dir_all(self.cache_dir())?;
        for e in std::fs::read_dir(self.cache_dir())?.flatten() {
            if e.file_name().to_string_lossy().starts_with("tmp-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        self.set_upload_limit(self.settings()["upKbps"].as_i64().unwrap_or(0));
        // downloads that were running when the app closed carry on by themselves
        let v: Vec<String> = {
            let c = self.db.lock();
            let mut q = c.prepare("SELECT root FROM files WHERE state='loading'")?;
            let v = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for r in v {
            self.download(&r, false)?;
        }
        Ok(())
    }

    pub fn set_upload_limit(&self, kbps: i64) {
        self.files.limit.store(kbps.max(0) * 1024, Ordering::Relaxed);
    }

    /// Registers a file that already is on this device, without copying it.
    pub fn add_path(&self, path: &Path, name: Option<&str>) -> Result<FileRef> {
        let mut f = std::fs::File::open(path)?;
        if !f.metadata()?.is_file() {
            bail!("not a file");
        }
        let mut m = Manifest::default();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            m.update(&buf[..n]);
        }
        let name = safe_name(name.unwrap_or(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        self.register(path, &name, None, m)
    }

    pub fn register(&self, path: &Path, name: &str, mime: Option<&str>, m: Manifest) -> Result<FileRef> {
        let (root, size, manifest) = m.finish();
        let mime = mime.filter(|m| !m.is_empty() && *m != "application/octet-stream").unwrap_or_else(|| guess_mime(name)).to_string();
        let c = self.db.lock();
        let old = row(&c, &root)?;
        if old.map_or(true, |o| o.state != "have" || o.path.map_or(true, |p| !Path::new(&p).exists())) {
            c.execute(
                "INSERT INTO files(root,name,size,mime,path,state,bits,manifest,mtime,ts) VALUES(?1,?2,?3,?4,?5,'have',NULL,?6,?7,?8) ON CONFLICT(root) DO UPDATE SET path=?5,state='have',bits=NULL,manifest=?6,mtime=?7",
                params![root, name, size as i64, mime, path.to_string_lossy(), manifest, mtime(path), now()],
            )?;
        }
        Ok(FileRef { root, name: name.into(), size, mime, ..Default::default() })
    }

    /// Path of a complete file, if it is still there and unchanged.
    pub fn file_path(&self, c: &Connection, root: &str) -> Result<Option<(PathBuf, Row2)>> {
        let Some(r) = row(c, root)? else { return Ok(None) };
        if r.state != "have" {
            return Ok(None);
        }
        let p = PathBuf::from(r.path.unwrap_or_default());
        let ok = std::fs::metadata(&p).map_or(false, |m| m.len() == r.size) && mtime(&p) == r.mtime;
        if !ok {
            c.execute("UPDATE files SET state='remote',path=NULL,bits=NULL WHERE root=?", [root])?;
            return Ok(None);
        }
        let mime: String = c.query_row("SELECT mime FROM files WHERE root=?", [root], |r| r.get(0))?;
        Ok(Some((p, Row2 { name: r.name, size: r.size, mime })))
    }

    pub fn file_status(&self, c: &Connection, root: &str) -> Result<Value> {
        if let Some(a) = self.files.active.lock().get(root) {
            return Ok(active_json(a));
        }
        Ok(match row(c, root)? {
            Some(r) if r.state == "have" => json!({"s":"have"}),
            _ => json!({"s":"remote"}),
        })
    }

    fn can_have(&self, c: &Connection, root: &str, user: &str) -> Result<bool> {
        let me = self.my_user();
        if user == me {
            return Ok(true);
        }
        let mut q = c.prepare_cached("SELECT DISTINCT chat FROM file_refs WHERE root=?")?;
        let v: Vec<String> = q.query_map([root], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for chat in v {
            if entitled(c, &chat, user, &me)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn file_who(&self, conn: &Conn, root: String) -> Result<()> {
        let c = self.db.lock();
        if !self.can_have(&c, &root, &conn.user)? {
            return Ok(());
        }
        let bits = if self.file_path(&c, &root)?.is_some() {
            full(chunks(row(&c, &root)?.map_or(0, |r| r.size)))
        } else {
            match row(&c, &root)? {
                Some(r) if r.state == "loading" && r.bits.iter().any(|b| *b != 0) => r.bits,
                _ => return Ok(()),
            }
        };
        conn.send(Frame::FileHas { root, bits });
        Ok(())
    }

    pub fn file_has(&self, dev: &str, root: String, bits: Vec<u8>) {
        if let Some(a) = self.files.active.lock().get(&root) {
            a.holders.lock().insert(dev.into(), bits);
        }
    }

    pub async fn serve_file(self: &Arc<Self>, sec: Secure) -> Result<()> {
        let Secure { mut r, mut w, remote, .. } = sec;
        let Frame::FileOpen { root, dev } = timeout(Duration::from_secs(10), r.next()).await?? else { bail!("unexpected") };
        let plan = (|| -> Result<_> {
            let c = self.db.lock();
            let (user, noise): (String, String) = c.query_row("SELECT user,noise FROM devices WHERE dev=? AND revoked IS NULL", [&dev], |r| Ok((r.get(0)?, r.get(1)?))).context("unknown device")?;
            if noise != remote || !self.can_have(&c, &root, &user)? {
                bail!("not allowed");
            }
            let complete = self.file_path(&c, &root)?.is_some();
            let r = row(&c, &root)?.ok_or_else(|| anyhow!("unknown file"))?;
            if !complete && r.state != "loading" || r.path.is_none() || r.manifest.is_empty() && r.size > 0 {
                bail!("gone");
            }
            Ok(r)
        })();
        let f = match plan {
            Ok(f) => f,
            Err(e) => {
                w.send(&Frame::FileNo { why: e.to_string() }).await?;
                return Ok(());
            }
        };
        let Ok(_slot) = timeout(Duration::from_secs(5), self.files.slots.clone().acquire_owned()).await else {
            w.send(&Frame::FileNo { why: "busy".into() }).await?;
            return Ok(());
        };
        let path = PathBuf::from(f.path.unwrap());
        let file = Arc::new(Mutex::new(std::fs::File::open(&path)?));
        w.send(&Frame::FileManifest { size: f.size, hashes: f.manifest }).await?;
        loop {
            let Frame::FileGet { idx } = timeout(Duration::from_secs(60), r.next()).await?? else { bail!("unexpected") };
            let off = idx as u64 * CHUNK;
            if off >= f.size {
                bail!("out of range");
            }
            let len = CHUNK.min(f.size - off) as usize;
            let file = file.clone();
            let data = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                let mut g = file.lock();
                g.seek(SeekFrom::Start(off))?;
                let mut b = vec![0u8; len];
                g.read_exact(&mut b)?;
                Ok(b)
            })
            .await??;
            self.throttle(len).await;
            self.files.sent.fetch_add(len as u64, Ordering::Relaxed);
            timeout(Duration::from_secs(60), w.send(&Frame::FileChunk { idx, data })).await??;
        }
    }

    /// Token bucket shared by all uploads, so file sharing never takes more than its share of the network.
    async fn throttle(&self, n: usize) {
        let mut paid = false;
        loop {
            let rate = self.files.limit.load(Ordering::Relaxed) as f64;
            if rate <= 0.0 {
                return;
            }
            let wait = {
                let mut b = self.files.bucket.lock();
                let t = now();
                b.0 = (b.0 + (t - b.1) as f64 / 1000.0 * rate).min(rate / 2.0);
                b.1 = t;
                if !paid {
                    b.0 -= n as f64;
                    paid = true;
                }
                if b.0 >= 0.0 { 0.0 } else { -b.0 / rate }
            };
            if wait <= 0.0 {
                return;
            }
            tokio::time::sleep(Duration::from_secs_f64(wait.min(1.0))).await;
        }
    }

    /// Small pictures and voice notes come by themselves; so do files my other devices sent.
    pub fn autofetch(self: &Arc<Self>, root: &str) {
        let max = self.settings()["autoMb"].as_i64().unwrap_or(10) << 20;
        let go = (|| -> Result<bool> {
            let c = self.db.lock();
            let Some(r) = row(&c, root)? else { return Ok(false) };
            if r.state != "remote" {
                return Ok(false);
            }
            let mime: String = c.query_row("SELECT mime FROM files WHERE root=?", [root], |r| r.get(0))?;
            let mine = db::count(&c, "SELECT count(*) FROM file_refs f JOIN msgs m ON m.id=f.msg WHERE f.root=? AND m.user=?", &[&root, &self.my_user()])? > 0;
            let media = mime.starts_with("image/") || mime.starts_with("audio/");
            Ok(max > 0 && r.size as i64 <= max && (media || mine))
        })();
        if let Ok(true) = go {
            let _ = self.download(root, false);
        }
    }

    pub fn cancel_download(&self, root: &str) -> Result<()> {
        if let Some(a) = self.files.active.lock().get(root) {
            a.cancel.store(true, Ordering::Relaxed);
        }
        self.db.lock().execute("UPDATE files SET state='remote' WHERE root=? AND state='loading'", [root])?;
        Ok(())
    }

    /// `keep`: the person asked for it, so it goes to the downloads folder under its own name.
    pub fn download(self: &Arc<Self>, root: &str, keep: bool) -> Result<()> {
        let a = {
            let c = self.db.lock();
            if self.file_path(&c, root)?.is_some() {
                return Ok(());
            }
            let r = row(&c, root)?.ok_or_else(|| anyhow!("unknown file"))?;
            let mut act = self.files.active.lock();
            if act.contains_key(root) {
                return Ok(());
            }
            // resume into the same partial file when it is still there
            let resumable = r.path.as_ref().map_or(false, |p| p.ends_with(".part") && Path::new(p).exists()) && !r.manifest.is_empty();
            if !resumable {
                let p = if keep && !r.name.is_empty() {
                    let _ = std::fs::create_dir_all(&self.cfg.downloads);
                    unique(&self.cfg.downloads, &safe_name(&r.name))
                } else {
                    self.cache_dir().join(format!("{}.part", &root[..32]))
                };
                c.execute("UPDATE files SET path=?,bits=?,manifest=NULL WHERE root=?", params![p.to_string_lossy(), vec![0u8; chunks(r.size).div_ceil(8)], root])?;
            }
            c.execute("UPDATE files SET state='loading' WHERE root=?", [root])?;
            let a = Arc::new(Active { cancel: AtomicBool::new(false), done: AtomicU64::new(0), size: r.size, bps: AtomicU64::new(0), sources: AtomicU64::new(0), holders: Default::default() });
            act.insert(root.into(), a.clone());
            a
        };
        let (core, root) = (self.clone(), root.to_string());
        self.emit(json!({"ev":"xfer","root":root,"st":active_json(&a)}));
        tokio::spawn(async move {
            let r = core.run_download(&root, &a).await;
            core.files.active.lock().remove(&root);
            let st = match r {
                Ok(true) => json!({"s":"have"}),
                Ok(false) => json!({"s":"remote"}),
                Err(e) => {
                    tracing::warn!("download failed: {e:#}");
                    let _ = core.db.lock().execute("UPDATE files SET state='remote' WHERE root=?", [&root]);
                    json!({"s":"remote","err":e.to_string()})
                }
            };
            core.emit(json!({"ev":"xfer","root":root,"st":st}));
        });
        Ok(())
    }

    async fn run_download(self: &Arc<Self>, root: &str, a: &Arc<Active>) -> Result<bool> {
        let r = row(&self.db.lock(), root)?.ok_or_else(|| anyhow!("unknown file"))?;
        let n = chunks(r.size);
        let part = PathBuf::from(r.path.clone().unwrap_or_default());
        let job = Arc::new(Job {
            root: root.into(),
            size: r.size,
            manifest: Mutex::new(r.manifest.clone()),
            st: Mutex::new(Progress { bits: if r.bits.len() == n.div_ceil(8) { r.bits.clone() } else { vec![0; n.div_ceil(8)] }, busy: HashSet::new(), saved: 0 }),
            file: Mutex::new(std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&part)?),
        });
        job.file.lock().set_len(r.size)?;
        let have0 = (0..n).filter(|i| bit(&job.st.lock().bits, *i)).count();
        a.done.store((have0 as u64 * CHUNK).min(r.size), Ordering::Relaxed);
        let mut workers: HashMap<String, tokio::task::JoinHandle<Result<()>>> = HashMap::new();
        let mut bad: HashMap<String, i64> = HashMap::new();
        let (mut tick, mut prev, mut idle) = (0u32, a.done.load(Ordering::Relaxed), 0u32);
        loop {
            let complete = {
                let s = job.st.lock();
                (0..n).all(|i| bit(&s.bits, i))
            };
            if complete {
                break;
            }
            if a.cancel.load(Ordering::Relaxed) || self.stopped.load(Ordering::Relaxed) {
                workers.values().for_each(|w| w.abort());
                self.save_progress(&job)?;
                return Ok(false);
            }
            // ask again now and then: others who are downloading become sources too
            if tick % (if idle > 100 { 50 } else { 10 }) == 0 {
                let ask: Vec<Arc<Conn>> = {
                    let c = self.db.lock();
                    let mut v = vec![];
                    for x in self.net.all() {
                        if self.can_have(&c, root, &x.user)? {
                            v.push(x);
                        }
                    }
                    v
                };
                a.holders.lock().retain(|d, _| self.net.get(d).is_some());
                for x in ask {
                    x.send(Frame::FileWho { root: root.into() });
                }
            }
            let done: Vec<String> = workers.iter().filter(|(_, w)| w.is_finished()).map(|(k, _)| k.clone()).collect();
            for d in done {
                if let Some(w) = workers.remove(&d) {
                    if let Ok(Err(e)) = w.await {
                        tracing::debug!("source {}: {e:#}", &d[..8]);
                        bad.insert(d, now() + 3000);
                    }
                }
            }
            let mut hs: Vec<String> = a.holders.lock().keys().cloned().collect();
            hs.shuffle(&mut rand::thread_rng());
            for d in hs {
                if workers.len() >= MAX_SOURCES {
                    break;
                }
                if workers.contains_key(&d) || bad.get(&d).map_or(false, |t| *t > now()) || !job.wants(a.holders.lock().get(&d).map_or(&[], |b| b)) {
                    continue;
                }
                if let Some(conn) = self.net.get(&d) {
                    let (core, job, a) = (self.clone(), job.clone(), a.clone());
                    workers.insert(d, tokio::spawn(async move { core.pull(&conn, &job, &a).await }));
                }
            }
            a.sources.store(workers.len() as u64, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_millis(if tick < 5 { 40 } else { 200 })).await;
            tick += 1;
            if tick % 5 == 0 {
                let d = a.done.load(Ordering::Relaxed);
                let inst = d.saturating_sub(prev);
                idle = if inst > 0 { 0 } else { idle + 5 };
                let old = a.bps.load(Ordering::Relaxed);
                a.bps.store(if old == 0 { inst } else { (old * 2 + inst) / 3 }, Ordering::Relaxed);
                prev = d;
                self.emit(json!({"ev":"xfer","root":root,"st":active_json(a)}));
                self.save_progress(&job)?;
            }
        }
        workers.values().for_each(|w| w.abort());
        job.file.lock().sync_all()?;
        // a quick download ends before the first periodic save; without the manifest we could not pass the file on
        self.save_progress(&job)?;
        drop(job);
        let last = if part.starts_with(self.cache_dir()) {
            let ext = Path::new(&safe_name(&r.name)).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            self.cache_dir().join(format!("{}{ext}", &root[..32]))
        } else {
            let want = part.with_extension("");
            // someone may have created a file with this name while we were downloading
            if want.exists() { unique(want.parent().unwrap_or(Path::new(".")), &want.file_name().unwrap_or_default().to_string_lossy()).with_extension("") } else { want }
        };
        std::fs::rename(&part, &last)?;
        self.db.lock().execute("UPDATE files SET state='have',path=?,bits=NULL,mtime=? WHERE root=?", params![last.to_string_lossy(), mtime(&last), root])?;
        Ok(true)
    }

    fn save_progress(&self, job: &Job) -> Result<()> {
        let bits = {
            let mut s = job.st.lock();
            let n = s.bits.iter().map(|b| b.count_ones() as usize).sum();
            if n == s.saved {
                return Ok(());
            }
            s.saved = n;
            s.bits.clone()
        };
        let m = job.manifest.lock().clone();
        self.db.lock().execute("UPDATE files SET bits=?,manifest=? WHERE root=?", params![bits, m, job.root])?;
        Ok(())
    }

    /// Pulls pieces from one source until it has nothing more that we need.
    async fn pull(self: &Arc<Self>, conn: &Conn, job: &Arc<Job>, a: &Arc<Active>) -> Result<()> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let s = Self::connect_tcp(&conn.addr).await?;
        let Secure { mut r, mut w, remote, .. } = timeout(Duration::from_secs(8), secure(s, true, b'F', &me.noise_key(), &self.team_psk())).await??;
        let expect: String = self.db.lock().query_row("SELECT noise FROM devices WHERE dev=?", [&conn.dev], |r| r.get(0))?;
        if remote != expect {
            bail!("someone else answered");
        }
        w.send(&Frame::FileOpen { root: job.root.clone(), dev: me.dev }).await?;
        match timeout(Duration::from_secs(15), r.next()).await?? {
            Frame::FileManifest { size, hashes } => {
                if size != job.size || root_of(size, &hashes) != job.root || hashes.len() != chunks(size) * 32 {
                    bail!("manifest does not match the reference");
                }
                *job.manifest.lock() = hashes;
            }
            Frame::FileNo { why } => bail!("{why}"),
            _ => bail!("unexpected"),
        }
        let mut flight = InFlight { job: job.clone(), q: VecDeque::new() };
        loop {
            if a.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            while flight.q.len() < PIPELINE {
                let Some(i) = job.pick(a.holders.lock().get(&conn.dev).map_or(&[], |b| b)) else { break };
                flight.q.push_back(i);
                w.send(&Frame::FileGet { idx: i as u32 }).await?;
            }
            if flight.q.is_empty() {
                return Ok(());
            }
            let Frame::FileChunk { idx, data } = timeout(Duration::from_secs(90), r.next()).await.context("source stalled")?? else { bail!("unexpected") };
            let i = idx as usize;
            if flight.q.front() != Some(&i) {
                bail!("wrong piece");
            }
            let (j, len) = (job.clone(), data.len() as u64);
            tokio::task::spawn_blocking(move || -> Result<()> {
                if j.manifest.lock().get(i * 32..i * 32 + 32) != Some(blake3::hash(&data).as_bytes().as_slice()) {
                    bail!("piece {i} is damaged");
                }
                let mut f = j.file.lock();
                f.seek(SeekFrom::Start(i as u64 * CHUNK))?;
                f.write_all(&data)?;
                Ok(())
            })
            .await??;
            {
                let mut s = job.st.lock();
                set_bit(&mut s.bits, i);
                s.busy.remove(&i);
            }
            flight.q.pop_front();
            a.done.fetch_add(len, Ordering::Relaxed);
        }
    }

    /// Deletes cached files that no message refers to any more. Never touches the person's own files.
    pub fn collect_files(&self) -> Result<()> {
        let dir = self.cache_dir();
        let c = self.db.lock();
        let v: Vec<(String, Option<String>)> = {
            let mut q = c.prepare("SELECT root,path FROM files WHERE ts<? AND NOT EXISTS(SELECT 1 FROM file_refs r WHERE r.root=files.root)")?;
            let v = q.query_map([now() - 3_600_000], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for (root, path) in v {
            if self.files.active.lock().contains_key(&root) {
                continue;
            }
            if let Some(p) = path.map(PathBuf::from).filter(|p| p.starts_with(&dir)) {
                let _ = std::fs::remove_file(p);
            }
            c.execute("DELETE FROM files WHERE root=?", [&root])?;
        }
        Ok(())
    }
}

pub struct Row2 {
    pub name: String,
    pub size: u64,
    pub mime: String,
}

struct Progress {
    bits: Vec<u8>,
    busy: HashSet<usize>,
    saved: usize,
}
struct Job {
    root: String,
    size: u64,
    manifest: Mutex<Vec<u8>>,
    st: Mutex<Progress>,
    file: Mutex<std::fs::File>,
}
impl Job {
    fn wants(&self, theirs: &[u8]) -> bool {
        let s = self.st.lock();
        (0..chunks(self.size)).any(|i| bit(theirs, i) && !bit(&s.bits, i) && !s.busy.contains(&i))
    }
    /// A random missing piece, so that people downloading at the same time hold different parts and can swap them.
    fn pick(&self, theirs: &[u8]) -> Option<usize> {
        let mut s = self.st.lock();
        let v: Vec<usize> = (0..chunks(self.size)).filter(|i| bit(theirs, *i) && !bit(&s.bits, *i) && !s.busy.contains(i)).collect();
        let i = *v.choose(&mut rand::thread_rng())?;
        s.busy.insert(i);
        Some(i)
    }
}
/// Returns unfinished pieces to the pool when a source disappears.
struct InFlight {
    job: Arc<Job>,
    q: VecDeque<usize>,
}
impl Drop for InFlight {
    fn drop(&mut self) {
        let mut s = self.job.st.lock();
        for i in &self.q {
            s.busy.remove(i);
        }
    }
}

fn active_json(a: &Active) -> Value {
    let d = a.done.load(Ordering::Relaxed);
    json!({"s":"loading","p":if a.size==0 {1.0} else {d as f64/a.size as f64},"done":d,"bps":a.bps.load(Ordering::Relaxed),"src":a.sources.load(Ordering::Relaxed)})
}

/// `name.ext.part`, numbered when a file or another download already has that name.
fn unique(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(a, b)| (a, format!(".{b}")));
    for i in 0..10_000 {
        let n = if i == 0 { name.to_string() } else { format!("{stem} ({i}){ext}") };
        let part = dir.join(format!("{n}.part"));
        if !dir.join(&n).exists() && !part.exists() {
            return part;
        }
    }
    dir.join(format!("{}-{name}.part", now()))
}
