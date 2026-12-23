//! The interface talks to the engine over loopback only, with a secret that changes on every start.
use crate::{files::Manifest, rpc, Core};
use anyhow::Result;
use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, Path, Query, Request, State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::SeekFrom,
    sync::{atomic::{AtomicU64, Ordering}, Arc},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

#[derive(rust_embed::RustEmbed)]
#[folder = "../../ui/dist"]
#[allow_missing = true]
struct Assets;

static CLIENTS: AtomicU64 = AtomicU64::new(1);

pub async fn spawn(core: Arc<Core>) -> Result<()> {
    let l = match tokio::net::TcpListener::bind(("127.0.0.1", core.cfg.http_port)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    core.http_port.store(l.local_addr()?.port(), Ordering::Relaxed);
    let app = Router::new()
        .route("/ws", get(ws))
        .route("/file/{root}", get(file))
        .route("/upload", post(upload).layer(DefaultBodyLimit::disable()))
        .fallback(asset)
        .layer(middleware::from_fn_with_state(core.clone(), guard))
        .with_state(core.clone());
    let t = tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    core.tasks.lock().push(t);
    Ok(())
}

fn same(a: &str, b: &str) -> bool {
    blake3::hash(a.as_bytes()) == blake3::hash(b.as_bytes())
}

/// Other programs and web pages can reach a loopback port, so every request must carry the secret.
async fn guard(State(core): State<Arc<Core>>, req: Request, next: Next) -> Response {
    let port = core.http_port.load(Ordering::Relaxed);
    let h = req.headers();
    let get = |k: header::HeaderName| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let host = get(header::HOST);
    let ok_host = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
    let origin = get(header::ORIGIN);
    let ok_origin = origin.is_empty() || origin == format!("http://{host}");
    let name = format!("hamsaye_{port}=");
    let cookie = get(header::COOKIE).split(';').filter_map(|c| c.trim().strip_prefix(&name).map(String::from)).any(|v| same(&v, &core.token));
    let query = req.uri().query().unwrap_or("").split('&').filter_map(|p| p.strip_prefix("t=")).any(|v| same(v, &core.token));
    if !ok_host || !ok_origin || !(cookie || query) {
        return (StatusCode::FORBIDDEN, "Open Hamsaye from its own window.").into_response();
    }
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    if query && !cookie {
        if let Ok(v) = HeaderValue::from_str(&format!("{name}{}; Path=/; HttpOnly; SameSite=Strict", core.token)) {
            h.insert(header::SET_COOKIE, v);
        }
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob: mediastream:; style-src 'self' 'unsafe-inline'; connect-src 'self' ws:; script-src 'self'; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
    ));
    r
}

