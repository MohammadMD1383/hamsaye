//! SQLite schema and the small query helpers used everywhere.
use crate::wire::VV;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS users(user TEXT PRIMARY KEY, ver INTEGER NOT NULL, rec BLOB NOT NULL, enc_pub TEXT NOT NULL, gen INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS user_old(user TEXT NOT NULL, ver INTEGER NOT NULL, rec BLOB NOT NULL, PRIMARY KEY(user,ver)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS devices(dev TEXT PRIMARY KEY, user TEXT NOT NULL, noise TEXT NOT NULL, name TEXT NOT NULL, platform TEXT NOT NULL, added INTEGER NOT NULL, revoked INTEGER, seen INTEGER NOT NULL DEFAULT 0, addrs TEXT NOT NULL DEFAULT '[]') WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS devices_user ON devices(user);
CREATE TABLE IF NOT EXISTS profiles(user TEXT PRIMARY KEY, ts INTEGER NOT NULL, rec BLOB NOT NULL, name TEXT NOT NULL, about TEXT NOT NULL, avatar TEXT NOT NULL, status TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS rooms(chat TEXT PRIMARY KEY, ts INTEGER NOT NULL, rec BLOB NOT NULL, json TEXT NOT NULL, closed INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS chats(chat TEXT PRIMARY KEY, kind TEXT NOT NULL, peer TEXT, state TEXT NOT NULL DEFAULT '{}', joined INTEGER NOT NULL DEFAULT 0, last_ts INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ckeys(chat TEXT NOT NULL, kid TEXT NOT NULL, key TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(chat,kid)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS envs(chat TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, user TEXT NOT NULL, ts INTEGER NOT NULL, id TEXT NOT NULL, prev TEXT NOT NULL, kid TEXT NOT NULL, cth TEXT NOT NULL, exp INTEGER, sig BLOB NOT NULL, ct BLOB, dec INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(chat,dev,seq));
CREATE INDEX IF NOT EXISTS envs_id ON envs(id);
CREATE INDEX IF NOT EXISTS envs_todo ON envs(chat) WHERE dec=0;
CREATE INDEX IF NOT EXISTS envs_exp ON envs(exp) WHERE exp IS NOT NULL AND ct IS NOT NULL;
CREATE TABLE IF NOT EXISTS admin(id TEXT PRIMARY KEY, chat TEXT NOT NULL, ts INTEGER NOT NULL, user TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, json TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS admin_chat ON admin(chat,ts,id);
CREATE TABLE IF NOT EXISTS marks(chat TEXT NOT NULL, dev TEXT NOT NULL, user TEXT NOT NULL, ts INTEGER NOT NULL, vv TEXT NOT NULL, rv TEXT NOT NULL, rec BLOB, PRIMARY KEY(chat,dev)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS msgs(rid INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, chat TEXT NOT NULL, ts INTEGER NOT NULL, user TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, kind TEXT NOT NULL, base TEXT NOT NULL, view TEXT NOT NULL DEFAULT '{}', hidden INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0, pinned INTEGER NOT NULL DEFAULT 0, mention INTEGER NOT NULL DEFAULT 0, media TEXT, exp INTEGER);
CREATE INDEX IF NOT EXISTS msgs_chat ON msgs(chat,ts,id);
CREATE INDEX IF NOT EXISTS msgs_seq ON msgs(chat,dev,seq);
CREATE INDEX IF NOT EXISTS msgs_media ON msgs(chat,media,ts) WHERE media IS NOT NULL;
CREATE INDEX IF NOT EXISTS msgs_exp ON msgs(exp) WHERE exp IS NOT NULL;
CREATE INDEX IF NOT EXISTS msgs_pin ON msgs(chat) WHERE pinned=1;
CREATE TABLE IF NOT EXISTS ops(id TEXT PRIMARY KEY, chat TEXT NOT NULL, target TEXT NOT NULL, ts INTEGER NOT NULL, user TEXT NOT NULL, json TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS ops_target ON ops(target,ts,id);
CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(body, tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY, val TEXT NOT NULL, ts INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS files(root TEXT PRIMARY KEY, name TEXT NOT NULL, size INTEGER NOT NULL, mime TEXT NOT NULL, path TEXT, state TEXT NOT NULL, bits BLOB, manifest BLOB, mtime INTEGER, ts INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS file_refs(root TEXT NOT NULL, chat TEXT NOT NULL, msg TEXT NOT NULL, PRIMARY KEY(root,msg)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS file_refs_msg ON file_refs(msg);
CREATE TABLE IF NOT EXISTS carry(chat TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, env BLOB NOT NULL, size INTEGER NOT NULL, added INTEGER NOT NULL, src TEXT NOT NULL, PRIMARY KEY(chat,dev,seq));
CREATE TABLE IF NOT EXISTS carry_to(user TEXT NOT NULL, chat TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(user,chat,dev,seq)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS carried(chat TEXT NOT NULL, dev TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY(chat,dev)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sched(id TEXT PRIMARY KEY, chat TEXT NOT NULL, at INTEGER NOT NULL, json TEXT NOT NULL) WITHOUT ROWID;
";

pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-4096; PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON; PRAGMA foreign_keys=OFF;",
    )?;
    c.execute_batch(SCHEMA)?;
    c.set_prepared_statement_cache_capacity(96);
    Ok(c)
}

pub fn kv_get(c: &Connection, k: &str) -> Result<Option<String>> {
    Ok(c.prepare_cached("SELECT v FROM kv WHERE k=?")?.query_row([k], |r| r.get(0)).optional()?)
}
pub fn kv_set(c: &Connection, k: &str, v: &str) -> Result<()> {
    c.prepare_cached("INSERT OR REPLACE INTO kv(k,v) VALUES(?,?)")?.execute([k, v])?;
    Ok(())
}
pub fn kv_del(c: &Connection, k: &str) -> Result<()> {
    c.execute("DELETE FROM kv WHERE k=?", [k])?;
    Ok(())
}
pub fn state_get(c: &Connection, k: &str) -> Result<Option<serde_json::Value>> {
    let s: Option<String> = c.prepare_cached("SELECT val FROM state WHERE key=?")?.query_row([k], |r| r.get(0)).optional()?;
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn chat_vv(c: &Connection, chat: &str) -> Result<VV> {
    // hops from device to device in the index instead of reading the whole history
    let mut st = c.prepare_cached(
        "WITH RECURSIVE d(dev) AS (SELECT min(dev) FROM envs WHERE chat=?1 UNION ALL SELECT (SELECT min(dev) FROM envs WHERE chat=?1 AND dev>d.dev) FROM d WHERE d.dev IS NOT NULL)
         SELECT dev,(SELECT max(seq) FROM envs WHERE chat=?1 AND dev=d.dev) FROM d WHERE dev IS NOT NULL",
    )?;
    let r = st.query_map([chat], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
    Ok(r.collect::<rusqlite::Result<_>>()?)
}

pub fn parse_vv(s: &str) -> VV {
    serde_json::from_str(s).unwrap_or_default()
}

pub fn merge_vv(a: &mut VV, b: &VV) {
    for (d, s) in b {
        let e = a.entry(d.clone()).or_insert(0);
        *e = (*e).max(*s);
    }
}

/// True when `a` holds anything `b` does not.
pub fn vv_exceeds(a: &VV, b: &VV) -> bool {
    a.iter().any(|(d, s)| b.get(d).copied().unwrap_or(0) < *s)
}

pub fn device_user(c: &Connection, dev: &str) -> Result<Option<(String, Option<i64>)>> {
    Ok(c.prepare_cached("SELECT user, revoked FROM devices WHERE dev=?")?
        .query_row([dev], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

pub fn count(c: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql]) -> Result<i64> {
    Ok(c.prepare_cached(sql)?.query_row(p, |r| r.get(0))?)
}

/// Folds Arabic/Persian letter variants and drops the half-space, so a search finds a word however it was typed.
pub fn normalize(s: &str) -> String {
    s.chars()
        .filter_map(|ch| match ch {
            'ي' | 'ى' => Some('ی'),
            'ك' => Some('ک'),
            'ة' | 'ۀ' => Some('ه'),
            'أ' | 'إ' | 'ٱ' => Some('ا'),
            '\u{200c}' | '\u{200d}' | 'ـ' => None,
            '۰'..='۹' => char::from_digit(ch as u32 - '۰' as u32, 10),
            '٠'..='٩' => char::from_digit(ch as u32 - '٠' as u32, 10),
            _ => Some(ch),
        })
        .collect()
}

pub fn fts_query(q: &str) -> String {
    normalize(q)
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "")))
        .filter(|w| w.len() > 3)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn fts_put(c: &Connection, rid: i64, body: &str) -> Result<()> {
    c.prepare_cached("DELETE FROM fts WHERE rowid=?")?.execute([rid])?;
    if !body.is_empty() {
        c.prepare_cached("INSERT INTO fts(rowid,body) VALUES(?,?)")?.execute(params![rid, normalize(body)])?;
    }
    Ok(())
}
