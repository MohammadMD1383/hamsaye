//! Several real engines on one machine, talking over real sockets.
use hamsaye_core::{chat::MsgBody, db, rpc, Config, Core};
use rand::{seq::SliceRandom, Rng, SeedableRng};
use serde_json::{json, Value};
use std::{path::Path, sync::{atomic::Ordering, Arc}, time::Duration};
use tempfile::TempDir;

async fn node(dir: &Path, name: &str) -> Arc<Core> {
    Core::start(Config { data: dir.into(), downloads: dir.join("dl"), port: 0, http_port: 0, discovery: false, device_name: format!("{name}-dev"), platform: "test".into(), locale: "en".into() }).await.unwrap()
}
async fn person(name: &str) -> (Arc<Core>, TempDir) {
    let d = TempDir::new().unwrap();
    let c = node(d.path(), name).await;
    c.setup_new(name, "", None).unwrap();
    (c, d)
}
fn addr(c: &Core) -> String {
    format!("127.0.0.1:{}", c.p2p_port.load(Ordering::Relaxed))
}
fn meet(a: &Core, b: &Core) {
    a.add_peer(&addr(b)).unwrap();
}
async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    for _ in 0..secs * 20 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never happened: {what}");
}
async fn online(a: &Core, b: &Core) {
    until("connected", 15, || a.net.get(&b.my_dev()).is_some() && b.net.get(&a.my_dev()).is_some()).await;
}
async fn call(c: &Arc<Core>, m: &str, p: Value) -> Value {
    rpc::call(c, 1, m, p).await.unwrap_or_else(|e| panic!("{m}: {e:#}"))
}
fn say(c: &Arc<Core>, chat: &str, t: &str) -> String {
    c.send_msg(chat, MsgBody { text: t.into(), ..Default::default() }).unwrap()
}
fn texts(c: &Core, chat: &str) -> Vec<String> {
    let g = c.db.lock();
    c.messages(&g, chat, "AND kind='msg' AND deleted=0 ORDER BY ts,id", &[]).unwrap().iter().map(|m| m["text"].as_str().unwrap_or("").into()).collect()
}
fn has(c: &Core, chat: &str, t: &str) -> bool {
    texts(c, chat).iter().any(|x| x == t)
}
fn one(c: &Core, chat: &str, id: &str) -> Option<Value> {
    let g = c.db.lock();
    c.messages(&g, chat, "AND deleted=0 AND id=?", &[&id]).unwrap().pop()
}
fn count(c: &Core, sql: &str) -> i64 {
    db::count(&c.db.lock(), sql, &[]).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_chat_with_receipts() {
    let ((a, _x), (b, _y)) = (person("Ali").await, person("Sara").await);
    meet(&a, &b);
    online(&a, &b).await;
    let chat = a.open_dm(&b.my_user()).unwrap();
    let id = say(&a, &chat, "سلام");
    until("delivered", 5, || has(&b, &chat, "سلام")).await;
    until("delivery tick", 5, || one(&a, &chat, &id).unwrap()["rcpt"]["d"] == 1).await;
    assert_eq!(one(&a, &chat, &id).unwrap()["rcpt"]["r"], 0);
    assert_eq!(b.chat_json(&chat).unwrap().unwrap()["unread"], 1);
    call(&b, "read", json!({"chat":chat})).await;
    assert_eq!(b.chat_json(&chat).unwrap().unwrap()["unread"], 0);
    until("read tick", 5, || one(&a, &chat, &id).unwrap()["rcpt"]["r"] == 1).await;
    say(&b, &chat, "خوبی؟");
    until("reply", 5, || has(&a, &chat, "خوبی؟")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_open_the_chat_at_once() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    a.net.close_all();
    let chat = a.open_dm(&b.my_user()).unwrap();
    assert_eq!(chat, b.open_dm(&a.my_user()).unwrap());
    say(&a, &chat, "from a");
    say(&b, &chat, "from b");
    until("both see both", 15, || texts(&a, &chat).len() == 2 && texts(&a, &chat) == texts(&b, &chat)).await;
}

/// The example from the spec: a member is offline, the sender leaves, the member returns the next day.
#[tokio::test(flavor = "multi_thread")]
async fn absent_member_catches_up_from_someone_else() {
    let ((a, _x), (b, _y), (c, z)) = (person("A").await, person("B").await, person("C").await);
    meet(&a, &b);
    meet(&a, &c);
    online(&a, &b).await;
    online(&a, &c).await;
    let g = a.create_group("group", "Team", "", "", vec![b.my_user(), c.my_user()]).unwrap();
    say(&a, &g, "first");
    until("c in group", 5, || has(&c, &g, "first")).await;
    c.stop();
    drop(c);
    for i in 0..30 {
        say(&a, &g, &format!("while away {i}"));
    }
    until("b has all", 5, || texts(&b, &g).len() == 31).await;
    a.stop();
    let c = node(z.path(), "C").await;
    meet(&b, &c);
    until("c caught up without a", 15, || texts(&c, &g).len() == 31).await;
    assert_eq!(texts(&c, &g), texts(&b, &g));
}

/// Two people who are never online together, and a colleague who must not be able to read anything.
#[tokio::test(flavor = "multi_thread")]
async fn courier_delivers_a_first_message() {
    let ((a, _x), (b, y), (k, _z)) = (person("A").await, person("B").await, person("Kourier").await);
    meet(&k, &a);
    meet(&k, &b);
    online(&k, &a).await;
    online(&k, &b).await;
    until("a knows b", 10, || a.people_json().unwrap().as_array().unwrap().len() == 3).await;
    b.stop();
    drop(b);
    until("b gone", 10, || a.net.of_user("").is_empty() && k.net.all().len() == 1 && a.net.all().len() == 1).await;
    let bu = a.people_json().unwrap().as_array().unwrap().iter().find(|p| p["name"] == "B").unwrap()["id"].as_str().unwrap().to_string();
    let chat = a.open_dm(&bu).unwrap();
    let id = say(&a, &chat, "sealed secret");
    until("handed to courier", 10, || one(&a, &chat, &id).unwrap()["rcpt"]["c"] == true).await;
    a.stop();
    assert!(count(&k, "SELECT count(*) FROM carry") > 0);
    assert_eq!(count(&k, "SELECT count(*) FROM msgs"), 0);
    let blobs: Vec<Vec<u8>> = {
        let g = k.db.lock();
        let mut q = g.prepare("SELECT env FROM carry").unwrap();
        let v = q.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        v
    };
    assert!(blobs.iter().all(|b| !String::from_utf8_lossy(b).contains("sealed secret")));
    let b = node(y.path(), "B").await;
    meet(&k, &b);
    until("delivered by courier", 15, || has(&b, &chat, "sealed secret")).await;
    until("courier forgets", 10, || count(&k, "SELECT count(*) FROM carry") == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_person_two_devices() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    let chat = a.open_dm(&b.my_user()).unwrap();
    say(&a, &chat, "before the phone");
    let pd = TempDir::new().unwrap();
    let phone = node(pd.path(), "Phone").await;
    let code = a.link_start().unwrap()["code"].as_str().unwrap().to_string();
    let wrong = if code.starts_with('A') { "BBBB-BBBB" } else { "AAAA-AAAA" };
    assert!(phone.link_join(wrong, Some(&addr(&a))).await.is_err());
    assert!(phone.me.read().is_none());
    phone.link_join(&code.to_lowercase(), Some(&addr(&a))).await.unwrap();
    assert_eq!(phone.my_user(), a.my_user());
    until("history on phone", 15, || has(&phone, &chat, "before the phone")).await;
    meet(&phone, &b);
    online(&phone, &b).await;
    say(&phone, &chat, "from the phone");
    until("b sees phone message as A", 10, || has(&b, &chat, "from the phone")).await;
    until("laptop too", 10, || has(&a, &chat, "from the phone")).await;
    assert_eq!(b.people_json().unwrap().as_array().unwrap().len(), 2, "still two people");
    say(&b, &chat, "answer");
    until("both devices", 10, || has(&a, &chat, "answer") && has(&phone, &chat, "answer")).await;
    call(&phone, "read", json!({"chat":chat})).await;
    until("read on phone counts on laptop", 10, || a.chat_json(&chat).unwrap().unwrap()["unread"] == 0).await;
    call(&a, "state.set", json!({"key":format!("pin:{chat}"),"val":true})).await;
    until("pin follows", 10, || phone.chat_json(&chat).unwrap().unwrap()["pin"] == true).await;

    // the phone is lost
    let pdev = phone.my_dev();
    a.remove_device(&pdev).unwrap();
    until("phone wiped itself", 15, || phone.me.read().is_none() && count(&phone, "SELECT count(*) FROM msgs") == 0).await;
    say(&a, &chat, "after removal");
    until("b still fine", 10, || has(&b, &chat, "after removal")).await;
    say(&b, &chat, "b with new key");
    until("a reads new key", 10, || has(&a, &chat, "b with new key")).await;
    assert!(count(&b, "SELECT count(*) FROM ckeys") >= 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn linking_code_cannot_be_guessed_repeatedly() {
    let (a, _x) = person("A").await;
    let d = TempDir::new().unwrap();
    let n = node(d.path(), "N").await;
    let code = a.link_start().unwrap()["code"].as_str().unwrap().to_string();
    for i in 0..5 {
        let _ = n.link_join(&format!("2222-222{}", i + 2), Some(&addr(&a))).await;
    }
    assert!(n.link_join(&code, Some(&addr(&a))).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn phrase_restores_identity_and_history() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    let chat = a.open_dm(&b.my_user()).unwrap();
    say(&a, &chat, "remember me");
    until("b has it", 5, || has(&b, &chat, "remember me")).await;
    let words = a.phrase().unwrap();
    assert_eq!(words.split(' ').count(), 24);
    a.stop();
    let d = TempDir::new().unwrap();
    let n = node(d.path(), "New").await;
    assert!(n.setup_new("", "", Some("wrong words")).is_err());
    n.setup_new("", "", Some(&words)).unwrap();
    assert_eq!(n.my_user(), a.my_user());
    meet(&n, &b);
    until("history back from b", 20, || has(&n, &chat, "remember me")).await;
    until("name back", 10, || n.people_json().unwrap().as_array().unwrap().iter().any(|p| p["me"] == true && p["name"] == "A")).await;
    say(&n, &chat, "I am back");
    until("b accepts new device", 10, || has(&b, &chat, "I am back")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_reactions_polls_and_deletion() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    let chat = a.open_dm(&b.my_user()).unwrap();
    let id = say(&a, &chat, "helo كتاب");
    until("got", 5, || has(&b, &chat, "helo كتاب")).await;
    call(&a, "edit", json!({"chat":chat,"id":id,"text":"hello كتاب"})).await;
    call(&b, "react", json!({"chat":chat,"id":id,"emoji":"👍"})).await;
    // someone else's message cannot be edited
    call(&b, "edit", json!({"chat":chat,"id":id,"text":"hacked"})).await;
    until("edited and reacted", 5, || one(&a, &chat, &id).map_or(false, |m| m["text"] == "hello كتاب" && m["reactions"]["👍"][0] == b.my_user()) && one(&b, &chat, &id).unwrap()["text"] == "hello كتاب").await;
    // Persian and Arabic letter forms find each other
    assert_eq!(call(&b, "search", json!({"q":"کتا"})).await.as_array().unwrap().len(), 1);
    call(&b, "react", json!({"chat":chat,"id":id,"emoji":"👍","on":false})).await;
    until("unreacted", 5, || one(&a, &chat, &id).unwrap()["reactions"].is_null()).await;
    let p = a.send_msg(&chat, serde_json::from_value(json!({"poll":{"q":"lunch?","opts":["yes","no"]}})).unwrap()).unwrap();
    until("poll", 5, || one(&b, &chat, &p).is_some()).await;
    call(&b, "vote", json!({"chat":chat,"id":p,"opts":[0,1]})).await;
    until("single choice kept", 5, || one(&a, &chat, &p).unwrap()["votes"][b.my_user()] == json!([0])).await;
    call(&a, "delete", json!({"chat":chat,"ids":[id],"all":true})).await;
    until("deleted at b", 5, || one(&b, &chat, &id).is_none()).await;
    assert_eq!(count(&b, "SELECT count(*) FROM envs WHERE ct IS NULL"), 1, "content is gone, not just hidden");
    assert!(call(&b, "search", json!({"q":"کتا"})).await.as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn removed_member_gets_nothing_new() {
    let ((a, _x), (b, _y), (c, _z)) = (person("A").await, person("B").await, person("C").await);
    meet(&a, &b);
    meet(&a, &c);
    meet(&b, &c);
    online(&a, &b).await;
    online(&a, &c).await;
    let g = a.create_group("group", "G", "", "", vec![b.my_user(), c.my_user()]).unwrap();
    say(&a, &g, "hi");
    until("all in", 5, || has(&b, &g, "hi") && has(&c, &g, "hi")).await;
    say(&c, &g, "from c");
    until("seen", 5, || has(&a, &g, "from c")).await;
    assert!(rpc::call(&b, 1, "group.remove", json!({"chat":g,"user":c.my_user()})).await.is_err(), "members cannot remove people");
    call(&a, "group.remove", json!({"chat":g,"user":c.my_user()})).await;
    until("b saw removal", 5, || b.chat_json(&g).unwrap().unwrap()["members"].as_object().unwrap().len() == 2).await;
    say(&a, &g, "without c");
    until("b gets it", 5, || has(&b, &g, "without c")).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!has(&c, &g, "without c"));
    assert!(has(&b, &g, "from c"), "history of the removed member stays");
    assert_eq!(count(&b, "SELECT count(*) FROM ckeys k JOIN chats h ON h.chat=k.chat WHERE h.kind='group'"), 2);
    assert_eq!(count(&c, "SELECT count(*) FROM ckeys k JOIN chats h ON h.chat=k.chat WHERE h.kind='group'"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn channels_and_public_rooms() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    let ch = a.create_group("channel", "News", "", "", vec![b.my_user()]).unwrap();
    say(&a, &ch, "announcement");
    until("announcement", 5, || has(&b, &ch, "announcement")).await;
    assert!(b.send_msg(&ch, MsgBody { text: "no".into(), ..Default::default() }).is_err());
    let r = a.create_group("public", "Lobby", "", "", vec![]).unwrap();
    say(&a, &r, "welcome");
    until("room visible", 5, || rooms(&b).contains(&r)).await;
    b.join_room(&r).unwrap();
    until("history", 5, || has(&b, &r, "welcome")).await;
    say(&b, &r, "thanks");
    until("a hears b", 5, || has(&a, &r, "thanks")).await;
    call(&b, "group.leave", json!({"chat":r})).await;
    until("left", 5, || a.chat_json(&r).unwrap().unwrap()["members"].as_object().unwrap().len() == 1).await;
}
fn rooms(c: &Core) -> Vec<String> {
    let g = c.db.lock();
    let mut q = g.prepare("SELECT chat FROM rooms").unwrap();
    let v = q.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn team_key_separates_networks() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    a.set_team("blue").unwrap();
    meet(&a, &b);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(a.net.all().is_empty() && b.net.all().is_empty());
    b.set_team("blue").unwrap();
    online(&a, &b).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn disappearing_messages_leave_no_content() {
    let ((a, _x), (b, _y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    let chat = a.open_dm(&b.my_user()).unwrap();
    call(&a, "group.set", json!({"chat":chat,"ttl":3})).await;
    say(&a, &chat, "poof");
    until("arrived", 3, || has(&b, &chat, "poof")).await;
    until("gone on both", 10, || !has(&a, &chat, "poof") && !has(&b, &chat, "poof")).await;
    say(&b, &chat, "still in step");
    until("chain intact", 3, || has(&a, &chat, "still in step")).await;
}

fn big_file(dir: &Path, mb: usize) -> std::path::PathBuf {
    let p = dir.join("گزارش big.bin");
    let mut v = vec![0u8; mb << 20];
    rand::rngs::StdRng::seed_from_u64(7).fill(v.as_mut_slice());
    v.extend_from_slice(b"tail");
    std::fs::write(&p, v).unwrap();
    p
}
fn state(c: &Core, root: &str) -> String {
    c.file_status(&c.db.lock(), root).unwrap()["s"].as_str().unwrap().into()
}

#[tokio::test(flavor = "multi_thread")]
async fn file_goes_to_a_group_without_flooding_the_sender() {
    let ((a, x), (b, _y), (c, _z), (d, _w)) = (person("A").await, person("B").await, person("C").await, person("Outsider").await);
    for (p, q) in [(&a, &b), (&a, &c), (&b, &c), (&a, &d)] {
        meet(p, q);
        online(p, q).await;
    }
    let p = big_file(x.path(), 60);
    let f = a.add_path(&p, None).unwrap();
    let g = a.create_group("group", "G", "", "", vec![b.my_user(), c.my_user()]).unwrap();
    a.send_msg(&g, MsgBody { files: vec![f.clone()], ..Default::default() }).unwrap();
    until("reference arrives", 5, || count(&b, "SELECT count(*) FROM files") == 1 && count(&c, "SELECT count(*) FROM files") == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(a.files.sent.load(Ordering::Relaxed), 0, "nothing moves before someone asks");
    b.download(&f.root, true).unwrap();
    until("b has it", 40, || state(&b, &f.root) == "have").await;
    let got = b.file_path(&b.db.lock(), &f.root).unwrap().unwrap().0;
    assert_eq!(std::fs::read(&got).unwrap(), std::fs::read(&p).unwrap());
    assert_eq!(got.file_name().unwrap().to_str().unwrap(), "گزارش big.bin");
    // the sender leaves; the file is still available from b
    let sent = a.files.sent.load(Ordering::Relaxed);
    assert!(sent < 70 << 20);
    a.stop();
    c.download(&f.root, true).unwrap();
    until("c gets it from b", 40, || state(&c, &f.root) == "have").await;
    // an outsider who somehow knows the reference gets nothing
    d.db.lock().execute("INSERT INTO files(root,name,size,mime,state,ts) VALUES(?,?,?,?,'remote',0)", rusqlite::params![f.root, "x", f.size as i64, ""]).unwrap();
    meet(&d, &b);
    online(&d, &b).await;
    d.download(&f.root, false).unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(state(&d, &f.root), "loading");
}

/// A download that is over before progress was ever saved must still be passed on to others.
#[tokio::test(flavor = "multi_thread")]
async fn quickly_downloaded_file_is_shared_onwards() {
    let ((a, x), (b, _y), (c, _z)) = (person("A").await, person("B").await, person("C").await);
    for (p, q) in [(&a, &b), (&a, &c), (&b, &c)] {
        meet(p, q);
        online(p, q).await;
    }
    let p = big_file(x.path(), 1);
    let f = a.add_path(&p, None).unwrap();
    let g = a.create_group("group", "G", "", "", vec![b.my_user(), c.my_user()]).unwrap();
    a.send_msg(&g, MsgBody { files: vec![f.clone()], ..Default::default() }).unwrap();
    until("reference arrives", 5, || count(&b, "SELECT count(*) FROM files") == 1 && count(&c, "SELECT count(*) FROM files") == 1).await;
    b.download(&f.root, true).unwrap();
    until("b has it", 20, || state(&b, &f.root) == "have").await;
    a.stop();
    c.download(&f.root, true).unwrap();
    until("c gets it from b", 20, || state(&c, &f.root) == "have").await;
    let got = c.file_path(&c.db.lock(), &f.root).unwrap().unwrap().0;
    assert_eq!(std::fs::read(got).unwrap(), std::fs::read(&p).unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_download_resumes_after_restart() {
    let ((a, x), (b, y)) = (person("A").await, person("B").await);
    meet(&a, &b);
    online(&a, &b).await;
    a.set_upload_limit(20 * 1024);
    let p = big_file(x.path(), 40);
    let f = a.add_path(&p, None).unwrap();
    let chat = a.open_dm(&b.my_user()).unwrap();
    a.send_msg(&chat, MsgBody { files: vec![f.clone()], ..Default::default() }).unwrap();
    until("reference", 5, || count(&b, "SELECT count(*) FROM files") == 1).await;
    b.download(&f.root, true).unwrap();
    until("part way", 20, || a.files.sent.load(Ordering::Relaxed) > 15 << 20).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    b.stop();
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(b);
    let before = a.files.sent.load(Ordering::Relaxed);
    a.set_upload_limit(0);
    let b = node(y.path(), "B").await;
    meet(&a, &b);
    until("finished by itself", 40, || state(&b, &f.root) == "have").await;
    let again = a.files.sent.load(Ordering::Relaxed) - before;
    assert!(again < 32 << 20, "resent {} MB of 40", again >> 20);
    let got = b.file_path(&b.db.lock(), &f.root).unwrap().unwrap().0;
    assert_eq!(std::fs::read(got).unwrap(), std::fs::read(&p).unwrap());
}

/// Random writes, edits and deletions while links keep dropping. In the end everyone must agree exactly.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_under_churn() {
    let mut v = vec![];
    for n in ["A", "B", "C", "D", "E"] {
        v.push(person(n).await);
    }
    let n: Vec<Arc<Core>> = v.iter().map(|x| x.0.clone()).collect();
    // a ring with one shortcut: most messages have to travel through someone else
    for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 0), (0, 2)] {
        meet(&n[i], &n[j]);
        online(&n[i], &n[j]).await;
    }
    until("everyone known", 15, || n.iter().all(|x| x.people_json().unwrap().as_array().unwrap().len() == 5)).await;
    let g = n[0].create_group("group", "G", "", "", n[1..].iter().map(|x| x.my_user()).collect()).unwrap();
    until("group known", 15, || n.iter().all(|x| x.chat_json(&g).unwrap().is_some())).await;
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);
    let mut ids: Vec<(usize, String)> = vec![];
    let (mut sent, mut deleted) = (0, std::collections::HashSet::new());
    for i in 0..300 {
        let w = rng.gen_range(0..5);
        match rng.gen_range(0..10) {
            0 => n.choose(&mut rng).unwrap().net.close_all(),
            1 if !ids.is_empty() => {
                let (o, id) = ids.choose(&mut rng).unwrap().clone();
                n[o].write(|c, fx| n[o].append(c, fx, &g, &serde_json::from_value(json!({"t":"edit","id":id,"text":format!("edited {i}")}))?)).unwrap();
            }
            2 if !ids.is_empty() => {
                let (o, id) = ids.choose(&mut rng).unwrap().clone();
                n[o].write(|c, fx| n[o].append(c, fx, &g, &serde_json::from_value(json!({"t":"del","ids":[id]}))?)).unwrap();
                deleted.insert(id);
            }
            _ => {
                ids.push((w, say(&n[w], &g, &format!("message {i}"))));
                sent += 1;
            }
        }
        tokio::time::sleep(Duration::from_millis(rng.gen_range(0..20))).await;
    }
    let want = sent - deleted.len();
    until("all agree", 60, || {
        let first = texts(&n[0], &g);
        first.len() == want && n[1..].iter().all(|x| texts(x, &g) == first)
    })
    .await;
}
