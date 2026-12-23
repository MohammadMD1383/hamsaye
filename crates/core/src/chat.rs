//! Chats as sets of per-device logs. Everything visible is computed from log entries, in an order all devices agree on.
use crate::{
    crypto::{self, Key},
    db::{self, chat_vv, merge_vv, parse_vv},
    identity::*,
    now,
    wire::*,
    Core, Fx,
};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct FileRef {
    pub root: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub mime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// seconds, for audio and video
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dur: Option<f64>,
    /// tiny preview as a data URL
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Poll {
    pub q: String,
    pub opts: Vec<String>,
    #[serde(default)]
    pub multi: bool,
    #[serde(default)]
    pub anon: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MsgBody {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// original author when forwarded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fwd: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<Poll>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Ev {
    Create { kind: String, #[serde(default)] nonce: String, #[serde(default)] name: String, #[serde(default)] about: String, #[serde(default)] avatar: String, members: Vec<String> },
    Meta { #[serde(default)] name: Option<String>, #[serde(default)] about: Option<String>, #[serde(default)] avatar: Option<String>, #[serde(default)] ttl: Option<i64> },
    Add { users: Vec<String> },
    Remove { user: String, cut: VV },
    Role { user: String, role: String },
    Join,
    Leave,
    Msg(MsgBody),
    Edit { id: String, text: String, #[serde(default)] mentions: Vec<String> },
    Del { ids: Vec<String> },
    React { id: String, emoji: String, on: bool },
    Pin { id: String, on: bool },
    Vote { id: String, opts: Vec<u32> },
    Close { id: String },
    State { key: String, val: Value },
    Invite { chat: String, kind: String, peer: Option<String>, keys: Vec<(String, String, i64)> },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub created: bool,
    pub name: String,
    pub about: String,
    pub avatar: String,
    pub ttl: i64,
    pub members: BTreeMap<String, String>,
    pub ever: BTreeSet<String>,
    pub ever_admin: BTreeSet<String>,
    pub cuts: BTreeMap<String, BTreeMap<String, u64>>,
}

#[derive(PartialEq, Debug)]
pub enum Ingest {
    New,
    Dup,
    Gap,
}

fn is_admin(r: Option<&String>) -> bool {
    matches!(r.map(|s| s.as_str()), Some("owner") | Some("admin"))
}

pub fn chat_kind(c: &Connection, chat: &str) -> Result<Option<(String, Option<String>)>> {
    Ok(c.prepare_cached("SELECT kind,peer FROM chats WHERE chat=?")?.query_row([chat], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}
pub fn chat_state(c: &Connection, chat: &str) -> Result<State> {
    let s: Option<String> = c.prepare_cached("SELECT state FROM chats WHERE chat=?")?.query_row([chat], |r| r.get(0)).optional()?;
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

/// May this person receive the log of this chat?
pub fn entitled(c: &Connection, chat: &str, user: &str, me: &str) -> Result<bool> {
    let Some((kind, peer)) = chat_kind(c, chat)? else { return Ok(false) };
    if user == me {
        return Ok(true);
    }
    Ok(match kind.as_str() {
        "self" => false,
        "inbox" | "dm" => peer.as_deref() == Some(user),
        "public" => true,
        _ => {
            let st = chat_state(c, chat)?;
            // before the first entry arrives nobody is known; asking is harmless because there is nothing to give
            st.members.contains_key(user) || !st.created
        }
    })
}

fn current_key(c: &Connection, chat: &str) -> Result<(String, Key)> {
    let (kid, k): (String, String) = c
        .prepare_cached("SELECT kid,key FROM ckeys WHERE chat=? ORDER BY ts DESC, kid DESC LIMIT 1")?
        .query_row([chat], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| anyhow!("no key for this chat yet"))?;
    Ok((kid, crypto::key_from_hex(&k)?))
}

fn row_env(r: &rusqlite::Row) -> rusqlite::Result<Env> {
    Ok(Env {
        h: Head { chat: r.get(0)?, dev: r.get(1)?, seq: r.get::<_, i64>(2)? as u64, user: r.get(3)?, ts: r.get(4)?, prev: r.get(5)?, kid: r.get(6)?, cth: r.get(7)?, exp: r.get(8)? },
        sig: r.get(9)?,
        ct: r.get::<_, Option<Vec<u8>>>(10)?.map(Into::into),
    })
}
const ENV_COLS: &str = "chat,dev,seq,user,ts,prev,kid,cth,exp,sig,ct";

/// What `have` lacks, oldest first, cut to one batch.
pub fn missing(c: &Connection, chat: &str, have: &VV) -> Result<(Vec<Env>, bool)> {
    let mut all = vec![];
    let mut more = false;
    for (dev, top) in chat_vv(c, chat)? {
        let from = have.get(&dev).copied().unwrap_or(0);
        if from >= top {
            continue;
        }
        let mut st = c.prepare_cached(&format!("SELECT {ENV_COLS} FROM envs WHERE chat=? AND dev=? AND seq>? ORDER BY seq LIMIT 400"))?;
        let v: Vec<Env> = st.query_map(params![chat, dev, from as i64], row_env)?.collect::<rusqlite::Result<_>>()?;
        more |= v.last().map_or(false, |e| e.h.seq < top);
        all.extend(v);
    }
    all.sort_by(|a, b| (a.h.ts, &a.h.dev, a.h.seq).cmp(&(b.h.ts, &b.h.dev, b.h.seq)));
    let (mut n, mut bytes) = (0, 0);
    while n < all.len() && n < 400 && bytes < 1 << 20 {
        bytes += all[n].size();
        n += 1;
    }
    more |= n < all.len();
    all.truncate(n);
    Ok((all, more))
}

pub fn env_by_id(c: &Connection, chat: &str, id: &str) -> Result<Option<Env>> {
    Ok(c.prepare_cached(&format!("SELECT {ENV_COLS} FROM envs WHERE id=? AND chat=?"))?.query_row([id, chat], row_env).optional()?)
}

impl Core {
    pub fn ingest(&self, c: &Connection, fx: &mut Fx, env: &Env) -> Result<Ingest> {
        let id = env.check()?;
        let h = &env.h;
        let (kind, peer) = chat_kind(c, &h.chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        match db::device_user(c, &h.dev)? {
            Some((u, rev)) if u == h.user => {
                if rev.map_or(false, |r| h.ts > r) {
                    bail!("written by a removed device");
                }
            }
            _ => bail!("written by an unknown device"),
        }
        if kind == "self" && h.user != self.my_user() || kind == "dm" && h.user != self.my_user() && Some(&h.user) != peer.as_ref() {
            bail!("not a participant");
        }
        let last: Option<(i64, String, i64)> = c.prepare_cached("SELECT seq,id,ts FROM envs WHERE chat=? AND dev=? ORDER BY seq DESC LIMIT 1")?.query_row([&h.chat, &h.dev], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let (top, prev, pts) = last.map_or((0, String::new(), 0), |l| (l.0 as u64, l.1, l.2));
        if h.seq <= top {
            if let Some(ct) = &env.ct {
                // we only had the header; now someone supplied the content
                let n = c.prepare_cached("UPDATE envs SET ct=?, dec=0 WHERE id=? AND ct IS NULL AND dec=3")?.execute(params![ct.as_ref() as &[u8], id])?;
                if n > 0 {
                    self.open_env(c, fx, env, &id)?;
                    return Ok(Ingest::New);
                }
            }
            return Ok(Ingest::Dup);
        }
        if h.seq != top + 1 {
            return Ok(Ingest::Gap);
        }
        if h.prev != prev || h.ts < pts {
            bail!("log is forked or out of order");
        }
        self.store_env(c, env, &id)?;
        self.open_env(c, fx, env, &id)?;
        fx.announce.insert(h.chat.clone());
        Ok(Ingest::New)
    }

    fn store_env(&self, c: &Connection, env: &Env, id: &str) -> Result<()> {
        let h = &env.h;
        // dec: 0 waiting for a key, 1 applied, 2 not for us, 3 header only
        c.prepare_cached("INSERT INTO envs(chat,dev,seq,user,ts,id,prev,kid,cth,exp,sig,ct,dec) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")?.execute(params![
            h.chat, h.dev, h.seq as i64, h.user, h.ts, id, h.prev, h.kid, h.cth, h.exp, env.sig, env.ct.as_ref().map(|b| b.as_ref() as &[u8]), if env.ct.is_some() { 0 } else { 3 }
        ])?;
        Ok(())
    }

    fn open_env(&self, c: &Connection, fx: &mut Fx, env: &Env, id: &str) -> Result<()> {
        let h = &env.h;
        let Some(ct) = &env.ct else { return Ok(()) };
        let aad = Env::aad(&h.chat, &h.dev, h.seq);
        let set = |n: i64| c.prepare_cached("UPDATE envs SET dec=? WHERE id=?").and_then(|mut s| s.execute(params![n, id]));
        let pt = if let Some(gen) = h.kid.strip_prefix('g') {
            let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
            if h.chat != inbox_id(&me.user) {
                set(2)?;
                return Ok(());
            }
            let Some(k) = gen.parse().ok().and_then(|g| me.enc_key(g)) else { return Ok(()) };
            crypto::unseal(&k, &aad, ct)
        } else {
            let k: Option<String> = c.prepare_cached("SELECT key FROM ckeys WHERE chat=? AND kid=?")?.query_row([&h.chat, &h.kid], |r| r.get(0)).optional()?;
            let Some(k) = k else { return Ok(()) };
            crypto::decrypt(&crypto::key_from_hex(&k)?, &aad, ct)
        };
        let ev: Result<Ev> = pt.and_then(|p| Ok(serde_json::from_slice(&p)?));
        match ev {
            Ok(ev) => {
                set(1)?;
                // an entry we cannot apply must not block the rest of the log
                if let Err(e) = self.apply(c, fx, h, id, ev) {
                    tracing::debug!("entry ignored: {e}");
                }
            }
            Err(e) => {
                tracing::debug!("unreadable entry: {e}");
                set(2)?;
            }
        }
        Ok(())
    }

    pub fn retry_undecrypted(&self, c: &Connection, fx: &mut Fx, chat: &str) -> Result<()> {
        let v: Vec<Env> = {
            let mut st = c.prepare_cached(&format!("SELECT {ENV_COLS} FROM envs WHERE chat=? AND dec=0 ORDER BY ts,seq"))?;
            let v = st.query_map([chat], row_env)?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for e in v {
            self.open_env(c, fx, &e, &e.id())?;
        }
        Ok(())
    }

    fn apply(&self, c: &Connection, fx: &mut Fx, h: &Head, id: &str, ev: Ev) -> Result<()> {
        let me = self.my_user();
        let chat = h.chat.as_str();
        let (kind, _) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        if kind == "inbox" {
            if let Ev::Invite { chat, kind, peer: _, keys } = ev {
                return self.accept_invite(c, fx, &h.user, &chat, &kind, keys);
            }
            bail!("unexpected inbox entry");
        }
        match ev {
            Ev::Invite { .. } => bail!("misplaced invite"),
            Ev::State { key, val } => {
                if kind != "self" {
                    bail!("misplaced state");
                }
                let n = c.prepare_cached("INSERT INTO state(key,val,ts) VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET val=excluded.val, ts=excluded.ts WHERE excluded.ts>=state.ts")?.execute(params![key, val.to_string(), h.ts])?;
                if n > 0 {
                    self.state_changed(c, fx, &key)?;
                }
            }
            Ev::Create { .. } | Ev::Meta { .. } | Ev::Add { .. } | Ev::Remove { .. } | Ev::Role { .. } | Ev::Join | Ev::Leave => {
                let js = serde_json::to_string(&ev)?;
                c.prepare_cached("INSERT OR IGNORE INTO admin(id,chat,ts,user,dev,seq,json) VALUES(?,?,?,?,?,?,?)")?.execute(params![id, chat, h.ts, h.user, h.dev, h.seq as i64, js])?;
                self.recompute(c, fx, chat)?;
                fx.announce.insert(chat.into());
            }
            Ev::Msg(m) => {
                if m.text.len() > 64_000 || m.files.len() > 50 || m.files.iter().any(|f| crypto::key_from_hex(&f.root).is_err() || f.thumb.as_ref().map_or(false, |t| t.len() > 20_000 || !t.starts_with("data:image/"))) {
                    bail!("message out of bounds");
                }
                if m.poll.as_ref().map_or(false, |p| p.opts.len() < 2 || p.opts.len() > 20) {
                    bail!("bad poll");
                }
                if h.exp.map_or(false, |e| e <= now()) {
                    return Ok(());
                }
                let mention = h.user != me && (m.mentions.contains(&me) || m.mentions.iter().any(|x| x == "all"));
                let reply_me = m.reply.as_ref().map_or(Ok(false), |r| c.prepare_cached("SELECT 1 FROM msgs WHERE id=? AND user=?")?.exists([r, &me]))? && h.user != me;
                let media = m.files.first().map(|f| if f.voice { "voice" } else if f.mime.starts_with("image/") || f.mime.starts_with("video/") { "media" } else { "file" }).or(if m.text.contains("http://") || m.text.contains("https://") { Some("link") } else { None });
                c.prepare_cached("INSERT OR IGNORE INTO msgs(id,chat,ts,user,dev,seq,kind,base,mention,media,exp) VALUES(?,?,?,?,?,?,'msg',?,?,?,?)")?.execute(params![
                    id, chat, h.ts, h.user, h.dev, h.seq as i64, serde_json::to_string(&m)?, mention || reply_me, media, h.exp
                ])?;
                for f in &m.files {
                    c.prepare_cached("INSERT OR IGNORE INTO file_refs(root,chat,msg) VALUES(?,?,?)")?.execute([&f.root, chat, id])?;
                    c.prepare_cached("INSERT OR IGNORE INTO files(root,name,size,mime,state,ts) VALUES(?,?,?,?,'remote',?)")?.execute(params![f.root, f.name, f.size as i64, f.mime, now()])?;
                    fx.autofetch.insert(f.root.clone());
                }
                self.rebuild(c, fx, id)?;
                if h.user != me && !m.silent && now() - h.ts < 7 * 86_400_000 {
                    fx.notify.push((chat.into(), id.into()));
                }
            }
            Ev::Edit { ref id, .. } | Ev::React { ref id, .. } | Ev::Pin { ref id, .. } | Ev::Vote { ref id, .. } | Ev::Close { ref id } => {
                let target = id.clone();
                self.add_op(c, fx, h, id_of(h), &target, &ev)?;
            }
            Ev::Del { ref ids } => {
                for (i, t) in ids.clone().iter().enumerate().take(500) {
                    self.add_op(c, fx, h, format!("{}:{i}", id_of(h)), t, &ev)?;
                }
            }
        }
        fx.chats.insert(chat.into());
        Ok(())
    }

    fn add_op(&self, c: &Connection, fx: &mut Fx, h: &Head, op_id: String, target: &str, ev: &Ev) -> Result<()> {
        c.prepare_cached("INSERT OR IGNORE INTO ops(id,chat,target,ts,user,json) VALUES(?,?,?,?,?,?)")?.execute(params![op_id, h.chat, target, h.ts, h.user, serde_json::to_string(ev)?])?;
        self.rebuild(c, fx, target)
    }

    /// Recomputes one message from its original text plus every operation on it.
    pub fn rebuild(&self, c: &Connection, fx: &mut Fx, id: &str) -> Result<()> {
        let row: Option<(i64, String, String, String, String, i64)> = c.prepare_cached("SELECT rid,chat,user,base,kind,hidden FROM msgs WHERE id=?")?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional()?;
        let Some((rid, chat, author, base, kind, hidden)) = row else { return Ok(()) };
        if kind != "msg" {
            return Ok(());
        }
        let mut m: MsgBody = serde_json::from_str(&base)?;
        let st = chat_state(c, &chat)?;
        let (ck, _) = chat_kind(c, &chat)?.unwrap_or_default();
        let admin = |u: &str| st.ever_admin.contains(u);
        let (mut deleted, mut pinned, mut edited, mut closed) = (false, false, 0i64, false);
        let mut reacts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut votes: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        {
            let mut q = c.prepare_cached("SELECT user,ts,json FROM ops WHERE target=? AND chat=? ORDER BY ts,id")?;
            let mut rows = q.query([id, &chat])?;
            while let Some(r) = rows.next()? {
                let (u, ts): (String, i64) = (r.get(0)?, r.get(1)?);
                match serde_json::from_str::<Ev>(&r.get::<_, String>(2)?)? {
                    Ev::Edit { text, mentions, .. } if u == author && text.len() <= 64_000 => {
                        m.text = text;
                        m.mentions = mentions;
                        edited = ts;
                    }
                    Ev::Del { .. } if u == author || admin(&u) => deleted = true,
                    Ev::Pin { on, .. } if ck == "dm" || ck == "self" || admin(&u) => pinned = on,
                    Ev::React { emoji, on, .. } if emoji.chars().count() <= 8 => {
                        let v = reacts.entry(emoji).or_default();
                        v.retain(|x| x != &u);
                        if on {
                            v.push(u);
                        }
                    }
                    Ev::Vote { mut opts, .. } if !closed => {
                        if let Some(p) = &m.poll {
                            opts.retain(|o| (*o as usize) < p.opts.len());
                            opts.dedup();
                            if !p.multi {
                                opts.truncate(1);
                            }
                            votes.insert(u, opts);
                        }
                    }
                    Ev::Close { .. } if u == author || admin(&u) => closed = true,
                    _ => {}
                }
            }
        }
        reacts.retain(|_, v| !v.is_empty());
        votes.retain(|_, v| !v.is_empty());
        let view = if deleted {
            // drop the content everywhere, but keep the header so the log stays whole
            c.prepare_cached("UPDATE envs SET ct=NULL WHERE id=?")?.execute([id])?;
            c.prepare_cached("UPDATE msgs SET base='{}' WHERE rid=?")?.execute([rid])?;
            self.drop_refs(c, id)?;
            json!({ "deleted": true })
        } else {
            let mut v = serde_json::to_value(&m)?;
            let o = v.as_object_mut().unwrap();
            if edited > 0 {
                o.insert("edited".into(), edited.into());
            }
            if !reacts.is_empty() {
                o.insert("reactions".into(), json!(reacts));
            }
            if m.poll.is_some() {
                o.insert("votes".into(), json!(votes));
                o.insert("closed".into(), closed.into());
            }
            v
        };
        let visible = hidden == 2 || self.author_allowed(c, &chat, &ck, &st, id, &author)?;
        let hid = if hidden == 2 { 2 } else if visible { 0 } else { 1 };
        c.prepare_cached("UPDATE msgs SET view=?,deleted=?,pinned=?,hidden=? WHERE rid=?")?.execute(params![view.to_string(), deleted, pinned && !deleted, hid, rid])?;
        let mut body = if deleted || hid > 0 { String::new() } else { m.text.clone() };
        if !deleted && hid == 0 {
            for f in &m.files {
                body.push(' ');
                body.push_str(&f.name);
            }
            if let Some(p) = &m.poll {
                body.push(' ');
                body.push_str(&p.q);
            }
        }
        db::fts_put(c, rid, body.trim())?;
        c.prepare_cached("UPDATE chats SET last_ts=max(last_ts,(SELECT ts FROM msgs WHERE rid=?)) WHERE chat=?")?.execute(params![rid, chat])?;
        fx.chats.insert(chat.clone());
        fx.ui.push(json!({"ev":"touch","chat":chat,"id":id}));
        Ok(())
    }

    fn drop_refs(&self, c: &Connection, msg: &str) -> Result<()> {
        c.prepare_cached("DELETE FROM file_refs WHERE msg=?")?.execute([msg])?;
        Ok(())
    }

    fn author_allowed(&self, c: &Connection, chat: &str, kind: &str, st: &State, id: &str, author: &str) -> Result<bool> {
        if matches!(kind, "dm" | "self") {
            return Ok(true);
        }
        let member = st.members.contains_key(author);
        if !member && !st.ever.contains(author) || kind == "channel" && !st.ever_admin.contains(author) {
            return Ok(false);
        }
        if !member {
            if let Some(cut) = st.cuts.get(author) {
                let (dev, seq): (String, i64) = c.prepare_cached("SELECT dev,seq FROM msgs WHERE id=? AND chat=?")?.query_row([id, chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
                return Ok(seq as u64 <= cut.get(&dev).copied().unwrap_or(0));
            }
        }
        Ok(true)
    }

    /// Replays every membership entry in (time, id) order, checking each against the rights its author had at that point.
    fn recompute(&self, c: &Connection, fx: &mut Fx, chat: &str) -> Result<()> {
        let me = self.my_user();
        let (kind, peer) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        let rows: Vec<(String, i64, String, String, i64, String)> = {
            let mut q = c.prepare_cached("SELECT id,ts,user,dev,seq,json FROM admin WHERE chat=? ORDER BY ts,id")?;
            let v = q.query_map([chat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        let old = chat_state(c, chat)?;
        let mut s = State::default();
        let mut order: Vec<String> = vec![];
        let mut log: Vec<(String, i64, String, String, i64, Value)> = vec![];
        // the creation entry comes first whatever its clock said
        let is_create = |j: &str| j.contains("\"t\":\"create\"");
        let sorted = rows.iter().filter(|r| is_create(&r.5)).chain(rows.iter().filter(|r| !is_create(&r.5)));
        for (id, ts, user, dev, seq, js) in sorted {
            let ev: Ev = serde_json::from_str(js)?;
            let role = s.members.get(user).cloned();
            let admin = is_admin(role.as_ref());
            let ok = match ev {
                Ev::Create { kind: k, nonce, name, about, avatar, members } => {
                    let valid = match k.as_str() {
                        "dm" => kind == "dm",
                        "group" | "channel" | "public" => k == kind && chat == group_id(user, &nonce),
                        _ => false,
                    };
                    if !valid || s.created {
                        false
                    } else {
                        s.created = true;
                        s.name = name;
                        s.about = about;
                        s.avatar = avatar;
                        if k == "dm" {
                            for u in [Some(me.clone()), peer.clone()].into_iter().flatten() {
                                s.members.insert(u.clone(), "member".into());
                                s.ever.insert(u);
                            }
                        } else {
                            s.members.insert(user.clone(), "owner".into());
                            s.ever.insert(user.clone());
                            s.ever_admin.insert(user.clone());
                            order.push(user.clone());
                            for u in members {
                                if s.members.insert(u.clone(), "member".into()).as_deref() == Some("owner") {
                                    s.members.insert(u.clone(), "owner".into());
                                } else {
                                    s.ever.insert(u.clone());
                                    order.push(u);
                                }
                            }
                        }
                        kind != "dm"
                    }
                }
                Ev::Meta { name, about, avatar, ttl } => {
                    if admin || kind == "dm" || kind == "self" {
                        if kind != "dm" {
                            if let Some(n) = name { s.name = n }
                            if let Some(a) = about { s.about = a }
                            if let Some(a) = avatar { s.avatar = a }
                        }
                        if let Some(t) = ttl { s.ttl = t.max(0) }
                        true
                    } else {
                        false
                    }
                }
                Ev::Add { users } if admin => {
                    for u in users {
                        s.cuts.remove(&u);
                        s.ever.insert(u.clone());
                        if !s.members.contains_key(&u) {
                            s.members.insert(u.clone(), "member".into());
                            order.push(u);
                        }
                    }
                    true
                }
                Ev::Join if kind == "public" && role.is_none() => {
                    s.members.insert(user.clone(), "member".into());
                    s.ever.insert(user.clone());
                    s.cuts.remove(user);
                    order.push(user.clone());
                    true
                }
                Ev::Remove { user: u, cut } if admin && s.members.get(&u).map_or(false, |r| r != "owner") => {
                    s.members.remove(&u);
                    order.retain(|x| x != &u);
                    s.cuts.insert(u, cut);
                    true
                }
                Ev::Leave if role.is_some() && kind != "dm" => {
                    s.members.remove(user);
                    order.retain(|x| x != user);
                    if !s.members.values().any(|r| is_admin(Some(r))) {
                        if let Some(n) = order.first() {
                            s.members.insert(n.clone(), "owner".into());
                            s.ever_admin.insert(n.clone());
                        }
                    }
                    true
                }
                Ev::Role { user: u, role: r } if role.as_deref() == Some("owner") && s.members.contains_key(&u) && &u != user => {
                    if r == "owner" {
                        s.members.insert(user.clone(), "admin".into());
                    }
                    if matches!(r.as_str(), "owner" | "admin" | "member") {
                        if r != "member" {
                            s.ever_admin.insert(u.clone());
                        }
                        s.members.insert(u, r);
                    }
                    true
                }
                _ => false,
            };
            if ok {
                let mut v: Value = serde_json::from_str(js)?;
                if let Some(o) = v.as_object_mut() {
                    o.remove("avatar").map(|_| o.insert("photo".into(), true.into()));
                    o.remove("cut");
                    o.remove("nonce");
                }
                log.push((id.clone(), *ts, user.clone(), dev.clone(), *seq, v));
            }
        }
        c.prepare_cached("UPDATE chats SET state=? WHERE chat=?")?.execute([&serde_json::to_string(&s)?, chat])?;
        for (id, ts, user, dev, seq, v) in &log {
            let n = c.prepare_cached("INSERT OR IGNORE INTO msgs(id,chat,ts,user,dev,seq,kind,base,view) VALUES(?,?,?,?,?,?,'sys','{}',?)")?.execute(params![id, chat, ts, user, dev, seq, json!({ "sys": v }).to_string()])?;
            if n > 0 {
                c.prepare_cached("UPDATE chats SET last_ts=max(last_ts,?) WHERE chat=?")?.execute(params![ts, chat])?;
                fx.ui.push(json!({"ev":"touch","chat":chat,"id":id}));
            }
        }
        // rights changed, so visibility of existing messages may have too
        if old.ever != s.ever || old.ever_admin != s.ever_admin || old.cuts != s.cuts || !old.created && s.created {
            let ids: Vec<String> = {
                let mut q = c.prepare_cached("SELECT id FROM msgs WHERE chat=? AND kind='msg' AND hidden<2 AND deleted=0")?;
                let v = q.query_map([chat], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                v
            };
            for i in ids {
                self.rebuild(c, fx, &i)?;
            }
        }
        fx.chats.insert(chat.into());
        Ok(())
    }

    fn state_changed(&self, c: &Connection, fx: &mut Fx, key: &str) -> Result<()> {
        if let Some((what, arg)) = key.split_once(':') {
            match what {
                "hide" => {
                    c.execute("UPDATE msgs SET hidden=2 WHERE id=?", [arg])?;
                    if let Some(rid) = c.query_row("SELECT rid FROM msgs WHERE id=?", [arg], |r| r.get::<_, i64>(0)).optional()? {
                        db::fts_put(c, rid, "")?;
                    }
                    fx.ui.push(json!({"ev":"touch","id":arg}));
                }
                "clear" => {
                    let ts = db::state_get(c, key)?.and_then(|v| v.as_i64()).unwrap_or(0);
                    c.execute("DELETE FROM fts WHERE rowid IN (SELECT rid FROM msgs WHERE chat=? AND ts<=?)", params![arg, ts])?;
                    c.execute("UPDATE msgs SET hidden=2 WHERE chat=? AND ts<=?", params![arg, ts])?;
                    fx.chats.insert(arg.into());
                    fx.ui.push(json!({"ev":"reload","chat":arg}));
                }
                "verified" | "block" | "nick" => fx.ui.push(json!({"ev":"people"})),
                _ => {
                    fx.chats.insert(arg.into());
                }
            }
        }
        Ok(())
    }

    fn accept_invite(&self, c: &Connection, fx: &mut Fx, from: &str, chat: &str, kind: &str, keys: Vec<(String, String, i64)>) -> Result<()> {
        let me = self.my_user();
        let peer = match kind {
            "dm" => {
                // the id proves which two people this chat is for
                let p = if from == me {
                    let mut q = c.prepare_cached("SELECT user FROM users")?;
                    let us: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                    us.into_iter().find(|u| dm_id(&me, u) == chat)
                } else {
                    Some(from.to_string())
                }
                .ok_or_else(|| anyhow!("unknown person"))?;
                if dm_id(&me, &p) != chat {
                    bail!("chat id does not match its people");
                }
                Some(p)
            }
            "self" if from == me && chat == self_id(&me) => Some(me.clone()),
            "group" | "channel" | "public" => None,
            _ => bail!("unknown chat kind"),
        };
        if let Some((k, _)) = chat_kind(c, chat)? {
            if k != kind {
                bail!("chat kind changed");
            }
            if kind != "dm" && from != me {
                // only someone who runs the group may hand out new keys for it
                let st = chat_state(c, chat)?;
                if st.created && !st.ever_admin.contains(from) {
                    bail!("key from a non-admin");
                }
            }
        }
        let fresh = c.prepare_cached("INSERT OR IGNORE INTO chats(chat,kind,peer,joined,last_ts) VALUES(?,?,?,?,?)")?.execute(params![chat, kind, peer, now(), 0])? > 0;
        let mut added = false;
        for (kid, key, ts) in keys.into_iter().take(1000) {
            crypto::key_from_hex(&key)?;
            if kid.starts_with('g') {
                bail!("reserved key id");
            }
            added |= c.prepare_cached("INSERT OR IGNORE INTO ckeys(chat,kid,key,ts) VALUES(?,?,?,?)")?.execute(params![chat, kid, key, ts.min(now())])? > 0;
        }
        if fresh {
            fx.new_chats.insert(chat.into());
        }
        if added {
            self.retry_undecrypted(c, fx, chat)?;
        }
        fx.chats.insert(chat.into());
        Ok(())
    }

    // ---- writing ----

    /// Adds an entry to my own log and sends it to everyone connected who should have it.
    pub fn append(self: &Arc<Self>, c: &Connection, fx: &mut Fx, chat: &str, ev: &Ev) -> Result<String> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let last: Option<(i64, String, i64)> = c.prepare_cached("SELECT seq,id,ts FROM envs WHERE chat=? AND dev=? ORDER BY seq DESC LIMIT 1")?.query_row([chat, &me.dev], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let t = now();
        // a reply must sort after what it answers even if this clock is slow; ignore clocks that are far ahead
        let newest: i64 = c.prepare_cached("SELECT coalesce(max(ts),0) FROM (SELECT max(ts) ts FROM msgs WHERE chat=?1 AND ts<?2 UNION ALL SELECT max(ts) FROM admin WHERE chat=?1 AND ts<?2)")?.query_row(params![chat, t + 600_000], |r| r.get(0))?;
        let ts = t.max(newest + 1).max(last.as_ref().map_or(0, |l| l.2 + 1));
        let seq = last.as_ref().map_or(1, |l| l.0 as u64 + 1);
        let pt = serde_json::to_vec(ev)?;
        let aad = Env::aad(chat, &me.dev, seq);
        let (kind, peer) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        let (kid, ct) = if kind == "inbox" {
            let (pk, gen): (String, u32) = c.query_row("SELECT enc_pub,gen FROM users WHERE user=?", [peer], |r| Ok((r.get(0)?, r.get(1)?)))?;
            (format!("g{gen}"), crypto::seal(&crypto::key_from_hex(&pk)?, &aad, &pt))
        } else {
            let (kid, k) = current_key(c, chat)?;
            (kid, crypto::encrypt(&k, &aad, &pt))
        };
        let exp = match ev {
            Ev::Msg(_) => Some(chat_state(c, chat)?.ttl).filter(|t| *t > 0).map(|t| ts + t * 1000),
            _ => None,
        };
        let h = Head { chat: chat.into(), user: me.user.clone(), dev: me.dev.clone(), seq, prev: last.map_or(String::new(), |l| l.1), ts, kid, cth: crypto::hash_hex(&[&ct]), exp };
        let mut env = Env { h, sig: vec![], ct: Some(ct.into()) };
        let id = env.id();
        env.sig = crypto::sign(&me.seed(), "env", id.as_bytes());
        self.store_env(c, &env, &id)?;
        self.open_env(c, fx, &env, &id)?;
        fx.announce.insert(chat.into());
        for conn in self.net.all() {
            if entitled(c, chat, &conn.user, &me.user)? {
                conn.push_env(chat, &env);
            }
        }
        Ok(id)
    }

    pub(crate) fn invite(self: &Arc<Self>, c: &Connection, fx: &mut Fx, chat: &str, users: &[String]) -> Result<()> {
        let (kind, _) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        let keys: Vec<(String, String, i64)> = {
            let mut q = c.prepare_cached("SELECT kid,key,ts FROM ckeys WHERE chat=? ORDER BY ts")?;
            let v = q.query_map([chat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for u in users {
            let ib = inbox_id(u);
            c.execute("INSERT OR IGNORE INTO chats(chat,kind,peer,joined) VALUES(?,'inbox',?,?)", params![ib, u, now()])?;
            self.append(c, fx, &ib, &Ev::Invite { chat: chat.into(), kind: kind.clone(), peer: None, keys: keys.clone() })?;
        }
        Ok(())
    }

    fn new_key(&self, c: &Connection, chat: &str) -> Result<()> {
        let last: i64 = c.query_row("SELECT coalesce(max(ts),0) FROM ckeys WHERE chat=?", [chat], |r| r.get(0))?;
        c.execute("INSERT INTO ckeys(chat,kid,key,ts) VALUES(?,?,?,?)", params![chat, format!("k{}", hex::encode(crypto::random::<8>())), hex::encode(crypto::random::<32>()), now().max(last + 1)])?;
        Ok(())
    }

    pub fn rotate_key(self: &Arc<Self>, c: &Connection, fx: &mut Fx, chat: &str) -> Result<()> {
        let me = self.my_user();
        let (kind, peer) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
        let members: Vec<String> = match kind.as_str() {
            "self" => vec![me],
            "dm" => vec![me, peer.unwrap_or_default()],
            "group" | "channel" => {
                let st = chat_state(c, chat)?;
                if !st.ever_admin.contains(&me) || !st.members.contains_key(&me) {
                    return Ok(());
                }
                st.members.into_keys().collect()
            }
            _ => return Ok(()),
        };
        self.new_key(c, chat)?;
        self.invite(c, fx, chat, &members)
    }

    pub fn open_dm(self: &Arc<Self>, user: &str) -> Result<String> {
        let me = self.my_user();
        if user == me {
            return Ok(self_id(&me));
        }
        let chat = dm_id(&me, user);
        self.write(|c, fx| {
            if chat_kind(c, &chat)?.is_none() {
                if current_user(c, user)?.is_none() {
                    bail!("unknown person");
                }
                c.execute("INSERT INTO chats(chat,kind,peer,joined) VALUES(?,'dm',?,?)", params![chat, user, now()])?;
                self.new_key(c, &chat)?;
                self.invite(c, fx, &chat, &[me.clone(), user.into()])?;
                self.append(c, fx, &chat, &Ev::Create { kind: "dm".into(), nonce: String::new(), name: String::new(), about: String::new(), avatar: String::new(), members: vec![me.clone(), user.into()] })?;
                fx.new_chats.insert(chat.clone());
            }
            Ok(())
        })?;
        Ok(chat)
    }

    pub fn create_group(self: &Arc<Self>, kind: &str, name: &str, about: &str, avatar: &str, members: Vec<String>) -> Result<String> {
        if !matches!(kind, "group" | "channel" | "public") {
            bail!("unknown chat kind");
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            bail!("bad_name");
        }
        if avatar.len() > 90_000 {
            bail!("avatar too large");
        }
        let me = self.my_user();
        let nonce = hex::encode(crypto::random::<16>());
        let chat = group_id(&me, &nonce);
        self.write(|c, fx| {
            let mut members: Vec<String> = members.into_iter().filter(|m| m != &me).collect();
            members.sort();
            members.dedup();
            c.execute("INSERT INTO chats(chat,kind,joined) VALUES(?,?,?)", params![chat, kind, now()])?;
            self.new_key(c, &chat)?;
            let mut all = members.clone();
            all.push(me.clone());
            self.invite(c, fx, &chat, &all)?;
            self.append(c, fx, &chat, &Ev::Create { kind: kind.into(), nonce, name: name.into(), about: about.into(), avatar: avatar.into(), members })?;
            fx.new_chats.insert(chat.clone());
            if kind == "public" {
                self.advertise(c, fx, &chat, false)?;
            }
            Ok(())
        })?;
        Ok(chat)
    }

    /// Tells the whole network about a public room, so anyone can join it.
    pub fn advertise(&self, c: &Connection, fx: &mut Fx, chat: &str, closed: bool) -> Result<()> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let st = chat_state(c, chat)?;
        let (kid, k) = current_key(c, chat)?;
        let last: i64 = c.query_row("SELECT coalesce(max(ts),0) FROM rooms WHERE chat=?", [chat], |r| r.get(0))?;
        let ad = RoomAd { chat: chat.into(), user: me.user.clone(), dev: me.dev.clone(), ts: now().max(last + 1), name: st.name, about: st.about, avatar: st.avatar, kid, key: hex::encode(k), closed };
        let s = Signed::new(&me.seed(), "room", &ad);
        self.apply_room(c, fx, &s)?;
        self.net.broadcast(&Frame::Rooms(vec![s]), None);
        Ok(())
    }

    pub fn apply_room(&self, c: &Connection, fx: &mut Fx, s: &Signed) -> Result<bool> {
        let ad: RoomAd = from_cbor(&s.body)?;
        crypto::verify(&ad.dev, "room", &s.body, &s.sig)?;
        if db::device_user(c, &ad.dev)?.map_or(true, |(u, r)| u != ad.user || r.is_some()) {
            bail!("room from an unknown device");
        }
        if ad.avatar.len() > 90_000 || ad.name.len() > 400 || ad.about.len() > 4000 {
            bail!("room too large");
        }
        let cur: Option<(i64, String)> = c.query_row("SELECT ts,json FROM rooms WHERE chat=?", [&ad.chat], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((ts, js)) = &cur {
            let owner: Value = serde_json::from_str(js)?;
            let st = chat_state(c, &ad.chat)?;
            if ad.ts <= *ts || owner["user"] != json!(ad.user) && !st.ever_admin.contains(&ad.user) {
                return Ok(false);
            }
        }
        let js = json!({"chat":ad.chat,"user":ad.user,"name":ad.name,"about":ad.about,"avatar":ad.avatar,"kid":ad.kid,"key":ad.key});
        c.execute("INSERT OR REPLACE INTO rooms(chat,ts,rec,json,closed) VALUES(?,?,?,?,?)", params![ad.chat, ad.ts, to_cbor(s), js.to_string(), ad.closed])?;
        fx.ui.push(json!({"ev":"rooms"}));
        Ok(true)
    }

    pub fn join_room(self: &Arc<Self>, chat: &str) -> Result<()> {
        self.write(|c, fx| {
            let js: String = c.query_row("SELECT json FROM rooms WHERE chat=? AND closed=0", [chat], |r| r.get(0)).optional()?.ok_or_else(|| anyhow!("room not found"))?;
            let v: Value = serde_json::from_str(&js)?;
            let g = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            c.execute("INSERT OR IGNORE INTO chats(chat,kind,joined) VALUES(?,'public',?)", params![chat, now()])?;
            c.execute("INSERT OR IGNORE INTO ckeys(chat,kid,key,ts) VALUES(?,?,?,?)", params![chat, g("kid"), g("key"), now()])?;
            self.retry_undecrypted(c, fx, chat)?;
            self.append(c, fx, chat, &Ev::Join)?;
            let me = self.my_user();
            self.invite(c, fx, chat, &[me])?;
            fx.new_chats.insert(chat.into());
            Ok(())
        })
    }

    pub fn change_members(self: &Arc<Self>, chat: &str, add: Vec<String>, remove: Option<String>) -> Result<()> {
        let me = self.my_user();
        self.write(|c, fx| {
            let st = chat_state(c, chat)?;
            if !is_admin(st.members.get(&me)) {
                bail!("not_admin");
            }
            if !add.is_empty() {
                self.append(c, fx, chat, &Ev::Add { users: add.clone() })?;
                self.invite(c, fx, chat, &add)?;
            }
            if let Some(u) = remove {
                if st.members.get(&u).map(|s| s.as_str()) == Some("owner") {
                    bail!("cannot_remove_owner");
                }
                let mut cut = chat_vv(c, chat)?;
                cut.retain(|d, _| db::device_user(c, d).ok().flatten().map_or(false, |x| x.0 == u));
                self.append(c, fx, chat, &Ev::Remove { user: u, cut })?;
                self.rotate_key(c, fx, chat)?;
            }
            Ok(())
        })
    }

    pub fn leave(self: &Arc<Self>, chat: &str) -> Result<()> {
        self.write(|c, fx| {
            let (kind, _) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
            if !matches!(kind.as_str(), "group" | "channel" | "public") {
                bail!("cannot leave this chat");
            }
            self.append(c, fx, chat, &Ev::Leave)?;
            let ib = self_id(&self.my_user());
            self.append(c, fx, &ib, &Ev::State { key: format!("arch:{chat}"), val: false.into() })?;
            Ok(())
        })
    }

    pub fn send_msg(self: &Arc<Self>, chat: &str, m: MsgBody) -> Result<String> {
        if m.text.trim().is_empty() && m.files.is_empty() && m.poll.is_none() && m.call.is_none() {
            bail!("empty message");
        }
        if m.text.len() > 64_000 {
            bail!("too_long");
        }
        let me = self.my_user();
        self.write(|c, fx| {
            let (kind, _) = chat_kind(c, chat)?.ok_or_else(|| anyhow!("unknown chat"))?;
            let st = chat_state(c, chat)?;
            if !matches!(kind.as_str(), "dm" | "self") {
                let role = st.members.get(&me);
                if role.is_none() {
                    bail!("not_member");
                }
                if kind == "channel" && !is_admin(role) {
                    bail!("not_admin");
                }
            }
            let id = self.append(c, fx, chat, &Ev::Msg(m))?;
            self.mark_read(c, fx, chat, i64::MAX)?;
            Ok(id)
        })
    }

    // ---- reading ----

    pub fn my_marks(&self, c: &Connection, chat: &str) -> Result<VV> {
        let mut rv = VV::new();
        let mut q = c.prepare_cached("SELECT rv FROM marks WHERE chat=? AND user=?")?;
        let mut rows = q.query([chat, &self.my_user()])?;
        while let Some(r) = rows.next()? {
            merge_vv(&mut rv, &parse_vv(&r.get::<_, String>(0)?));
        }
        Ok(rv)
    }

    pub fn mark_read(&self, c: &Connection, fx: &mut Fx, chat: &str, upto: i64) -> Result<bool> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let mut rv = self.my_marks(c, chat)?;
        let mut seen = VV::new();
        for (dev, top) in chat_vv(c, chat)? {
            let from = rv.get(&dev).copied().unwrap_or(0);
            if top > from {
                // only what is not read yet has to be looked at
                let n: Option<i64> = if upto == i64::MAX { Some(top as i64) } else { c.prepare_cached("SELECT max(seq) FROM envs WHERE chat=? AND dev=? AND seq>? AND ts<=?")?.query_row(params![chat, dev, from as i64, upto], |r| r.get(0))? };
                if let Some(n) = n {
                    seen.insert(dev, n as u64);
                }
            }
        }
        if !db::vv_exceeds(&seen, &rv) {
            return Ok(false);
        }
        merge_vv(&mut rv, &seen);
        c.prepare_cached("INSERT INTO marks(chat,dev,user,ts,vv,rv) VALUES(?1,?2,?3,0,'{}',?4) ON CONFLICT(chat,dev) DO UPDATE SET rv=?4, rec=NULL")?.execute(params![chat, me.dev, me.user, serde_json::to_string(&rv)?])?;
        fx.chats.insert(chat.into());
        fx.announce.insert(chat.into());
        Ok(true)
    }

    /// My current signed receipt for this chat.
    pub fn own_mark(&self, c: &Connection, chat: &str) -> Result<Signed> {
        let me = self.me.read().clone().ok_or_else(|| anyhow!("no identity"))?;
        let vv = chat_vv(c, chat)?;
        let row: Option<(String, String, Option<Vec<u8>>, i64)> = c.prepare_cached("SELECT vv,rv,rec,ts FROM marks WHERE chat=? AND dev=?")?.query_row([chat, &me.dev], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        let (rv, ts) = match &row {
            Some((v, rv, rec, ts)) => {
                if let Some(rec) = rec {
                    if parse_vv(v) == vv {
                        return from_cbor(rec);
                    }
                }
                (parse_vv(rv), *ts)
            }
            None => (VV::new(), 0),
        };
        let m = Mark { chat: chat.into(), user: me.user.clone(), dev: me.dev.clone(), ts: now().max(ts + 1), vv, rv };
        let s = Signed::new(&me.seed(), "mark", &m);
        c.prepare_cached("INSERT OR REPLACE INTO marks(chat,dev,user,ts,vv,rv,rec) VALUES(?,?,?,?,?,?,?)")?.execute(params![chat, m.dev, m.user, m.ts, serde_json::to_string(&m.vv)?, serde_json::to_string(&m.rv)?, to_cbor(&s)])?;
        Ok(s)
    }

    pub fn apply_mark(&self, c: &Connection, fx: &mut Fx, s: &Signed) -> Result<()> {
        let m: Mark = from_cbor(&s.body)?;
        if m.dev == self.my_dev() {
            return Ok(());
        }
        let ts: Option<i64> = c.prepare_cached("SELECT ts FROM marks WHERE chat=? AND dev=?")?.query_row([&m.chat, &m.dev], |r| r.get(0)).optional()?;
        if ts.map_or(false, |t| t >= m.ts) {
            return Ok(());
        }
        crypto::verify(&m.dev, "mark", &s.body, &s.sig)?;
        if db::device_user(c, &m.dev)?.map(|x| x.0) != Some(m.user.clone()) || chat_kind(c, &m.chat)?.is_none() {
            bail!("receipt from an unknown device");
        }
        c.prepare_cached("INSERT OR REPLACE INTO marks(chat,dev,user,ts,vv,rv,rec) VALUES(?,?,?,?,?,?,?)")?.execute(params![m.chat, m.dev, m.user, m.ts, serde_json::to_string(&m.vv)?, serde_json::to_string(&m.rv)?, to_cbor(s)])?;
        if m.user == self.my_user() {
            fx.chats.insert(m.chat);
        } else {
            fx.ui.push(json!({"ev":"marks","chat":m.chat}));
        }
        Ok(())
    }

    pub fn marks_digest(&self, c: &Connection, chat: &str) -> Result<String> {
        self.own_mark(c, chat)?;
        let mut h = blake3::Hasher::new();
        let mut q = c.prepare_cached("SELECT dev,ts FROM marks WHERE chat=? AND rec IS NOT NULL ORDER BY dev")?;
        let mut rows = q.query([chat])?;
        while let Some(r) = rows.next()? {
            h.update(r.get::<_, String>(0)?.as_bytes());
            h.update(&r.get::<_, i64>(1)?.to_le_bytes());
        }
        Ok(h.finalize().to_hex()[..16].to_string())
    }

    /// Per device of other members: (user, received, read). Drives the ticks.
    fn receipts(&self, c: &Connection, chat: &str) -> Result<HashMap<String, (VV, VV)>> {
        let mut out: HashMap<String, (VV, VV)> = HashMap::new();
        let mut q = c.prepare_cached("SELECT user,vv,rv FROM marks WHERE chat=? AND user<>?")?;
        let mut rows = q.query([chat, &self.my_user()])?;
        while let Some(r) = rows.next()? {
            let e = out.entry(r.get(0)?).or_default();
            merge_vv(&mut e.0, &parse_vv(&r.get::<_, String>(1)?));
            merge_vv(&mut e.1, &parse_vv(&r.get::<_, String>(2)?));
        }
        Ok(out)
    }

    pub fn messages(&self, c: &Connection, chat: &str, sql_tail: &str, p: &[&dyn rusqlite::ToSql]) -> Result<Vec<Value>> {
        let me = self.my_user();
        let rec = self.receipts(c, chat)?;
        let others: Vec<String> = match chat_kind(c, chat)? {
            Some((k, p)) if k == "dm" => p.into_iter().collect(),
            _ => chat_state(c, chat)?.members.into_keys().filter(|u| u != &me).collect(),
        };
        let carried: VV = {
            let mut q = c.prepare_cached("SELECT dev,seq FROM carried WHERE chat=?")?;
            let v = q.query_map([chat], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        let mut q = c.prepare_cached(&format!("SELECT id,ts,user,dev,seq,kind,view,pinned,exp,deleted FROM msgs WHERE chat=? AND hidden=0 {sql_tail}"))?;
        let mut all: Vec<&dyn rusqlite::ToSql> = vec![&chat];
        all.extend_from_slice(p);
        let mut rows = q.query(all.as_slice())?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let mut v: Value = serde_json::from_str(&r.get::<_, String>(6)?)?;
            let (user, dev, seq): (String, String, u64) = (r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? as u64);
            let o = v.as_object_mut().ok_or_else(|| anyhow!("bad view"))?;
            if user == me && r.get::<_, String>(5)? == "msg" {
                let n = |f: fn(&(VV, VV)) -> &VV| others.iter().filter(|u| rec.get(*u).map_or(false, |x| f(x).get(&dev).copied().unwrap_or(0) >= seq)).count();
                o.insert("rcpt".into(), json!({"d":n(|x| &x.0),"r":n(|x| &x.1),"of":others.len(),"c":carried.get(&dev).copied().unwrap_or(0)>=seq}));
            }
            o.insert("id".into(), json!(r.get::<_, String>(0)?));
            o.insert("chat".into(), json!(chat));
            o.insert("ts".into(), json!(r.get::<_, i64>(1)?));
            o.insert("user".into(), json!(user));
            o.insert("kind".into(), json!(r.get::<_, String>(5)?));
            if r.get::<_, bool>(7)? {
                o.insert("pinned".into(), true.into());
            }
            if let Some(e) = r.get::<_, Option<i64>>(8)? {
                o.insert("exp".into(), e.into());
            }
            if let Some(rid) = o.get("reply").and_then(|r| r.as_str()).map(String::from) {
                let q: Option<(String, String)> = c.prepare_cached("SELECT user,view FROM msgs WHERE id=? AND chat=? AND hidden=0")?.query_row([&rid, chat], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                if let Some((u, vw)) = q {
                    let x: Value = serde_json::from_str(&vw)?;
                    let text: String = x["text"].as_str().unwrap_or("").chars().take(200).collect();
                    o.insert("quoted".into(), json!({"user":u,"text":text,"file":x["files"][0]["name"],"mime":x["files"][0]["mime"],"thumb":x["files"][0]["thumb"],"voice":x["files"][0]["voice"],"poll":x["poll"]["q"],"deleted":x["deleted"]}));
                }
            }
            if let Some(fs) = o.get_mut("files").and_then(|f| f.as_array_mut()) {
                for f in fs {
                    if let Some(root) = f["root"].as_str() {
                        f["st"] = self.file_status(c, root)?;
                    }
                }
            }
            out.push(v);
        }
        Ok(out)
    }

    pub fn message_info(&self, chat: &str, id: &str) -> Result<Value> {
        let c = self.db.lock();
        let (dev, seq): (String, i64) = c.query_row("SELECT dev,seq FROM msgs WHERE id=? AND chat=?", [id, chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut out = vec![];
        for (u, (vv, rv)) in self.receipts(&c, chat)? {
            out.push(json!({"user":u,"got":vv.get(&dev).copied().unwrap_or(0) as i64>=seq,"read":rv.get(&dev).copied().unwrap_or(0) as i64>=seq}));
        }
        Ok(out.into())
    }

    pub fn chat_json(&self, chat: &str) -> Result<Option<Value>> {
        let c = self.db.lock();
        self.chat_json_with(&c, chat)
    }

    pub fn chat_json_with(&self, c: &Connection, chat: &str) -> Result<Option<Value>> {
        let me = self.my_user();
        let row: Option<(String, Option<String>, i64, i64)> = c.prepare_cached("SELECT kind,peer,joined,last_ts FROM chats WHERE chat=?")?.query_row([chat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        let Some((kind, peer, joined, last_ts)) = row else { return Ok(None) };
        if kind == "inbox" {
            return Ok(None);
        }
        let st = chat_state(c, chat)?;
        if !st.created && !matches!(kind.as_str(), "self" | "dm") {
            return Ok(None);
        }
        let last = self.messages(c, chat, "ORDER BY ts DESC,id DESC LIMIT 1", &[])?.pop();
        let rv = self.my_marks(c, chat)?;
        let (mut unread, mut mention) = (0, 0);
        for (dev, top) in chat_vv(c, chat)? {
            let from = rv.get(&dev).copied().unwrap_or(0);
            if from < top && db::device_user(c, &dev)?.map(|x| x.0).as_deref() != Some(&me) {
                let (a, b): (i64, i64) = c.prepare_cached("SELECT count(*),coalesce(sum(mention),0) FROM (SELECT mention FROM msgs WHERE chat=? AND dev=? AND seq>? AND user<>? AND kind='msg' AND hidden=0 AND deleted=0 AND ts>? LIMIT 1000)")?.query_row(params![chat, dev, from as i64, me, joined - 86_400_000], |r| Ok((r.get(0)?, r.get(1)?)))?;
                unread += a;
                mention += b;
            }
        }
        let g = |k: &str| db::state_get(c, &format!("{k}:{chat}"));
        let pins: i64 = db::count(c, "SELECT count(*) FROM msgs WHERE chat=? AND pinned=1 AND hidden=0", &[&chat])?;
        Ok(Some(json!({
            "id":chat,"kind":kind,"peer":peer,"name":st.name,"about":st.about,"avatar":st.avatar,"ttl":st.ttl,
            "members":st.members,"role":st.members.get(&me),"left":!matches!(kind.as_str(),"self"|"dm") && !st.members.contains_key(&me),
            "last":last,"ts":last_ts.max(if kind=="dm" {joined} else {0}),"unread":unread,"mentions":mention,"pins":pins,"empty":last.is_none(),
            "pin":g("pin")?,"mute":g("mute")?,"arch":g("arch")?,"gone":g("gone")?,"draft":db::kv_get(c,&format!("draft:{chat}"))?
        })))
    }

    pub fn chats_json(&self) -> Result<Value> {
        let c = self.db.lock();
        let ids: Vec<String> = {
            let mut q = c.prepare_cached("SELECT chat FROM chats WHERE kind<>'inbox' ORDER BY last_ts DESC")?;
            let v = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        let mut out = vec![];
        for i in ids {
            if let Some(v) = self.chat_json_with(&c, &i)? {
                out.push(v);
            }
        }
        Ok(out.into())
    }

    pub(crate) fn notify_message(&self, chat: &str, id: &str) {
        let s = self.settings();
        let r = (|| -> Result<Option<(String, String, bool)>> {
            let c = self.db.lock();
            let muted = db::state_get(&c, &format!("mute:{chat}"))?.map_or(false, |v| v.as_bool() == Some(true) || v.as_i64().map_or(false, |t| t > now()));
            let row: Option<(String, String, bool, i64, String, i64, i64)> = c.query_row("SELECT user,view,mention,hidden,dev,seq,ts FROM msgs WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))).optional()?;
            let Some((user, view, mention, hidden, dev, seq, ts)) = row else { return Ok(None) };
            let joined: i64 = c.query_row("SELECT joined FROM chats WHERE chat=?", [chat], |r| r.get(0))?;
            let read = self.my_marks(&c, chat)?.get(&dev).copied().unwrap_or(0) as i64 >= seq;
            let blocked = db::state_get(&c, &format!("block:{user}"))?.map_or(false, |v| v == true);
            if hidden > 0 || read || blocked || (muted && !mention) || ts < joined - 86_400_000 {
                return Ok(None);
            }
            let name: String = c.query_row("SELECT name FROM profiles WHERE user=?", [&user], |r| r.get(0)).optional()?.unwrap_or_default();
            let v: Value = serde_json::from_str(&view)?;
            let st = chat_state(&c, chat)?;
            let mut text = v["text"].as_str().unwrap_or("").chars().take(180).collect::<String>();
            if text.is_empty() {
                text = if v["files"][0]["voice"] == true { "🎤".into() } else if let Some(f) = v["files"][0]["name"].as_str() { format!("📎 {f}") } else if let Some(q) = v["poll"]["q"].as_str() { format!("📊 {q}") } else { "☎".into() };
            }
            Ok(Some(if st.name.is_empty() { (name, text, mention) } else { (st.name, format!("{name}: {text}"), mention) }))
        })();
        if let Ok(Some((title, body, mention))) = r {
            let looking = self.focused.lock().values().any(|f| f.as_deref() == Some(chat));
            if looking || s["notify"] == false {
                return;
            }
            let body = if s["preview"] == false { String::new() } else { body };
            let native = self.shell.read().clone().notify(&title, &body, chat);
            self.emit(json!({"ev":"notify","chat":chat,"title":title,"body":body,"mention":mention,"native":native}));
        }
    }

    /// Removes expired messages, courier items past their time, and sends what was scheduled.
    pub fn sweep(self: &Arc<Self>) -> Result<()> {
        let t = now();
        let due: Vec<(String, String, String)> = {
            let c = self.db.lock();
            let mut q = c.prepare_cached("SELECT id,chat,json FROM sched WHERE at<=?")?;
            let v = q.query_map([t], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for (id, chat, js) in due {
            self.db.lock().execute("DELETE FROM sched WHERE id=?", [&id])?;
            if let Err(e) = self.send_msg(&chat, serde_json::from_str(&js)?) {
                tracing::warn!("scheduled message was not sent: {e}");
            }
            self.emit(json!({"ev":"sched","chat":chat}));
        }
        let expired = db::count(&self.db.lock(), "SELECT (SELECT count(*) FROM msgs WHERE exp<=?1)+(SELECT count(*) FROM envs WHERE exp IS NOT NULL AND ct IS NOT NULL AND exp<=?1)", &[&t])?;
        if expired > 0 {
            self.write(|c, fx| {
                let v: Vec<(i64, String, String)> = {
                    let mut q = c.prepare_cached("SELECT rid,id,chat FROM msgs WHERE exp<=?")?;
                    let v = q.query_map([t], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
                    v
                };
                for (rid, id, chat) in v {
                    db::fts_put(c, rid, "")?;
                    self.drop_refs(c, &id)?;
                    c.execute("DELETE FROM msgs WHERE rid=?", [rid])?;
                    c.execute("DELETE FROM ops WHERE target=?", [&id])?;
                    fx.ui.push(json!({"ev":"gone","chat":chat,"id":id}));
                    fx.chats.insert(chat);
                }
                c.execute("UPDATE envs SET ct=NULL WHERE exp IS NOT NULL AND ct IS NOT NULL AND exp<=?", [t])?;
                Ok(())
            })?;
            self.collect_files()?;
        }
        Ok(())
    }
}

fn id_of(h: &Head) -> String {
    crypto::hash_hex(&[b"env", &to_cbor(h)])
}
pub fn group_id(user: &str, nonce: &str) -> String {
    crypto::hash_hex(&[b"group", user.as_bytes(), nonce.as_bytes()])
}
