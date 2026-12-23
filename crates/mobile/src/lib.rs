//! One engine per process, started by whichever comes first: the app's screen or the background service.
use hamsaye_core::{Config, Core, Shell, DEFAULT_PORT};
use serde_json::json;
use std::{path::PathBuf, sync::{Arc, Mutex}};

struct Running {
    core: Arc<Core>,
    _rt: tokio::runtime::Runtime,
}
static ENGINE: Mutex<Option<Running>> = Mutex::new(None);

pub fn start(data: String, downloads: String, name: String, platform: &str, locale: String, shell: Arc<dyn Shell>) -> anyhow::Result<String> {
    let mut e = ENGINE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(r) = &*e {
        return Ok(r.core.ui_url());
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build()?;
    let cfg = Config { data: PathBuf::from(data), downloads: PathBuf::from(downloads), port: DEFAULT_PORT, http_port: 0, discovery: true, device_name: name, platform: platform.into(), locale };
    let core = rt.block_on(Core::start(cfg))?;
    *core.shell.write() = shell;
    let url = core.ui_url();
    *e = Some(Running { core, _rt: rt });
    Ok(url)
}

pub fn stop() {
    if let Some(r) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).take() {
        r.core.stop();
        r._rt.shutdown_timeout(std::time::Duration::from_secs(2));
    }
}

fn with(f: impl FnOnce(&Arc<Core>)) {
    if let Some(r) = &*ENGINE.lock().unwrap_or_else(|p| p.into_inner()) {
        f(&r.core);
    }
}
pub fn open_chat(chat: String) {
    with(|c| c.emit(json!({"ev":"open","chat":chat})));
}
/// The network changed or the app came back: look for everyone again right away.
pub fn wake() {
    with(|c| c.wake());
}

/// Registers a file from the device and returns its reference as JSON.
pub fn add(path: String, name: String) -> Option<String> {
    let core = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_ref()?.core.clone();
    core.add_path(std::path::Path::new(&path), Some(&name)).ok().and_then(|r| serde_json::to_string(&r).ok())
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use jni::{objects::{GlobalRef, JClass, JString, JValue}, sys::jstring, JNIEnv, JavaVM};

    /// Calls the static methods of org.hamsaye.app.Engine.
    struct Droid {
        vm: JavaVM,
        class: GlobalRef,
    }
    impl Droid {
        fn call(&self, f: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<bool>) -> bool {
            let Ok(mut env) = self.vm.attach_current_thread() else { return false };
            let class: &JClass = self.class.as_obj().into();
            let r = f(&mut env, class);
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            r.unwrap_or(false)
        }
    }
    impl Shell for Droid {
        fn notify(&self, title: &str, body: &str, chat: &str) -> bool {
            self.call(|e, c| {
                let (t, b, i) = (e.new_string(title)?, e.new_string(body)?, e.new_string(chat)?);
                e.call_static_method(c, "notify", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&t), JValue::Object(&b), JValue::Object(&i)])?.z()
            })
        }
        fn open_path(&self, p: &std::path::Path, _reveal: bool) -> bool {
            self.call(|e, c| {
                let s = e.new_string(p.to_string_lossy())?;
                e.call_static_method(c, "open", "(Ljava/lang/String;)Z", &[JValue::Object(&s)])?.z()
            })
        }
    }

    fn text(env: &mut JNIEnv, s: &JString) -> String {
        env.get_string(s).map(Into::into).unwrap_or_default()
    }

    #[no_mangle]
    pub extern "system" fn Java_org_hamsaye_app_Engine_nativeStart(mut env: JNIEnv, class: JClass, data: JString, downloads: JString, name: JString, locale: JString) -> jstring {
        let r = (|| -> anyhow::Result<String> {
            let shell = Droid { vm: env.get_java_vm()?, class: env.new_global_ref(&class)? };
            let (d, l, n, o) = (text(&mut env, &data), text(&mut env, &downloads), text(&mut env, &name), text(&mut env, &locale));
            super::start(d, l, n, "android", o, Arc::new(shell))
        })();
        match r {
            Ok(u) => env.new_string(u).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut()),
            Err(e) => {
                let _ = env.throw_new("java/lang/RuntimeException", format!("{e:#}"));
                std::ptr::null_mut()
            }
        }
    }
    #[no_mangle]
    pub extern "system" fn Java_org_hamsaye_app_Engine_nativeAdd(mut env: JNIEnv, _: JClass, path: JString, name: JString) -> jstring {
        let (p, n) = (text(&mut env, &path), text(&mut env, &name));
        super::add(p, n).and_then(|s| env.new_string(s).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
    }
    #[no_mangle]
    pub extern "system" fn Java_org_hamsaye_app_Engine_nativeStop(_: JNIEnv, _: JClass) {
        super::stop();
    }
    #[no_mangle]
    pub extern "system" fn Java_org_hamsaye_app_Engine_nativeOpenChat(mut env: JNIEnv, _: JClass, chat: JString) {
        let c = text(&mut env, &chat);
        super::open_chat(c);
    }
    #[no_mangle]
    pub extern "system" fn Java_org_hamsaye_app_Engine_nativeWake(_: JNIEnv, _: JClass) {
        super::wake();
    }
}

/// Plain C functions for Swift.
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple {
    use super::*;
    use std::ffi::{c_char, CStr, CString};

    type Notify = extern "C" fn(*const c_char, *const c_char, *const c_char);
    type Open = extern "C" fn(*const c_char) -> bool;
    struct Apple {
        notify: Notify,
        open: Open,
    }
    fn c(s: &str) -> CString {
        CString::new(s.replace('\0', "")).unwrap_or_default()
    }
    impl Shell for Apple {
        fn notify(&self, title: &str, body: &str, chat: &str) -> bool {
            let (t, b, i) = (c(title), c(body), c(chat));
            (self.notify)(t.as_ptr(), b.as_ptr(), i.as_ptr());
            true
        }
        fn open_path(&self, p: &std::path::Path, _reveal: bool) -> bool {
            let p = c(&p.to_string_lossy());
            (self.open)(p.as_ptr())
        }
    }
    unsafe fn s(p: *const c_char) -> String {
        if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }

    /// Returns the address of the interface, to be released with `hamsaye_free`, or null.
    ///
    /// # Safety
    /// The strings must be valid, zero-terminated UTF-8.
    #[no_mangle]
    pub unsafe extern "C" fn hamsaye_start(data: *const c_char, downloads: *const c_char, name: *const c_char, locale: *const c_char, notify: Notify, open: Open) -> *mut c_char {
        match super::start(s(data), s(downloads), s(name), "ios", s(locale), Arc::new(Apple { notify, open })) {
            Ok(u) => c(&u).into_raw(),
            Err(e) => {
                eprintln!("hamsaye: {e:#}");
                std::ptr::null_mut()
            }
        }
    }
    /// # Safety
    /// `p` must come from `hamsaye_start` and be released once.
    #[no_mangle]
    pub unsafe extern "C" fn hamsaye_free(p: *mut c_char) {
        if !p.is_null() {
            drop(CString::from_raw(p));
        }
    }
    #[no_mangle]
    pub extern "C" fn hamsaye_stop() {
        super::stop();
    }
    /// # Safety
    /// `chat` must be a valid, zero-terminated string.
    #[no_mangle]
    pub unsafe extern "C" fn hamsaye_open_chat(chat: *const c_char) {
        super::open_chat(s(chat));
    }
    #[no_mangle]
    pub extern "C" fn hamsaye_wake() {
        super::wake();
    }
}
