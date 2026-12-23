//! Hamsaye: a messenger where the team's own devices are the server.
pub mod chat;
pub mod crypto;
pub mod db;
pub mod discovery;
pub mod files;
pub mod http;
pub mod identity;
pub mod link;
pub mod net;
pub mod rpc;
pub mod wire;

use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc,
    },
};
use tokio::sync::broadcast;

pub const APP_NAME: &str = "Hamsaye";
pub const DEFAULT_PORT: u16 = 45917;

#[derive(Clone, Debug)]
pub struct Config {
    pub data: PathBuf,
    pub downloads: PathBuf,
    /// peer-to-peer port; 0 picks a free one
    pub port: u16,
    /// loopback port of the interface; 0 picks a free one
    pub http_port: u16,
    pub discovery: bool,
    pub device_name: String,
    pub platform: String,
    /// system language, such as fa-IR
    pub locale: String,
}

/// What the desktop or mobile shell can do for the engine.
pub trait Shell: Send + Sync + 'static {
    /// Opens the system file picker and returns real paths (so big files are shared without copying).
    fn pick_files(&self) -> Option<Vec<PathBuf>> {
        None
    }
    fn open_path(&self, _p: &std::path::Path, _reveal: bool) -> bool {
        false
    }
    fn notify(&self, _title: &str, _body: &str, _chat: &str) -> bool {
        false
    }
    fn can_pick(&self) -> bool {
        false
    }
}
pub struct NoShell;
impl Shell for NoShell {}

/// Things to do after a database transaction has committed.
#[derive(Default)]
pub struct Fx {
    pub ui: Vec<Value>,
    pub chats: BTreeSet<String>,
    pub announce: BTreeSet<String>,
    pub new_chats: BTreeSet<String>,
    pub notify: Vec<(String, String)>,
    pub autofetch: BTreeSet<String>,
    pub relay_users: Vec<wire::Signed>,
    pub removed: bool,
}

pub struct Core {
    pub cfg: Config,
    pub db: Mutex<Connection>,
    pub me: RwLock<Option<identity::Me>>,
    pub net: net::Net,
    pub files: files::Files,
    pub link: Mutex<Option<link::Linking>>,
    pub ui: broadcast::Sender<Arc<str>>,
    pub shell: RwLock<Arc<dyn Shell>>,
    pub token: String,
    pub http_port: AtomicU16,
    pub p2p_port: AtomicU16,
    pub focused: Mutex<HashMap<u64, Option<String>>>,
    /// call set-up messages kept for an interface that is not open yet
    pub ringing: Mutex<Vec<(i64, Value)>>,
    pub stopped: AtomicBool,
    pub tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Core {
    pub async fn start(cfg: Config) -> Result<Arc<Core>> {
        std::fs::create_dir_all(&cfg.data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&cfg.data, std::fs::Permissions::from_mode(0o700));
        }
        let c = db::open(&cfg.data.join("hamsaye.db"))?;
        let me = identity::Me::load(&c)?;
        let (ui, _) = broadcast::channel(2048);
        let core = Arc::new(Core {
            db: Mutex::new(c),
            me: RwLock::new(me),
            net: net::Net::default(),
            files: files::Files::default(),
            link: Mutex::new(None),
            ui,
            shell: RwLock::new(Arc::new(NoShell)),
            token: hex::encode(crypto::random::<24>()),
            http_port: AtomicU16::new(0),
            p2p_port: AtomicU16::new(0),
            focused: Mutex::default(),
            ringing: Mutex::default(),
            stopped: AtomicBool::new(false),
            tasks: Mutex::default(),
            cfg,
        });
        core.files_startup()?;
        net::spawn(core.clone()).await?;
        http::spawn(core.clone()).await?;
        if core.cfg.discovery {
            discovery::spawn(core.clone());
        }
        Ok(core)
    }

