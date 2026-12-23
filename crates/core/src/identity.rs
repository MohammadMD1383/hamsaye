//! A person is a root key; devices are certified by it.
use crate::{
    crypto::{self, Key},
    db, now,
    wire::*,
    Core, Fx,
};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Serialize, Deserialize)]
pub struct Me {
    pub user: String,
    pub dev: String,
    pub dev_seed: String,
    pub noise: String,
    /// only on devices that may add or remove devices
    pub root: Option<String>,
    /// generation -> person-wide decryption secret
    pub enc: BTreeMap<u32, String>,
}

impl Me {
    pub fn load(c: &Connection) -> Result<Option<Me>> {
        Ok(match db::kv_get(c, "me")? {
            Some(s) => Some(serde_json::from_str(&s).context("identity record is damaged")?),
            None => None,
        })
    }
    pub fn save(&self, c: &Connection) -> Result<()> {
        db::kv_set(c, "me", &serde_json::to_string(self)?)
    }
    pub fn seed(&self) -> Key {
        crypto::key_from_hex(&self.dev_seed).expect("stored by us")
    }
    pub fn noise_key(&self) -> Key {
        crypto::key_from_hex(&self.noise).expect("stored by us")
    }
    pub fn root_key(&self) -> Result<Key> {
        crypto::key_from_hex(self.root.as_deref().ok_or_else(|| anyhow!("not_main_device"))?)
    }
    pub fn enc_key(&self, gen: u32) -> Option<Key> {
        self.enc.get(&gen).and_then(|k| crypto::key_from_hex(k).ok())
    }
}

pub fn enc_from_root(root: &Key, gen: u32) -> Key {
    crypto::derive("hamsaye 2026 person encryption v1", &[&root[..], &gen.to_le_bytes()].concat())
}
pub fn inbox_id(user: &str) -> String {
    crypto::hash_hex(&[b"inbox", user.as_bytes()])
}
pub fn self_id(user: &str) -> String {
    crypto::hash_hex(&[b"self", user.as_bytes()])
}
pub fn dm_id(a: &str, b: &str) -> String {
    let (x, y) = if a < b { (a, b) } else { (b, a) };
    crypto::hash_hex(&[b"dm", x.as_bytes(), y.as_bytes()])
}

pub struct NewDevice {
    pub cert: DeviceCert,
    pub seed: Key,
    pub noise: Key,
}
pub fn new_device(name: &str, platform: &str) -> NewDevice {
    let (seed, noise): (Key, Key) = (crypto::random(), crypto::random());
    let cert = DeviceCert {
        id: crypto::sign_public(&seed),
        noise: hex::encode(crypto::dh_public(&noise)),
        name: name.into(),
        platform: platform.into(),
        added: now(),
    };
    NewDevice { cert, seed, noise }
}

pub fn seal_for_devices(b: &mut UserBody, secret: &Key) -> Result<()> {
    b.enc_for.clear();
    for d in b.devices.iter().filter(|d| !b.revoked.contains_key(&d.id)) {
        let k = crypto::key_from_hex(&d.noise)?;
        b.enc_for.insert(d.id.clone(), crypto::seal(&k, b"enc", secret).into());
    }
    Ok(())
}

pub fn current_user(c: &Connection, user: &str) -> Result<Option<(UserBody, Signed)>> {
    let b: Option<Vec<u8>> = c.prepare_cached("SELECT rec FROM users WHERE user=?")?.query_row([user], |r| r.get(0)).optional()?;
    b.map(|b| {
        let s: Signed = from_cbor(&b)?;
        Ok((from_cbor(&s.body)?, s))
    })
    .transpose()
}

impl Core {
    fn install_identity(self: &Arc<Self>, c: &Connection, fx: &mut Fx, me: Me) -> Result<()> {
        me.save(c)?;
        *self.me.write() = Some(me.clone());
        let t = now();
        for (chat, kind) in [(self_id(&me.user), "self"), (inbox_id(&me.user), "inbox")] {
            c.execute("INSERT OR IGNORE INTO chats(chat,kind,peer,joined) VALUES(?,?,?,?)", params![chat, kind, me.user, t])?;
        }
        let k0 = me.enc_key(0).or_else(|| me.enc.values().next().and_then(|k| crypto::key_from_hex(k).ok())).ok_or_else(|| anyhow!("no key"))?;
        let k = crypto::derive("hamsaye 2026 self chat v1", &k0);
        c.execute("INSERT OR IGNORE INTO ckeys(chat,kid,key,ts) VALUES(?,?,?,0)", params![self_id(&me.user), "s0", hex::encode(k)])?;
        fx.chats.insert(self_id(&me.user));
        Ok(())
    }

