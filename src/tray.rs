//! System tray icon (Windows): close/minimize to tray, quick controls, live speed tooltip.

use crate::engine::Engine;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
#[cfg(not(target_os = "android"))]
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
#[cfg(not(target_os = "android"))]
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

static HWND: AtomicIsize = AtomicIsize::new(0);
pub static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn set_hwnd(h: isize) {
    HWND.store(h, Ordering::Relaxed);
}

pub fn available() -> bool {
    cfg!(windows) && HWND.load(Ordering::Relaxed) != 0
}

/// Hide the window into the tray (Windows only).
pub fn hide() {
    let h = HWND.load(Ordering::Relaxed);
    if h == 0 { return; }
    HIDDEN.store(true, Ordering::Relaxed);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        ShowWindow(h as _, SW_HIDE);
    }
}

/// Bring the window back from the tray.
pub fn show() {
    let h = HWND.load(Ordering::Relaxed);
    if h == 0 { return; }
    HIDDEN.store(false, Ordering::Relaxed);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow};
        ShowWindow(h as _, SW_SHOW);
        ShowWindow(h as _, SW_RESTORE);
        SetForegroundWindow(h as _);
    }
}

#[cfg(target_os = "android")]
pub struct Tray;
#[cfg(target_os = "android")]
impl Tray { pub fn set_tooltip(&self, _: &str) {} }
#[cfg(target_os = "android")]
pub fn create(_: Arc<Engine>, _: eframe::egui::Context) -> Option<Tray> { None }

#[cfg(not(target_os = "android"))]
pub struct Tray {
    icon: TrayIcon,
}

#[cfg(not(target_os = "android"))]
impl Tray {
    pub fn set_tooltip(&self, s: &str) {
        let _ = self.icon.set_tooltip(Some(s));
    }
}

#[cfg(not(target_os = "android"))]
fn icon_rgba() -> Option<tray_icon::Icon> {
    // Decode the bundled PNG through egui's loader-free path: eframe re-exports image decoding.
    let d = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok()?;
    tray_icon::Icon::from_rgba(d.rgba, d.width, d.height).ok()
}

/// Creates the tray icon. Handlers run on the tray thread, so they act directly
/// (Win32 show/hide, engine calls) instead of waiting for the hidden window to repaint.
#[cfg(not(target_os = "android"))]
pub fn create(engine: Arc<Engine>, ctx: eframe::egui::Context) -> Option<Tray> {
    if !cfg!(windows) { return None; }
    let open = MenuItem::new("Open Osmium", true, None);
    let pause = MenuItem::new("Pause all", true, None);
    let resume = MenuItem::new("Resume all", true, None);
    let turtle = MenuItem::new("Toggle alternate speed", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let sep = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    for item in [&open as &dyn tray_icon::menu::IsMenuItem, &sep, &pause, &resume, &turtle, &sep2, &quit] {
        let _ = menu.append(item);
    }
    let ids = (open.id().clone(), pause.id().clone(), resume.id().clone(), turtle.id().clone(), quit.id().clone());
    let e = engine.clone();
    let c = ctx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        if ev.id == ids.0 { show(); c.request_repaint(); }
        else if ev.id == ids.1 { e.pause_all(); }
        else if ev.id == ids.2 { e.resume_all(); }
        else if ev.id == ids.3 {
            let mut s = e.settings.lock().clone();
            s.alt_enabled = !s.alt_enabled;
            e.apply_settings(s);
        } else if ev.id == ids.4 {
            e.save();
            std::process::exit(0);
        }
    })));
    let c2 = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        let left_up = matches!(ev, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. });
        if left_up || matches!(ev, TrayIconEvent::DoubleClick { .. }) {
            if HIDDEN.load(Ordering::Relaxed) { show(); } else { hide(); }
            c2.request_repaint();
        }
    }));
    let mut b = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Osmium by hxypa").with_menu_on_left_click(false);
    if let Some(i) = icon_rgba() { b = b.with_icon(i); }
    b.build().ok().map(|icon| Tray { icon })
}

/// Start with Windows (registry Run key) / with the desktop session on Linux.
pub fn set_autostart(on: bool) {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut c = std::process::Command::new("reg");
        if on {
            c.args(["add", key, "/v", "Osmium", "/t", "REG_SZ", "/f", "/d"]).arg(format!("\"{exe}\" --minimized"));
        } else {
            c.args(["delete", key, "/v", "Osmium", "/f"]);
        }
        let _ = c.creation_flags(0x0800_0000).status();
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let dir = dirs::config_dir().unwrap_or_default().join("autostart");
        let file = dir.join("osmium.desktop");
        if on {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&file, format!("[Desktop Entry]\nType=Application\nName=Osmium\nExec=\"{exe}\" --minimized\nX-GNOME-Autostart-enabled=true\n"));
        } else {
            let _ = std::fs::remove_file(file);
        }
    }
    #[cfg(any(target_os = "macos", target_os = "android"))]
    let _ = (on, exe);
}

/// Desktop notification (finished downloads, safety warnings).
pub fn notify(engine: &Engine, title: &str, body: &str) {
    if !engine.settings.lock().notifications { return; }
    crate::plat::notify(title, body);
}

/// Rounded window corners. Windows 11 rounds the real window (smooth, and the frosted blur follows it);
/// on Windows 10 the window is clipped to a rounded shape instead. Maximized windows stay square.
pub fn round_corners(maximized: bool, width: i32, height: i32, roundness: f32) {
    let _ = roundness;
    let h = HWND.load(Ordering::Relaxed);
    if h == 0 { return; }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
        use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        let square = maximized || roundness < 0.25;
        // DWMWCP_DONOTROUND / DWMWCP_ROUNDSMALL / DWMWCP_ROUND
        let pref: i32 = if square { 1 } else if roundness < 0.8 { 3 } else { 2 };
        let hr = DwmSetWindowAttribute(h as _, DWMWA_WINDOW_CORNER_PREFERENCE as _, &pref as *const i32 as *const _, 4);
        if hr < 0 {
            if square {
                SetWindowRgn(h as _, std::ptr::null_mut(), 1);
            } else {
                let r = (16.0 * roundness.min(2.0)) as i32;
                let rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, r, r);
                SetWindowRgn(h as _, rgn, 1);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (maximized, width, height);
}
