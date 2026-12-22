#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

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

use engine::{AddRequest, Engine, Settings, Status};
use std::time::Duration;

fn settings_port() -> u16 {
    std::fs::read(engine::data_dir().join("settings.json")).ok()
        .and_then(|b| serde_json::from_slice::<Settings>(&b).ok()).unwrap_or_default().bridge_port
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Osmium.exe is a windowed app; for command-line use, print into the terminal that started it.
    #[cfg(windows)]
    if args.first().map(|a| a == "--scan" || a == "--headless").unwrap_or(false) {
        unsafe { windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS); }
    }
    if args.first().map(|a| a == "--scan").unwrap_or(false) {
        // osmium --scan <path>: print a safety report and exit (handy for scripts and testing)
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("rt");
        let engine = Engine::new(rt.handle().clone());
        let path = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_default());
        let r = rt.block_on(scan::scan(engine, path));
        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
        return;
    }
    // `Osmium --uninstall-cleanup`: run by the uninstaller to remove Osmium's own Windows entries.
    if args.first().map(|a| a == "--uninstall-cleanup").unwrap_or(false) {
        tray::set_autostart(false);
        win::set_explorer_scan(false);
        win::set_default_handler(false);
        return;
    }
    // `Osmium --solve <id> <url> <name> ...`: the solver window for hosts that want a person.
    if args.first().map(|a| a == "--solve").unwrap_or(false) {
        solve::run(solve::parse_args(&args[1..]), settings_port());
        return;
    }
    // `Osmium --scan-gui <file>` (e.g. from an Explorer "Scan with Osmium" entry) opens the report in the app.
    if args.first().map(|a| a == "--scan-gui").unwrap_or(false) {
        let p = args.get(1).cloned().unwrap_or_default();
        if server::post_local(&settings_port(), "/scan", &serde_json::json!({ "path": p }).to_string()) { return; }
        args = vec![];
    }
    let after_update = args.iter().any(|a| a == "--after-update");
    args.retain(|a| a != "--after-update");
    let minimized = args.iter().any(|a| a == "--minimized");
    args.retain(|a| a != "--minimized");
    let headless = args.first().map(|a| a == "--headless").unwrap_or(false);
    if headless { args.remove(0); }

    let settings: Settings = std::fs::read(engine::data_dir().join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    // Single instance: hand links (or just "show yourself") to an already-running Osmium.
    if !headless && !after_update && server::forward_to_running(&args, settings.bridge_port) {
        return;
    }

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    let engine = Engine::new(rt.handle().clone());
    engine.start();
    if !args.is_empty() {
        engine.add(AddRequest { links: args, ..Default::default() });
    }

    if headless {
        run_headless(&engine, &rt);
        return;
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Osmium by hxypa")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([820.0, 460.0])
            .with_drag_and_drop(true)
            .with_transparent(true)
            .with_decorations(false)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()),
        ..Default::default()
    };
    let e2 = engine.clone();
    let _ = eframe::run_native(
        "Osmium",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, e2, minimized)))),
    );
    engine.save();
}

/// No window: download what's queued, print progress, exit when nothing is left.
fn run_headless(engine: &std::sync::Arc<Engine>, rt: &tokio::runtime::Runtime) {
    rt.block_on(async {
        let started = std::time::Instant::now();
        tokio::time::sleep(Duration::from_millis(500)).await;
        loop {
            let jobs = engine.snapshot();
            for j in &jobs {
                println!(
                    "[{:>3}] {:<8} {:<40.40} {:>6.1}% {:>12} {:<12} {}",
                    j.id,
                    j.kind.label(),
                    j.name,
                    j.progress() * 100.0,
                    util::fmt_speed(j.speed),
                    j.status.label(),
                    j.detail
                );
            }
            let pending = jobs.iter().any(|j| matches!(j.status, Status::Queued | Status::Resolving | Status::Downloading));
            // Stay up a few seconds so links can arrive through the browser bridge.
            if !pending && started.elapsed() > Duration::from_secs(5) {
                break;
            }
            println!("---");
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    engine.save();
}