    pub fn setup_new(self: &Arc<Self>, name: &str, avatar: &str, words: Option<&str>) -> Result<()> {
        if self.me.read().is_some() {
            bail!("already_set_up");
        }
        let root: Key = match words {
            Some(w) => bip39::Mnemonic::parse_normalized(&w.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" "))
                .map_err(|_| anyhow!("bad_phrase"))?
                .to_entropy()
                .try_into()
                .map_err(|_| anyhow!("bad_phrase"))?,
            None => crypto::random(),
        };
        let d = new_device(&self.cfg.device_name, &self.cfg.platform);
        let user = crypto::sign_public(&root);
        let secret = enc_from_root(&root, 0);
        let mut body = UserBody {
            user: user.clone(),
            ver: now(),
            devices: vec![d.cert.clone()],
            revoked: Default::default(),
            gen: 0,
            enc_pub: hex::encode(crypto::dh_public(&secret)),
            enc_for: Default::default(),
        };
        seal_for_devices(&mut body, &secret)?;
        let me = Me {
            user,
            dev: d.cert.id.clone(),
            dev_seed: hex::encode(d.seed),
            noise: hex::encode(d.noise),
            root: Some(hex::encode(root)),
            enc: [(0, hex::encode(secret))].into(),
        };
        self.write(|c, fx| {
            self.install_identity(c, fx, me)?;
            if words.is_some() {
                db::kv_set(c, "restored", &now().to_string())?;
            }
            self.apply_user(c, fx, &Signed::new(&root, "user", &body))?;
            // after a restore the old profile arrives from colleagues, so do not overwrite it with an empty one
            if !name.trim().is_empty() {
                self.put_profile(c, fx, Profile { name: name.trim().into(), avatar: avatar.into(), ..Default::default() })?;
            }
            Ok(())
        })?;
        self.net.wake.notify_waiters();
        Ok(())
    }

    pub fn setup_linked(self: &Arc<Self>, d: NewDevice, rec: Signed, profile: Option<Signed>, secrets: Vec<(u32, String)>, team: String) -> Result<()> {
        let body = rec.open_user()?;
        if !body.devices.contains(&d.cert) {
            bail!("the other device did not add this one");
        }
        let me = Me {
            user: body.user.clone(),
            dev: d.cert.id.clone(),
            dev_seed: hex::encode(d.seed),
            noise: hex::encode(d.noise),
            root: None,
            enc: secrets.into_iter().collect(),
        };
        self.write(|c, fx| {
            db::kv_set(c, "team", &team)?;
            self.install_identity(c, fx, me)?;
            self.apply_user(c, fx, &rec)?;
            if let Some(p) = profile {
                self.apply_profile(c, fx, &p)?;
            }
            Ok(())
        })?;
        self.net.wake.notify_waiters();
        Ok(())
    }

    /// Accepts a signed device list. Devices and removals only ever accumulate.
    pub fn apply_user(&self, c: &Connection, fx: &mut Fx, rec: &Signed) -> Result<bool> {
        let b = rec.open_user()?;
        let mine = b.user == self.my_user();
        let cur = current_user(c, &b.user)?;
        if let Some((_, s)) = &cur {
            if s == rec {
                return Ok(false);
            }
        } else if db::count(c, "SELECT count(*) FROM users", &[])? > 5000 {
            bail!("directory is full");
        }
        let blob = to_cbor(rec);
        let mut changed = false;
        for d in &b.devices {
            // a device id belongs to whoever certified it first
            changed |= c.prepare_cached("INSERT OR IGNORE INTO devices(dev,user,noise,name,platform,added) VALUES(?,?,?,?,?,?)")?.execute(params![d.id, b.user, d.noise, d.name, d.platform, d.added])? > 0;
        }
        for (d, ts) in &b.revoked {
            changed |= c.prepare_cached("UPDATE devices SET revoked=? WHERE dev=? AND user=? AND (revoked IS NULL OR revoked>?)")?.execute(params![ts, d, b.user, ts])? > 0;
        }
        let newer = cur.as_ref().map_or(true, |(x, s)| (b.ver, &rec.sig) > (x.ver, &s.sig));
        if newer {
            if let Some((x, s)) = &cur {
                if x.devices.iter().any(|d| !b.devices.contains(d)) || x.revoked.keys().any(|d| !b.revoked.contains_key(d)) {
                    c.execute("INSERT OR IGNORE INTO user_old(user,ver,rec) VALUES(?,?,?)", params![x.user, x.ver, to_cbor(s)])?;
                }
            }
            for d in &b.devices {
                c.execute("UPDATE devices SET name=? WHERE dev=? AND user=?", params![d.name, d.id, b.user])?;
            }
            c.execute("INSERT OR REPLACE INTO users(user,ver,rec,enc_pub,gen) VALUES(?,?,?,?,?)", params![b.user, b.ver, blob, b.enc_pub, b.gen])?;
            changed = true;
        } else if changed {
            c.execute("INSERT OR IGNORE INTO user_old(user,ver,rec) VALUES(?,?,?)", params![b.user, b.ver, blob])?;
        }
        if !changed {
            return Ok(false);
        }
        fx.relay_users.push(rec.clone());
        fx.ui.push(json!({"ev":"people"}));
        if mine {
            let mut me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
            if b.revoked.contains_key(&me.dev) {
                fx.removed = true;
                return Ok(true);
            }
            if !me.enc.contains_key(&b.gen) {
                let k = match (&me.root, b.enc_for.get(&me.dev)) {
                    (Some(_), _) => Some(enc_from_root(&me.root_key()?, b.gen).to_vec()),
                    (None, Some(s)) => crypto::unseal(&me.noise_key(), b"enc", s).ok(),
                    _ => None,
                };
                if let Some(k) = k {
                    me.enc.insert(b.gen, hex::encode(k));
                    me.save(c)?;
                    *self.me.write() = Some(me.clone());
                    self.retry_undecrypted(c, fx, &inbox_id(&me.user))?;
                }
            }
            // two devices edited the list at once, or this one was restored from the phrase: publish the union
            if me.root.is_some() {
                let (latest, _) = current_user(c, &b.user)?.expect("just stored");
                let missing: i64 = {
                    let all: Vec<(String, Option<i64>)> = {
                        let mut st = c.prepare("SELECT dev, revoked FROM devices WHERE user=?")?;
                        let v = st.query_map([&b.user], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                        v
                    };
                    all.iter().filter(|(d, r)| !latest.devices.iter().any(|x| &x.id == d) || (r.is_some() && !latest.revoked.contains_key(d))).count() as i64
                };
                if missing > 0 {
                    self.publish_user(c, fx, |_| {})?;
                }
            }
        }
        Ok(true)
    }

    /// Re-signs my device list after `edit`, always including every device and removal known here.
    pub fn publish_user(&self, c: &Connection, fx: &mut Fx, edit: impl FnOnce(&mut UserBody)) -> Result<UserBody> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let root = me.root_key()?;
        let (mut b, _) = current_user(c, &me.user)?.ok_or_else(|| anyhow!("no record"))?;
        {
            let mut st = c.prepare("SELECT dev,noise,name,platform,added,revoked FROM devices WHERE user=?")?;
            let mut rows = st.query([&me.user])?;
            while let Some(r) = rows.next()? {
                let id: String = r.get(0)?;
                if !b.devices.iter().any(|d| d.id == id) {
                    b.devices.push(DeviceCert { id: id.clone(), noise: r.get(1)?, name: r.get(2)?, platform: r.get(3)?, added: r.get(4)? });
                }
                if let Some(t) = r.get::<_, Option<i64>>(5)? {
                    b.revoked.entry(id).or_insert(t);
                }
            }
        }
        edit(&mut b);
        b.ver = now().max(b.ver + 1);
        let secret = enc_from_root(&root, b.gen);
        b.enc_pub = hex::encode(crypto::dh_public(&secret));
        seal_for_devices(&mut b, &secret)?;
        self.apply_user(c, fx, &Signed::new(&root, "user", &b))?;
        Ok(b)
    }

    pub fn remove_device(self: &Arc<Self>, dev: &str) -> Result<()> {
        if dev == self.my_dev() {
            bail!("cannot_remove_self");
        }
        self.write(|c, fx| {
            if db::device_user(c, dev)?.map(|x| x.0) != Some(self.my_user()) {
                bail!("not your device");
            }
            self.publish_user(c, fx, |b| {
                b.revoked.insert(dev.into(), now());
                b.gen += 1;
            })?;
            // the lost device knew every chat key, so all of them change
            let chats: Vec<String> = {
                let mut st = c.prepare("SELECT chat FROM chats WHERE kind IN ('dm','group','channel','self')")?;
                let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                v
            };
            for chat in chats {
                self.rotate_key(c, fx, &chat)?;
            }
            Ok(())
        })?;
        // tell it (and everyone else) before hanging up
        if let Some(conn) = self.net.get(dev) {
            conn.close_soon();
        }
        Ok(())
    }

    pub fn rename_device(self: &Arc<Self>, dev: &str, name: &str) -> Result<()> {
        self.write(|c, fx| {
            self.publish_user(c, fx, |b| {
                if let Some(d) = b.devices.iter_mut().find(|d| d.id == dev) {
                    d.name = name.chars().take(60).collect();
                }
            })?;
            Ok(())
        })
    }

    pub fn put_profile(&self, c: &Connection, fx: &mut Fx, mut p: Profile) -> Result<()> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let last: i64 = c.query_row("SELECT coalesce(max(ts),0) FROM profiles WHERE user=?", [&me.user], |r| r.get(0))?;
        p.ts = now().max(last + 1);
        p.user = me.user.clone();
        p.dev = me.dev.clone();
        self.apply_profile(c, fx, &Signed::new(&me.seed(), "profile", &p))?;
        Ok(())
    }

    pub fn apply_profile(&self, c: &Connection, fx: &mut Fx, rec: &Signed) -> Result<bool> {
        let p: Profile = from_cbor(&rec.body)?;
        crypto::verify(&p.dev, "profile", &rec.body, &rec.sig)?;
        match db::device_user(c, &p.dev)? {
            Some((u, r)) if u == p.user && r.map_or(true, |r| p.ts <= r) => {}
            _ => bail!("profile from an unknown device"),
        }
        if p.name.chars().count() > 80 || p.about.len() > 1000 || p.avatar.len() > 90_000 || p.status.len() > 300 {
            bail!("profile too large");
        }
        if !p.avatar.is_empty() && !p.avatar.starts_with("data:image/") {
            bail!("bad avatar");
        }
        let cur: Option<i64> = c.prepare_cached("SELECT ts FROM profiles WHERE user=?")?.query_row([&p.user], |r| r.get(0)).optional()?;
        if cur.map_or(false, |t| t >= p.ts) || p.ts > now() + 86_400_000 {
            return Ok(false);
        }
        c.execute("INSERT OR REPLACE INTO profiles(user,ts,rec,name,about,avatar,status) VALUES(?,?,?,?,?,?,?)", params![p.user, p.ts, to_cbor(rec), p.name, p.about, p.avatar, p.status])?;
        fx.ui.push(json!({"ev":"people"}));
        Ok(true)
    }

    pub fn phrase(&self) -> Result<String> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        Ok(bip39::Mnemonic::from_entropy(&me.root_key()?).map_err(|e| anyhow!("{e}"))?.to_string())
    }

    pub fn people_json(&self) -> Result<Value> {
        let online = self.net.online_users();
        let c = self.db.lock();
        let me = self.my_user();
        let mut devs: std::collections::HashMap<String, (i64, Vec<Value>)> = Default::default();
        {
            let mut st = c.prepare_cached("SELECT user,dev,name,platform,seen,added FROM devices WHERE revoked IS NULL ORDER BY added")?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let e = devs.entry(r.get(0)?).or_default();
                let seen: i64 = r.get(4)?;
                let dev: String = r.get(1)?;
                e.0 = e.0.max(seen);
                e.1.push(json!({"id":dev,"name":r.get::<_,String>(2)?,"platform":r.get::<_,String>(3)?,"seen":seen,"added":r.get::<_,i64>(5)?,"online":self.net.get(&dev).is_some()}));
            }
        }
        let mut st = c.prepare_cached("SELECT user,name,about,avatar,status FROM profiles ORDER BY name COLLATE NOCASE")?;
        let mut rows = st.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let u: String = r.get(0)?;
            let (seen, d) = devs.remove(&u).unwrap_or_default();
            let presence = if u == me { Some("on".to_string()) } else { online.get(&u).cloned() };
            out.push(json!({"id":u,"name":r.get::<_,String>(1)?,"about":r.get::<_,String>(2)?,"avatar":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?,
                "seen":seen,"devices":d,"on":presence,"me":u==me,
                "verified":db::state_get(&c,&format!("verified:{u}"))?.unwrap_or(false.into()),
                "blocked":db::state_get(&c,&format!("block:{u}"))?.unwrap_or(false.into())}));
        }
        Ok(Value::Array(out))
    }
}
