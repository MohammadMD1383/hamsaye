//! Every action the interface can ask for.
use crate::{
    chat::{chat_kind, chat_state, entitled, Ev, FileRef, MsgBody},
    crypto, db,
    identity::self_id,
    now,
    wire::*,
    Core,
};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, OptionalExtension};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, Arc};

pub fn is_slow(m: &str) -> bool {
    matches!(m, "setup.link" | "file.pick" | "file.addpath" | "net.scan" | "search" | "storage")
}

fn s<'a>(p: &'a Value, k: &str) -> Result<&'a str> {
    p[k].as_str().ok_or_else(|| anyhow!("missing {k}"))
}
fn de<T: DeserializeOwned>(v: &Value) -> Result<T> {
    Ok(serde_json::from_value(v.clone())?)
}
const OK: Value = Value::Bool(true);

pub async fn call(core: &Arc<Core>, client: u64, m: &str, p: Value) -> Result<Value> {
    let ready = core.me.read().is_some();
    if !ready && !matches!(m, "init" | "setup.new" | "setup.link" | "setup.restore" | "settings.set" | "focus") {
        bail!("not_set_up");
    }
    let op = |chat: &str, ev: Ev| core.write(|c, fx| core.append(c, fx, chat, &ev));
    Ok(match m {
        "init" => json!({
            "ready":ready,"me":core.my_user(),"dev":core.my_dev(),
            "main":core.me.read().as_ref().map_or(false,|m| m.root.is_some()),
            "settings":core.settings(),"device":core.cfg.device_name,"platform":core.cfg.platform,
            "canPick":core.shell.read().can_pick(),"version":env!("CARGO_PKG_VERSION"),
            "chats":if ready {core.chats_json()?} else {json!([])},"people":if ready {core.people_json()?} else {json!([])},
            "rooms":if ready {rooms(core)?} else {json!([])}
        }),
        "setup.new" => {
            if s(&p, "name")?.trim().is_empty() {
                bail!("bad_name");
            }
            core.setup_new(s(&p, "name")?, p["avatar"].as_str().unwrap_or(""), None)?;
            OK
        }
        "setup.restore" => {
            core.setup_new(p["name"].as_str().unwrap_or(""), "", Some(s(&p, "words")?))?;
            OK
        }
        "setup.link" => {
            core.link_join(s(&p, "code")?, p["addr"].as_str()).await?;
            OK
        }
        "settings.set" => {
            core.set_settings(p)?;
            OK
        }
        "focus" => {
            core.focused.lock().insert(client, p["chat"].as_str().map(String::from));
            OK
        }
        "chats" => core.chats_json()?,
        "chat" => core.chat_json(s(&p, "chat")?)?.unwrap_or(Value::Null),
        "people" => core.people_json()?,
        "rooms" => rooms(core)?,
        "messages" => {
            let chat = s(&p, "chat")?;
            let n = p["limit"].as_i64().unwrap_or(50).clamp(1, 200);
            let c = core.db.lock();
            if let Some(id) = p["around"].as_str() {
                let ts: i64 = c.query_row("SELECT ts FROM msgs WHERE id=? AND chat=?", [id, chat], |r| r.get(0)).optional()?.ok_or_else(|| anyhow!("not_found"))?;
                let mut a = core.messages(&c, chat, "AND deleted=0 AND ts<=? ORDER BY ts DESC,id DESC LIMIT ?", &[&ts, &n])?;
                a.reverse();
                a.extend(core.messages(&c, chat, "AND deleted=0 AND ts>? ORDER BY ts,id LIMIT ?", &[&ts, &n])?);
                a.into()
            } else if let Some(t) = p["after"].as_i64() {
                core.messages(&c, chat, "AND deleted=0 AND ts>? ORDER BY ts,id LIMIT ?", &[&t, &n])?.into()
            } else {
                let t = p["before"].as_i64().unwrap_or(i64::MAX);
                let mut a = core.messages(&c, chat, "AND deleted=0 AND ts<? ORDER BY ts DESC,id DESC LIMIT ?", &[&t, &n])?;
                a.reverse();
                a.into()
            }
        }
        "message" => {
            let c = core.db.lock();
            core.messages(&c, s(&p, "chat")?, "AND deleted=0 AND id=?", &[&s(&p, "id")?])?.pop().unwrap_or(Value::Null)
        }
        "message.info" => core.message_info(s(&p, "chat")?, s(&p, "id")?)?,
        "send" => {
            let chat = s(&p, "chat")?;
            let mut b: MsgBody = de(&p["msg"])?;
            b.text = b.text.trim_end().to_string();
            for f in &b.files {
                if core.file_path(&core.db.lock(), &f.root)?.is_none() && b.fwd.is_none() {
                    bail!("file_missing");
                }
            }
            if let Some(at) = p["at"].as_i64().filter(|t| *t > now() + 1000) {
                let c = core.db.lock();
                c.execute("INSERT INTO sched(id,chat,at,json) VALUES(?,?,?,?)", params![hex::encode(crypto::random::<8>()), chat, at, serde_json::to_string(&b)?])?;
                return Ok(json!({"scheduled":at}));
            }
            db::kv_del(&core.db.lock(), &format!("draft:{chat}"))?;
            core.send_msg(chat, b)?.into()
        }
        "sched" => {
            let c = core.db.lock();
            let mut q = c.prepare_cached("SELECT id,at,json FROM sched WHERE chat=? ORDER BY at")?;
            let v: Vec<(String, i64, String)> = q.query_map([s(&p, "chat")?], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            v.into_iter().map(|(i, a, j)| json!({"id":i,"at":a,"msg":serde_json::from_str::<Value>(&j).unwrap_or_default()})).collect::<Vec<_>>().into()
        }
        "sched.del" => {
            core.db.lock().execute("DELETE FROM sched WHERE id=?", [s(&p, "id")?])?;
            OK
        }
        "edit" => {
            if s(&p, "text")?.trim().is_empty() {
                bail!("empty message");
            }
            op(s(&p, "chat")?, Ev::Edit { id: s(&p, "id")?.into(), text: s(&p, "text")?.trim_end().into(), mentions: de(&p["mentions"]).unwrap_or_default() })?;
            OK
        }
        "delete" => {
            let ids: Vec<String> = de(&p["ids"])?;
            if p["all"] == true {
                op(s(&p, "chat")?, Ev::Del { ids })?;
                core.collect_files()?;
            } else {
                let me = self_id(&core.my_user());
                core.write(|c, fx| {
                    for i in ids {
                        core.append(c, fx, &me, &Ev::State { key: format!("hide:{i}"), val: true.into() })?;
                    }
                    fx.chats.insert(s(&p, "chat")?.into());
                    Ok(())
                })?;
            }
            OK
        }
        "react" => {
            op(s(&p, "chat")?, Ev::React { id: s(&p, "id")?.into(), emoji: s(&p, "emoji")?.into(), on: p["on"] != false })?;
            OK
        }
        "pin" => {
            op(s(&p, "chat")?, Ev::Pin { id: s(&p, "id")?.into(), on: p["on"] != false })?;
            OK
        }
        "vote" => {
            op(s(&p, "chat")?, Ev::Vote { id: s(&p, "id")?.into(), opts: de(&p["opts"])? })?;
            OK
        }
        "poll.close" => {
            op(s(&p, "chat")?, Ev::Close { id: s(&p, "id")?.into() })?;
            OK
        }
        "pinned" => {
            let c = core.db.lock();
            core.messages(&c, s(&p, "chat")?, "AND pinned=1 AND deleted=0 ORDER BY ts DESC LIMIT 100", &[])?.into()
        }
        "read" => core.write(|c, fx| core.mark_read(c, fx, s(&p, "chat")?, p["upto"].as_i64().unwrap_or(i64::MAX)))?.into(),
        "typing" => {
            let chat = s(&p, "chat")?;
            let c = core.db.lock();
            for x in core.net.all() {
                if entitled(&c, chat, &x.user, &core.my_user())? {
                    x.send(Frame::Typing { chat: chat.into(), on: p["on"] != false });
                }
            }
            OK
        }
        "draft" => {
            let k = format!("draft:{}", s(&p, "chat")?);
            let c = core.db.lock();
            match p["text"].as_str().filter(|t| !t.trim().is_empty()) {
                Some(t) => db::kv_set(&c, &k, t)?,
                None => db::kv_del(&c, &k)?,
            }
            OK
        }
        "dm" => core.open_dm(s(&p, "user")?)?.into(),
        "group.new" => core.create_group(s(&p, "kind")?, s(&p, "name")?, p["about"].as_str().unwrap_or(""), p["avatar"].as_str().unwrap_or(""), de(&p["members"]).unwrap_or_default())?.into(),
        "group.set" => {
            let chat = s(&p, "chat")?;
            let t = |k: &str| p[k].as_str().map(String::from);
            if t("avatar").map_or(false, |a| a.len() > 90_000) || t("name").map_or(false, |n| n.trim().is_empty() || n.chars().count() > 100) {
                bail!("bad_name");
            }
            core.write(|c, fx| {
                core.append(c, fx, chat, &Ev::Meta { name: t("name"), about: t("about"), avatar: t("avatar"), ttl: p["ttl"].as_i64() })?;
                if chat_kind(c, chat)?.map_or(false, |k| k.0 == "public") {
                    core.advertise(c, fx, chat, false)?;
                }
                Ok(())
            })?;
            OK
        }
        "group.add" => {
            core.change_members(s(&p, "chat")?, de(&p["users"])?, None)?;
            OK
        }
        "group.remove" => {
            core.change_members(s(&p, "chat")?, vec![], Some(s(&p, "user")?.into()))?;
            OK
        }
        "group.role" => {
            let chat = s(&p, "chat")?;
            if chat_state(&core.db.lock(), chat)?.members.get(&core.my_user()).map(|r| r.as_str()) != Some("owner") {
                bail!("not_admin");
            }
            op(chat, Ev::Role { user: s(&p, "user")?.into(), role: s(&p, "role")?.into() })?;
            OK
        }
        "group.leave" => {
            core.leave(s(&p, "chat")?)?;
            OK
        }
        "room.join" => {
            core.join_room(s(&p, "chat")?)?;
            OK
        }
        "media" => {
            let c = core.db.lock();
            core.messages(&c, s(&p, "chat")?, "AND deleted=0 AND media=? AND ts<? ORDER BY ts DESC LIMIT 60", &[&s(&p, "kind")?, &p["before"].as_i64().unwrap_or(i64::MAX)])?.into()
        }
        "search" => {
            let q = db::fts_query(s(&p, "q")?);
            if q.is_empty() {
                return Ok(json!([]));
            }
            let c = core.db.lock();
            let chat = p["chat"].as_str();
            let mut st = c.prepare_cached("SELECT m.chat,m.id FROM fts JOIN msgs m ON m.rid=fts.rowid WHERE fts MATCH ?1 AND (?2 IS NULL OR m.chat=?2) AND m.hidden=0 AND m.deleted=0 ORDER BY m.ts DESC LIMIT 60")?;
            let v: Vec<(String, String)> = st.query_map(params![q, chat], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            let mut out = vec![];
            for (chat, id) in v {
                out.extend(core.messages(&c, &chat, "AND id=?", &[&id])?);
            }
            out.into()
        }
        "state.set" => {
            let key = s(&p, "key")?;
            if !["pin:", "mute:", "arch:", "gone:", "verified:", "block:", "clear:"].iter().any(|k| key.starts_with(k)) {
                bail!("unknown setting");
            }
            op(&self_id(&core.my_user()), Ev::State { key: key.into(), val: p["val"].clone() })?;
            OK
        }
        "profile.set" => {
            let g = |k: &str| p[k].as_str().unwrap_or("").trim().to_string();
            if g("name").is_empty() {
                bail!("bad_name");
            }
            let mut fresh = None;
            core.write(|c, fx| {
                core.put_profile(c, fx, Profile { name: g("name"), about: g("about"), avatar: g("avatar"), status: g("status"), ..Default::default() })?;
                let b: Vec<u8> = c.query_row("SELECT rec FROM profiles WHERE user=?", [core.my_user()], |r| r.get(0))?;
                fresh = Some(from_cbor::<Signed>(&b)?);
                Ok(())
            })?;
            if let Some(r) = fresh {
                core.net.broadcast(&Frame::Profiles(vec![r]), None);
            }
            OK
        }
        "presence" => {
            let v = s(&p, "v")?;
            if !matches!(v, "on" | "away" | "dnd") {
                bail!("unknown presence");
            }
            *core.net.presence.lock() = v.into();
            core.net.broadcast(&Frame::Presence(v.into()), None);
            OK
        }
        "signal" => {
            let data = p["data"].to_string();
            {
                let mut r = core.ringing.lock();
                if r.first().map_or(false, |(_, o)| p["data"]["id"] == crate::net::call_id(o)) {
                    r.clear();
                }
            }
            let conns = match p["dev"].as_str() {
                Some(d) => core.net.get(d).into_iter().collect(),
                None => core.net.of_user(s(&p, "user")?),
            };
            for c in &conns {
                c.send(Frame::Signal { data: data.clone() });
            }
            conns.len().into()
        }
        "ringing" => core.ringing.lock().iter().filter(|(t, _)| crate::now() - t < 40_000).map(|(_, e)| e.clone()).collect::<Vec<_>>().into(),
        "link.start" => core.link_start()?,
        "link.stop" => {
            *core.link.lock() = None;
            OK
        }
        "device.remove" => {
            core.remove_device(s(&p, "dev")?)?;
            OK
        }
        "device.rename" => {
            core.rename_device(s(&p, "dev")?, s(&p, "name")?)?;
            OK
        }
        "phrase" => core.phrase()?.into(),
        "safety" => crypto::safety_number(&core.my_user(), s(&p, "user")?).into(),
        "net" => {
            let team = db::kv_get(&core.db.lock(), "team")?.unwrap_or_default();
            let c = core.db.lock();
            json!({"addrs":crate::net::own_addrs(),"port":core.p2p_port.load(Ordering::Relaxed),"team":team,
                "conns":core.net.all().iter().map(|x| json!({"dev":x.dev,"user":x.user,"addr":x.addr})).collect::<Vec<_>>(),
                "manual":serde_json::from_str::<Value>(&db::kv_get(&c,"manual")?.unwrap_or_else(||"[]".into()))?,
                "carrying":db::count(&c,"SELECT count(*) FROM carry",&[])?,"carryBytes":db::count(&c,"SELECT coalesce(sum(size),0) FROM carry",&[])?,
                "sent":core.files.sent.load(Ordering::Relaxed)})
        }
        "net.add" => {
            core.add_peer(s(&p, "addr")?)?;
            OK
        }
        "net.scan" => core.scan().await.into(),
        "net.team" => {
            core.set_team(s(&p, "key")?)?;
            OK
        }
        "file.get" => {
            core.download(s(&p, "root")?, p["keep"] == true)?;
            OK
        }
        "file.cancel" => {
            core.cancel_download(s(&p, "root")?)?;
            OK
        }
        "file.open" => {
            let path = core.file_path(&core.db.lock(), s(&p, "root")?)?.ok_or_else(|| anyhow!("file_missing"))?.0;
            let sh = core.shell.read().clone();
            sh.open_path(&path, p["reveal"] == true).into()
        }
        "file.pick" => {
            let core = core.clone();
            tokio::task::spawn_blocking(move || -> Result<Value> {
                let sh = core.shell.read().clone();
                let mut out: Vec<FileRef> = vec![];
                for f in sh.pick_files().unwrap_or_default() {
                    out.push(core.add_path(&f, None)?);
                }
                Ok(serde_json::to_value(out)?)
            })
            .await??
        }
        "storage" => {
            let dir = core.cache_dir();
            let files: u64 = std::fs::read_dir(&dir)?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
            let dbs = std::fs::metadata(core.cfg.data.join("hamsaye.db"))?.len();
            json!({"files":files,"db":dbs,"downloads":core.cfg.downloads.to_string_lossy(),"messages":db::count(&core.db.lock(),"SELECT count(*) FROM msgs WHERE kind='msg'",&[])?})
        }
        "storage.clear" => {
            // only cached copies; originals and the downloads folder stay
            let dir = core.cache_dir();
            let c = core.db.lock();
            let v: Vec<(String, String)> = {
                let mut q = c.prepare("SELECT root,path FROM files WHERE state='have' AND root NOT IN (SELECT r.root FROM file_refs r JOIN msgs m ON m.id=r.msg WHERE m.user=?)")?;
                let v = q.query_map([core.my_user()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                v
            };
            for (root, path) in v {
                if std::path::Path::new(&path).starts_with(&dir) {
                    let _ = std::fs::remove_file(&path);
                    c.execute("UPDATE files SET state='remote',path=NULL WHERE root=?", [&root])?;
                }
            }
            OK
        }
        _ => bail!("unknown method {m}"),
    })
}

fn rooms(core: &Core) -> Result<Value> {
    let c = core.db.lock();
    let mut q = c.prepare_cached("SELECT json FROM rooms WHERE closed=0")?;
    let v: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(v.iter()
        .filter_map(|j| serde_json::from_str::<Value>(j).ok())
        .map(|mut v| {
            if let Some(o) = v.as_object_mut() {
                o.remove("key");
                o.remove("kid");
            }
            v
        })
        .collect::<Vec<_>>()
        .into())
}
