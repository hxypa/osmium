//! The few things that work differently on a phone: clipboard, file pickers, opening links and files,
//! notifications, and keeping downloads alive in the background.
//! Desktop builds use the usual crates; Android calls into the small Java shell in `android/`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub const ANDROID: bool = cfg!(target_os = "android");

// ---------------------------------------------------------------- clipboard

#[cfg(not(target_os = "android"))]
pub struct Clip(arboard::Clipboard);

#[cfg(not(target_os = "android"))]
impl Clip {
    pub fn new() -> Option<Self> { arboard::Clipboard::new().ok().map(Clip) }
    pub fn get_text(&mut self) -> Result<String, ()> { self.0.get_text().map_err(|_| ()) }
    pub fn set_text(&mut self, t: String) -> Result<(), ()> { self.0.set_text(t).map_err(|_| ()) }
}

#[cfg(target_os = "android")]
pub struct Clip;

#[cfg(target_os = "android")]
impl Clip {
    pub fn new() -> Option<Self> { Some(Clip) }
    pub fn get_text(&mut self) -> Result<String, ()> { android::string("osmiumClipboard").ok_or(()) }
    pub fn set_text(&mut self, t: String) -> Result<(), ()> { android::call_str("osmiumSetClipboard", &t); Ok(()) }
}

// ---------------------------------------------------------------- file pickers

#[cfg(not(target_os = "android"))]
pub use rfd::FileDialog;

/// Phones have no desktop-style file picker here; folders are typed in, and files come in by sharing.
/// Saving a named file (like a settings export) goes to Download/Osmium, and opening one reads it back from there.
#[cfg(target_os = "android")]
#[derive(Default)]
pub struct FileDialog { name: Option<String>, json: bool }

#[cfg(target_os = "android")]
impl FileDialog {
    pub fn new() -> Self { FileDialog::default() }
    pub fn add_filter(mut self, _: &str, exts: &[&str]) -> Self { self.json |= exts.contains(&"json"); self }
    pub fn set_directory(self, _: impl AsRef<Path>) -> Self { self }
    pub fn set_file_name(mut self, n: impl Into<String>) -> Self { self.name = Some(n.into()); self }
    pub fn pick_file(self) -> Option<PathBuf> {
        let f = downloads_dir()?.join("osmium-settings.json");
        (self.json && f.is_file()).then_some(f)
    }
    pub fn pick_files(self) -> Option<Vec<PathBuf>> { None }
    pub fn pick_folder(self) -> Option<PathBuf> { None }
    pub fn save_file(self) -> Option<PathBuf> {
        let d = downloads_dir()?;
        let _ = std::fs::create_dir_all(&d);
        Some(d.join(self.name?))
    }
}

// ---------------------------------------------------------------- links, files, notifications

pub fn open_url(url: &str) {
    #[cfg(target_os = "android")]
    android::call_str("osmiumOpenUrl", url);
    #[cfg(windows)]
    { let _ = std::process::Command::new("explorer").arg(url).spawn(); }
    #[cfg(target_os = "macos")]
    { let _ = std::process::Command::new("open").arg(url).spawn(); }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    { let _ = std::process::Command::new("xdg-open").arg(url).spawn(); }
}

/// Opens a finished file with whatever app handles it.
pub fn open_file(path: &Path) {
    #[cfg(target_os = "android")]
    android::call_str("osmiumOpenFile", &path.to_string_lossy());
    #[cfg(windows)]
    { let _ = std::process::Command::new("explorer").arg(path).spawn(); }
    #[cfg(all(not(windows), not(target_os = "android")))]
    { let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(path).spawn(); }
}

/// Sends a file to another app (phones only; desktops show it in the file manager instead).
pub fn share_file(path: &Path) {
    #[cfg(target_os = "android")]
    android::call_str("osmiumShareFile", &path.to_string_lossy());
    #[cfg(not(target_os = "android"))]
    crate::util::reveal(path);
}

pub fn notify(title: &str, body: &str) {
    #[cfg(target_os = "android")]
    android::call_str2("osmiumNotify", title, body);
    #[cfg(not(target_os = "android"))]
    {
        let (t, b) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            let _ = notify_rust::Notification::new().appname("Osmium").summary(&t).body(&b).show();
        });
    }
}

/// While downloads run, Android needs a visible notification or it stops the app in the background.
pub fn keep_alive(active: bool, text: &str) {
    #[cfg(target_os = "android")]
    android::call_bool_str("osmiumSetBusy", active, text);
    let _ = (active, text);
}

/// Hands a downloaded update to the system installer (Android).
pub fn install_apk(path: &Path) {
    #[cfg(target_os = "android")]
    android::call_str("osmiumInstallApk", &path.to_string_lossy());
    let _ = path;
}

