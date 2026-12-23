//! The desktop shell: a window onto the engine's interface, a tray icon, and the system's own
//! file picker and notifications. Closing the window frees its memory; the engine keeps running.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hamsaye_core::{rpc, Config, Core, Shell, DEFAULT_PORT};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, Arc}};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::{DownloadEvent, NewWindowResponse},
    AppHandle, DragDropEvent, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

struct Desktop(AppHandle);

impl Shell for Desktop {
    fn can_pick(&self) -> bool {
        true
    }
    fn pick_files(&self) -> Option<Vec<PathBuf>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let app = self.0.clone();
        // macOS insists on the main thread
        self.0
            .run_on_main_thread(move || {
                let mut d = rfd::AsyncFileDialog::new();
                if let Some(w) = app.get_webview_window("main") {
                    d = d.set_parent(&w);
                }
                let picked = d.pick_files();
                tauri::async_runtime::spawn(async move {
                    let _ = tx.send(picked.await);
                });
            })
            .ok()?;
        Some(rx.recv().ok()??.iter().map(|f| f.path().to_path_buf()).collect())
    }
    fn open_path(&self, p: &Path, reveal: bool) -> bool {
        // running a program somebody sent takes a deliberate step in the file manager
        if reveal || runs_code(p) {
            opener::reveal(p).or_else(|_| opener::open(p.parent().unwrap_or(p))).is_ok()
        } else {
            opener::open(p).is_ok()
        }
    }
    fn notify(&self, title: &str, body: &str, chat: &str) -> bool {
        let (app, title, body, chat) = (self.0.clone(), title.to_string(), body.to_string(), chat.to_string());
        std::thread::spawn(move || toast(app, &title, &body, chat));
        true
    }
}

fn runs_code(p: &Path) -> bool {
    const EXT: &[&str] = &[
        "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "reg", "jar", "pif", "cpl", "msc", "url", "chm", "iso", "appref-ms",
        "sh", "run", "desktop", "appimage", "deb", "rpm", "py", "pl", "rb", "app", "command", "pkg", "dmg", "workflow", "terminal", "scpt", "apk",
    ];
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXT.contains(&e.to_ascii_lowercase().as_str())) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return p.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    }
    #[cfg(not(unix))]
    false
}

#[cfg(windows)]
fn toast(app: AppHandle, title: &str, body: &str, chat: String) {
    use tauri_winrt_notification::Toast;
    let make = |id: &str| {
        let (app, chat) = (app.clone(), chat.clone());
        Toast::new(id).title(title).text1(body).on_activated(move |_| {
            show(&app, Some(chat.clone()));
            Ok(())
        })
    };
    // the portable build has no Start menu entry, which Windows wants for the app's own name
    if make(&app.config().identifier).show().is_err() {
        let _ = make(Toast::POWERSHELL_APP_ID).show();
    }
}
#[cfg(not(windows))]
fn toast(app: AppHandle, title: &str, body: &str, chat: String) {
    let mut n = notify_rust::Notification::new();
    n.summary(title).body(body).appname("Hamsaye");
    #[cfg(target_os = "linux")]
    n.icon("hamsaye").action("default", "Open").hint(notify_rust::Hint::DesktopEntry("Hamsaye".into()));
    #[cfg(target_os = "linux")]
    if let Ok(h) = n.show() {
        h.wait_for_action(|a| {
            if a == "default" {
                show(&app, Some(chat));
            }
        });
    }
    #[cfg(target_os = "macos")]
    if n.show().is_ok() {
        let _ = (app, chat);
    }
}

/// Brings the window to the front, making it first if it was closed.
fn show(app: &AppHandle, chat: Option<String>) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = a.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            if let Some(c) = chat {
                a.state::<Arc<Core>>().emit(json!({"ev":"open","chat":c}));
            }
        } else if let Err(e) = open_window(&a, chat) {
            eprintln!("window: {e:#}");
        }
    });
}

fn open_window(app: &AppHandle, chat: Option<String>) -> anyhow::Result<()> {
    let core = app.state::<Arc<Core>>().inner().clone();
    let mut url: tauri::Url = core.ui_url().parse()?;
    if let Some(c) = chat {
        url.set_fragment(Some(&format!("chat={c}")));
    }
    let port = url.port();
    let downloads = core.cfg.downloads.clone();
    let place: Value = core.settings()["window"].clone();
    let n = |k: &str, d: f64| place[k].as_f64().unwrap_or(d);
    let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .title(if core.persian() { "همسایه" } else { "Hamsaye" })
        .inner_size(n("w", 1120.0), n("h", 760.0))
        .min_inner_size(360.0, 480.0)
        .maximized(place["max"] == true)
        .on_navigation(move |u| {
            if u.host_str() == Some("127.0.0.1") && u.port() == port {
                return true;
            }
            link(u);
            false
        })
        .on_new_window(|u, _| {
            link(&u);
            NewWindowResponse::Deny
        })
        .on_download(move |_, e| {
            if let DownloadEvent::Requested { destination, .. } = e {
                let name = destination.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "file".into());
                let _ = std::fs::create_dir_all(&downloads);
                *destination = free_name(&downloads, Path::new(&name));
            }
            true
        })
        .build()?;
    #[cfg(target_os = "linux")]
    w.with_webview(|v| {
        use webkit2gtk::{PermissionRequestExt, SettingsExt, WebViewExt};
        let v = v.inner();
        if let Some(s) = v.settings() {
            s.set_enable_media_stream(true);
            s.set_enable_mediasource(true);
        }
        // the only page ever shown is our own; the navigation rule above keeps it so
        v.connect_permission_request(|_, r| {
            r.allow();
            true
        });
    })?;
    let _ = w.set_focus();
    Ok(())
}