async fn asset(req: Request) -> Response {
    let p = req.uri().path().trim_start_matches('/');
    let p = if p.is_empty() { "index.html" } else { p };
    match Assets::get(p) {
        Some(f) => {
            let mime = match p.rsplit('.').next().unwrap_or("") {
                "html" => "text/html; charset=utf-8",
                "js" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "svg" => "image/svg+xml",
                "woff2" => "font/woff2",
                "png" => "image/png",
                "json" | "webmanifest" => "application/json",
                _ => "application/octet-stream",
            };
            let cache = if p.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
            ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)], f.data.into_owned()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn ws(State(core): State<Arc<Core>>, up: WebSocketUpgrade) -> Response {
    up.max_message_size(4 << 20).on_upgrade(move |s| client(core, s))
}

async fn client(core: Arc<Core>, s: WebSocket) {
    let id = CLIENTS.fetch_add(1, Ordering::Relaxed);
    let (mut tx, mut rx) = s.split();
    let (out, mut inbox) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut ev = core.ui.subscribe();
    let pump = tokio::spawn(async move {
        loop {
            let m = tokio::select! {
                r = ev.recv() => match r {
                    Ok(m) => m.to_string(),
                    // too slow to keep up: tell the page to load everything again
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => json!({"ev":"resync"}).to_string(),
                    Err(_) => break,
                },
                m = inbox.recv() => match m { Some(m) => m, None => break },
            };
            if tx.send(Message::Text(m.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(m)) = rx.next().await {
        let Message::Text(t) = m else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
        let (core, out) = (core.clone(), out.clone());
        let n = v["id"].clone();
        let method = v["m"].as_str().unwrap_or("").to_string();
        let p = v["p"].clone();
        // short calls stay in order; long ones must not hold the others up
        let work = async move {
            let r = rpc::call(&core, id, &method, p).await;
            let _ = out.send(match r {
                Ok(v) => json!({"id":n,"ok":v}).to_string(),
                Err(e) => {
                    tracing::debug!("{method}: {e:#}");
                    json!({"id":n,"err":e.to_string()}).to_string()
                }
            });
        };
        if rpc::is_slow(v["m"].as_str().unwrap_or("")) {
            tokio::spawn(work);
        } else {
            work.await;
        }
    }
    core.focused.lock().remove(&id);
    pump.abort();
}

async fn upload(State(core): State<Arc<Core>>, Query(q): Query<HashMap<String, String>>, body: Body) -> Response {
    let tmp = core.cache_dir().join(format!("tmp-{}", hex::encode(crate::crypto::random::<8>())));
    let r: Result<Value> = async {
        let mut f = tokio::fs::File::create(&tmp).await?;
        let mut m = Manifest::default();
        let mut s = body.into_data_stream();
        while let Some(b) = s.next().await {
            let b = b?;
            m.update(&b);
            f.write_all(&b).await?;
        }
        f.flush().await?;
        drop(f);
        let name = crate::files::safe_name(q.get("name").map_or("file", |s| s));
        let ext = std::path::Path::new(&name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let dst = core.cache_dir().join(format!("up-{}{ext}", hex::encode(crate::crypto::random::<12>())));
        tokio::fs::rename(&tmp, &dst).await?;
        let r = core.register(&dst, &name, q.get("mime").map(|s| s.as_str()), m)?;
        Ok(serde_json::to_value(r)?)
    }
    .await;
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        }
    }
}

async fn file(State(core): State<Arc<Core>>, Path(root): Path<String>, Query(q): Query<HashMap<String, String>>, h: HeaderMap) -> Response {
    let found = core.file_path(&core.db.lock(), &root);
    let Ok(Some((path, r))) = found else { return StatusCode::NOT_FOUND.into_response() };
    let Ok(mut f) = tokio::fs::File::open(&path).await else { return StatusCode::NOT_FOUND.into_response() };
    let (mut from, mut to, mut code) = (0u64, r.size.saturating_sub(1), StatusCode::OK);
    if let Some(range) = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|s| s.strip_prefix("bytes=")) {
        let (a, b) = range.split_once('-').unwrap_or((range, ""));
        match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(a), b) => {
                from = a;
                to = b.unwrap_or(to).min(to);
            }
            (Err(_), Ok(n)) => from = r.size.saturating_sub(n),
            _ => {}
        }
        code = StatusCode::PARTIAL_CONTENT;
        if from > to || from >= r.size {
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{}", r.size))]).into_response();
        }
    }
    if f.seek(SeekFrom::Start(from)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let len = if r.size == 0 { 0 } else { to - from + 1 };
    // only passive media may be shown in place; anything else could carry script, so it is a download
    let shown = (r.mime.starts_with("image/") && r.mime != "image/svg+xml") || r.mime.starts_with("video/") || r.mime.starts_with("audio/");
    let disp = if shown && !q.contains_key("dl") { "inline".into() } else { format!("attachment; filename*=UTF-8''{}", percent(&r.name)) };
    let mut b = Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, if shown { r.mime.as_str() } else { "application/octet-stream" })
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox")
        .header(header::CONTENT_DISPOSITION, disp);
    if code == StatusCode::PARTIAL_CONTENT {
        b = b.header(header::CONTENT_RANGE, format!("bytes {from}-{to}/{}", r.size));
    }
    b.body(Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f.take(len), 1 << 16))).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