/// The phone's back button: true once per press.
pub fn take_back() -> bool {
    #[cfg(target_os = "android")]
    return android::boolean("osmiumTakeBack");
    #[cfg(not(target_os = "android"))]
    false
}

/// Links shared to Osmium from another app (browser, YouTube, chats).
pub fn take_shared() -> Option<String> {
    #[cfg(target_os = "android")]
    return android::string("osmiumTakeShared").filter(|s| !s.is_empty());
    #[cfg(not(target_os = "android"))]
    None
}

/// Room taken by the status bar and the navigation bar (or keyboard), in screen pixels.
pub fn insets() -> (f32, f32) {
    #[cfg(target_os = "android")]
    if let Some(s) = android::string("osmiumInsets") {
        let mut it = s.split(',').map(|x| x.trim().parse::<f32>().unwrap_or(0.0));
        return (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0));
    }
    (0.0, 0.0)
}

pub fn show_keyboard(show: bool) {
    #[cfg(target_os = "android")]
    android::call_bool("osmiumKeyboard", show);
    let _ = show;
}

/// Leaves Osmium running in the background (the back button on the main screen).
pub fn to_background() {
    #[cfg(target_os = "android")]
    android::call0("osmiumToBack");
}

/// Quits for real: stops background downloads too.
pub fn quit() {
    #[cfg(target_os = "android")]
    android::call0("osmiumQuit");
}

/// Where Osmium keeps its settings and lists.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return android::string("osmiumFilesDir").map(PathBuf::from);
    #[cfg(not(target_os = "android"))]
    None
}

/// The phone's shared Download folder.
pub fn downloads_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return android::string("osmiumDownloadsDir").map(PathBuf::from);
    #[cfg(not(target_os = "android"))]
    None
}

// ---------------------------------------------------------------- JNI

/// Android: remember Osmium's screen (the activity), which is where the Java helpers live.
#[cfg(target_os = "android")]
pub fn set_activity(ptr: *mut std::ffi::c_void) {
    android::ACTIVITY.store(ptr, std::sync::atomic::Ordering::Release);
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JObject, JString, JValue};
    use jni::JNIEnv;
    use std::sync::atomic::{AtomicPtr, Ordering};

    /// The OsmiumActivity object (a global reference owned by Android). The context that
    /// ndk-context offers is the Application, which doesn't have Osmium's helper methods.
    pub static ACTIVITY: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// Runs `f` with the Java activity. Errors (and Java exceptions) are swallowed: a missing
    /// clipboard or notification must never take the app down.
    fn with<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Option<R> {
        let ctx = ndk_context::android_context();
        let vm = match unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) } { Ok(v) => v, Err(e) => { log::warn!("no java vm: {e}"); return None; } };
        // Stay attached: detaching a thread Android attached itself would break it.
        let mut env = match vm.attach_current_thread_permanently() { Ok(e) => e, Err(e) => { log::warn!("couldn't attach to java: {e}"); return None; } };
        let ptr = ACTIVITY.load(Ordering::Acquire);
        if ptr.is_null() { return None; }
        let act = unsafe { JObject::from_raw(ptr.cast()) };
        let r = f(&mut env, &act);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        if let Err(e) = &r { log::warn!("java call failed: {e}"); }
        r.ok()
    }

    pub fn call0(m: &str) {
        with(|e, a| e.call_method(a, m, "()V", &[]).map(|_| ()));
    }
    pub fn call_str(m: &str, s: &str) {
        with(|e, a| {
            let js = e.new_string(s)?;
            e.call_method(a, m, "(Ljava/lang/String;)V", &[JValue::Object(&js)]).map(|_| ())
        });
    }
    pub fn call_str2(m: &str, s: &str, t: &str) {
        with(|e, a| {
            let (js, jt) = (e.new_string(s)?, e.new_string(t)?);
            e.call_method(a, m, "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&js), JValue::Object(&jt)]).map(|_| ())
        });
    }
    pub fn call_bool(m: &str, b: bool) {
        with(|e, a| e.call_method(a, m, "(Z)V", &[JValue::Bool(b as u8)]).map(|_| ()));
    }
    pub fn call_bool_str(m: &str, b: bool, s: &str) {
        with(|e, a| {
            let js = e.new_string(s)?;
            e.call_method(a, m, "(ZLjava/lang/String;)V", &[JValue::Bool(b as u8), JValue::Object(&js)]).map(|_| ())
        });
    }
    pub fn boolean(m: &str) -> bool {
        with(|e, a| e.call_method(a, m, "()Z", &[])?.z()).unwrap_or(false)
    }
    pub fn string(m: &str) -> Option<String> {
        with(|e, a| {
            let o = e.call_method(a, m, "()Ljava/lang/String;", &[])?.l()?;
            if o.is_null() { return Ok(None); }
            let js = JString::from(o);
            let s: String = e.get_string(&js)?.into();
            Ok(Some(s))
        }).flatten()
    }
}