fn link(u: &tauri::Url) {
    if matches!(u.scheme(), "http" | "https" | "mailto") {
        let _ = opener::open(u.as_str());
    }
}

fn free_name(dir: &Path, name: &Path) -> PathBuf {
    let (stem, ext) = (name.file_stem().unwrap_or_default().to_string_lossy().to_string(), name.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    (0..).map(|i| dir.join(if i == 0 { format!("{stem}{ext}") } else { format!("{stem} ({i}){ext}") })).find(|p| !p.exists()).unwrap()
}

fn tray(app: &tauri::App, core: &Arc<Core>) -> tauri::Result<()> {
    let fa = core.persian();
    let open = MenuItem::with_id(app, "open", if fa { "باز کردن همسایه" } else { "Open Hamsaye" }, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", if fa { "خروج (دریافت پیام متوقف می‌شود)" } else { "Quit (stops receiving messages)" }, true, None::<&str>)?;
    let icon = app.default_window_icon().cloned().expect("bundled icon");
    TrayIconBuilder::with_id("tray")
        .icon(icon)
        .tooltip("Hamsaye")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show(app, None),
            "quit" => {
                app.state::<Leaving>().0.store(true, Ordering::Relaxed);
                app.state::<Arc<Core>>().stop();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(t.app_handle(), None);
            }
        })
        .build(app)?;
    Ok(())
}

struct Leaving(AtomicBool);

fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "error".into())).init();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app, None)))
        .plugin(tauri_plugin_autostart::Builder::new().arg("--hidden").build())
        .manage(Leaving(AtomicBool::new(false)))
        .setup(|app| {
            let h = app.handle().clone();
            let cfg = Config {
                data: std::env::var_os("HAMSAYE_DATA").map(PathBuf::from).map_or_else(|| app.path().app_local_data_dir(), Ok)?,
                downloads: app.path().download_dir().unwrap_or_else(|_| app.path().home_dir().unwrap_or_default()).join("Hamsaye"),
                port: DEFAULT_PORT,
                http_port: 0,
                discovery: true,
                device_name: gethostname::gethostname().to_string_lossy().into_owned(),
                platform: std::env::consts::OS.into(),
                locale: sys_locale::get_locale().unwrap_or_default(),
            };
            let core = tauri::async_runtime::block_on(Core::start(cfg))?;
            *core.shell.write() = Arc::new(Desktop(h.clone()));
            app.manage(core.clone());
            if let Err(e) = tray(app, &core) {
                eprintln!("no tray: {e}");
            }
            // first run: start with the computer, so messages arrive and can be carried for others
            if core.settings()["autostart"].is_null() {
                let on = app.autolaunch().enable().is_ok();
                let _ = core.set_settings(json!({ "autostart": on }));
            }
            if !std::env::args().any(|a| a == "--hidden") {
                open_window(&h, None)?;
            }
            let (c, a) = (core.clone(), h);
            tauri::async_runtime::spawn(async move {
                let mut rx = c.ui.subscribe();
                let mut last = String::new();
                loop {
                    match rx.recv().await {
                        Ok(m) if m.contains(r#""ev":"settings""#) => {
                            let want = c.settings()["autostart"] == true;
                            let l = a.autolaunch();
                            if l.is_enabled().is_ok_and(|on| on != want) {
                                let _ = if want { l.enable() } else { l.disable() };
                            }
                        }
                        Ok(m) if m.contains(r#""ev":"chat""#) => {
                            let Ok(v) = rpc::call(&c, 0, "chats", json!({})).await else { continue };
                            let n: i64 = v.as_array().map_or(0, |l| l.iter().map(|x| x["unread"].as_i64().unwrap_or(0)).sum());
                            let tip = if n > 0 { format!("Hamsaye ({n})") } else { "Hamsaye".into() };
                            if tip != last {
                                if let Some(t) = a.tray_by_id("tray") {
                                    let _ = t.set_tooltip(Some(&tip));
                                }
                                last = tip;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                        _ => {}
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|w, e| {
            let core = w.state::<Arc<Core>>();
            match e {
                WindowEvent::DragDrop(DragDropEvent::Enter { .. }) => core.emit(json!({"ev":"drag","on":true})),
                WindowEvent::DragDrop(DragDropEvent::Leave) => core.emit(json!({"ev":"drag","on":false})),
                WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                    core.emit(json!({"ev":"drag","on":false}));
                    let (core, paths) = (core.inner().clone(), paths.clone());
                    std::thread::spawn(move || {
                        let files: Vec<_> = paths.iter().filter(|p| p.is_file()).filter_map(|p| core.add_path(p, None).ok()).collect();
                        core.emit(json!({"ev":"dropped","files":files}));
                    });
                }
                WindowEvent::CloseRequested { .. } => {
                    let (max, f) = (w.is_maximized().unwrap_or(false), w.scale_factor().unwrap_or(1.0));
                    if let Ok(s) = w.inner_size() {
                        let s = s.to_logical::<f64>(f);
                        let old = core.settings()["window"].clone();
                        let v = if max { json!({"w":old["w"],"h":old["h"],"max":true}) } else { json!({"w":s.width,"h":s.height,"max":false}) };
                        let _ = core.set_settings(json!({ "window": v }));
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("start")
        .run(|app, e| match e {
            // the last window closing is not the end: the engine stays
            tauri::RunEvent::ExitRequested { api, code, .. } if code.is_none() && !app.state::<Leaving>().0.load(Ordering::Relaxed) => api.prevent_exit(),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show(app, None),
            _ => {}
        });
}