    /// Disconnects and stops all background work. The object is not usable afterwards.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.net.close_all();
        for t in self.tasks.lock().drain(..) {
            t.abort();
        }
    }

    pub fn ui_url(&self) -> String {
        format!("http://127.0.0.1:{}/?t={}", self.http_port.load(Ordering::Relaxed), self.token)
    }

    pub fn emit(&self, v: Value) {
        let _ = self.ui.send(v.to_string().into());
    }

    /// Whether the person reads Persian; for the few texts the engine writes itself.
    pub fn persian(&self) -> bool {
        match self.settings()["lang"].as_str() {
            Some("fa") => true,
            Some("en") => false,
            _ => self.cfg.locale.starts_with("fa"),
        }
    }

    /// Merges `p` into the settings and tells the interface.
    pub fn set_settings(&self, p: Value) -> Result<()> {
        let mut cur = self.settings();
        if let (Some(a), Some(b)) = (cur.as_object_mut(), p.as_object()) {
            a.extend(b.clone());
        }
        db::kv_set(&self.db.lock(), "settings", &cur.to_string())?;
        self.set_upload_limit(cur["upKbps"].as_i64().unwrap_or(0));
        self.emit(json!({"ev":"settings","settings":cur}));
        Ok(())
    }

    pub fn settings(&self) -> Value {
        let mut s = json!({
            "courier": true, "courierMb": 256, "upKbps": 0, "autoMb": 10, "notify": true, "preview": true,
            "theme": "auto", "accent": "teal", "lang": "auto", "sound": true, "sendEnter": true
        });
        if let Ok(Some(v)) = db::kv_get(&self.db.lock(), "settings") {
            if let Ok(Value::Object(m)) = serde_json::from_str(&v) {
                s.as_object_mut().unwrap().extend(m);
            }
        }
        s
    }

    /// Runs `f` in one transaction, then performs the network and interface side effects.
    pub fn write<T>(self: &Arc<Self>, f: impl FnOnce(&Connection, &mut Fx) -> Result<T>) -> Result<T> {
        let mut fx = Fx::default();
        let r = {
            let mut g = self.db.lock();
            let tx = g.transaction()?;
            let r = f(&tx, &mut fx)?;
            tx.commit()?;
            r
        };
        self.finish(fx);
        Ok(r)
    }

    pub fn finish(self: &Arc<Self>, fx: Fx) {
        if fx.removed {
            self.wipe();
            return;
        }
        for v in fx.ui {
            self.emit(v);
        }
        for r in fx.relay_users {
            self.net.broadcast(&wire::Frame::Users(vec![r]), None);
        }
        for c in &fx.new_chats {
            self.announce_new(c);
        }
        for c in fx.announce {
            self.announce_soon(&c);
        }
        for c in &fx.chats {
            if let Ok(Some(v)) = self.chat_json(c) {
                self.emit(json!({"ev":"chat","chat":v}));
            }
        }
        for (chat, id) in fx.notify {
            self.notify_message(&chat, &id);
        }
        for root in fx.autofetch {
            self.autofetch(&root);
        }
    }

    pub fn my_user(&self) -> String {
        self.me.read().as_ref().map(|m| m.user.clone()).unwrap_or_default()
    }
    pub fn my_dev(&self) -> String {
        self.me.read().as_ref().map(|m| m.dev.clone()).unwrap_or_default()
    }

    /// This device was removed by its owner: forget everything it knew.
    pub fn wipe(self: &Arc<Self>) {
        *self.me.write() = None;
        self.net.close_all();
        let c = self.db.lock();
        let _ = c.execute_batch(
            "DELETE FROM kv; DELETE FROM users; DELETE FROM user_old; DELETE FROM devices; DELETE FROM profiles; DELETE FROM rooms; DELETE FROM chats; DELETE FROM ckeys;
             DELETE FROM envs; DELETE FROM admin; DELETE FROM marks; DELETE FROM msgs; DELETE FROM ops; DELETE FROM fts; DELETE FROM state; DELETE FROM files;
             DELETE FROM file_refs; DELETE FROM carry; DELETE FROM carry_to; DELETE FROM carried; DELETE FROM sched; VACUUM;",
        );
        drop(c);
        let _ = std::fs::remove_dir_all(self.cfg.data.join("files"));
        self.emit(json!({"ev":"removed"}));
    }
}
