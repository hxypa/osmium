//! Osmium for Android. The desktop app's engine and screens, started by the Java shell in `android/`.
#![cfg(target_os = "android")]

mod engine;
mod extract;
mod ftp;
mod hosters;
mod http;
mod media;
mod scan;
mod theme;
mod tray;
mod update;
mod win;
mod server;
mod solve;
mod torrent;
mod ui;
mod util;
mod plat;

use std::sync::{Arc, OnceLock};

/// One engine per app process: downloads keep going while the screen is away.
static ENGINE: OnceLock<(tokio::runtime::Runtime, Arc<engine::Engine>)> = OnceLock::new();

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    plat::set_activity(app.activity_as_ptr());
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("osmium"));
    // Keep a note of crashes (in the phone's log too) so what went wrong can be found later.
    std::panic::set_hook(Box::new(|info| {
        log::error!("crash: {info}");
        let _ = std::fs::write(engine::data_dir().join("crash.txt"), format!("{info}\n\n{}", std::backtrace::Backtrace::force_capture()));
    }));
    log::info!("starting: data {:?}, downloads {:?}", plat::data_dir(), plat::downloads_dir());
    let (_, engine) = ENGINE.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
        let engine = engine::Engine::new(rt.handle().clone());
        log::info!("engine ready");
        engine.start();
        log::info!("engine started");
        (rt, engine)
    });
    let e2 = engine.clone();
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |b| {
            use winit::platform::android::EventLoopBuilderExtAndroid;
            b.with_android_app(app);
        })),
        persistence_path: Some(engine::data_dir().join("window.ron")),
        ..Default::default()
    };
    log::info!("opening the window");
    let r = eframe::run_native("Osmium", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, e2, false)))));
    log::info!("window closed: {:?}", r.err());
    engine.save();
}

// Called by the Java background service (DownloadService) to keep its notification current.

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_hxypa_osmium_DownloadService_osmiumStatus(env: jni::JNIEnv, _: jni::objects::JClass) -> jni::sys::jstring {
    let note = ENGINE.get().map(|(_, e)| ui::busy_note(e)).unwrap_or_default();
    env.new_string(note).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_hxypa_osmium_DownloadService_osmiumPauseAll(_: jni::JNIEnv, _: jni::objects::JClass) {
    if let Some((_, e)) = ENGINE.get() { e.pause_all(); e.save(); }
}
