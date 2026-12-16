use crate::engine::*;
use crate::scan::{Level, ScanReport, Verdict};
use crate::theme::{self, Icon, Pal, WinBtn};
use crate::util::{fmt_bytes, fmt_eta, fmt_speed, reveal};
use eframe::egui::{self, Align, Color32, CursorIcon, FontFamily, FontId, Layout, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(PartialEq, Clone, Copy)]
enum Filter { All, Active, Finished, Torrents, Media, Failed }

#[derive(Clone, PartialEq)]
enum ReportTarget { Job(u64), Package(PathBuf), Manual }

#[derive(Clone, Copy, PartialEq)]
enum GuideTab { Start, Repacks, Hosts, Torrents, Videos, Safety, VirusTotal, Help }

pub struct App {
    engine: Arc<Engine>,
    filter: Filter,
    search: String,
    add_open: bool,
    add_text: String,
    add_package: String,
    add_dir: String,
    add_fmt: MediaFormat,
    add_force_media: bool,
    add_paused: bool,
    settings_open: bool,
    draft: Settings,
    clip: Option<arboard::Clipboard>,
    last_clip: String,
    last_clip_check: Instant,
    confirm_remove: Option<(Vec<u64>, String)>,
    delete_files: bool,
    collapsed: HashSet<String>,
    toast: Option<(String, Instant, bool)>,
    report: Option<ReportTarget>,
    guide_open: bool,
    guide_tab: GuideTab,
    applied: Option<(Theme, u32, bool)>,
    started: Instant,
    tray: Option<crate::tray::Tray>,
    window_ready: bool,
    start_minimized: bool,
    last_tooltip: Instant,
    search_id: egui::Id,
    last_title: String,
    pick_files: Option<(u64, Vec<bool>)>,
    update_dismissed: bool,
    updating: bool,
    last_shape: Option<(bool, i32, i32)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>, start_minimized: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        *engine.repaint.lock() = Some(Box::new(move || ctx.request_repaint()));
        theme::install_fonts(&cc.egui_ctx);
        let mut clip = arboard::Clipboard::new().ok();
        let last_clip = clip.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
        let settings = engine.settings.lock().clone();
        let first = !settings.seen_guide;
        if first {
            let mut s = settings.clone();
            s.seen_guide = true;
            engine.apply_settings(s);
        }
        App {
            filter: Filter::All,
            search: String::new(),
            add_open: false,
            add_text: String::new(),
            add_package: String::new(),
            add_dir: settings.download_dir.to_string_lossy().to_string(),
            add_fmt: settings.default_media_format,
            add_force_media: false,
            add_paused: false,
            settings_open: false,
            draft: settings,
            clip,
            last_clip,
            last_clip_check: Instant::now(),
            confirm_remove: None,
            delete_files: false,
            collapsed: HashSet::new(),
            toast: None,
            report: None,
            guide_open: first,
            guide_tab: GuideTab::Start,
            applied: None,
            started: Instant::now(),
            tray: None,
            window_ready: false,
            start_minimized,
            last_tooltip: Instant::now(),
            search_id: egui::Id::new("search"),
            last_title: String::new(),
            pick_files: None,
            update_dismissed: false,
            updating: false,
            last_shape: None,
            engine,
        }
    }

    fn toast(&mut self, s: impl Into<String>, ok: bool) {
        self.toast = Some((s.into(), Instant::now(), ok));
    }

    fn open_add(&mut self, text: String) {
        if !self.add_open {
            self.add_package.clear();
            self.add_force_media = false;
            self.add_paused = false;
            self.add_dir = self.engine.settings.lock().download_dir.to_string_lossy().to_string();
            self.add_text = text;
        } else if !text.is_empty() {
            if !self.add_text.is_empty() && !self.add_text.ends_with('\n') { self.add_text.push('\n'); }
            self.add_text.push_str(&text);
        }
        self.add_open = true;
    }

    fn check_clipboard(&mut self) {
        if !self.engine.settings.lock().clipboard_watch || self.last_clip_check.elapsed() < Duration::from_millis(900) { return; }
        self.last_clip_check = Instant::now();
        let Some(c) = self.clip.as_mut() else { return };
        let Ok(t) = c.get_text() else { return };
        if t == self.last_clip { return; }
        self.last_clip = t.clone();
        let links = extract_links(&t);
        if links.is_empty() { return; }
        let known: HashSet<String> = self.engine.snapshot().into_iter().map(|j| j.source).collect();
        let fresh: Vec<String> = links.into_iter().filter(|l| !known.contains(l) && !self.add_text.contains(l.as_str())).collect();
        if !fresh.is_empty() { self.open_add(fresh.join("\n")); }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<egui::DroppedFile> = ctx.input(|i| i.raw.dropped_files.clone());
        let mut links = Vec::new();
        for f in dropped {
            if let Some(p) = f.path {
                let s = p.to_string_lossy().to_string();
                if s.to_ascii_lowercase().ends_with(".torrent") { links.push(s); }
                else if s.to_ascii_lowercase().ends_with(".txt") {
                    if let Ok(t) = std::fs::read_to_string(&p) { links.extend(extract_links(&t)); }
                } else {
                    // Any other file: check it for safety.
                    self.engine.scan_any(p);
                    self.report = Some(ReportTarget::Manual);
                }
            }
        }
        if !links.is_empty() { self.open_add(links.join("\n")); }
    }

    fn sync_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame, p: &Pal) {
        let s = self.engine.settings.lock().clone();
        let key = (s.theme, (s.opacity * 100.0) as u32, s.frosted);
        if self.applied == Some(key) { return; }
        theme::apply(ctx, p);
        // Frosted glass behind the window (Windows 10/11). Other systems just get transparency.
        if s.frosted {
            let tint = if p.dark { (12, 13, 15, 110) } else { (236, 235, 231, 110) };
            if window_vibrancy::apply_acrylic(frame, Some(tint)).is_err() {
                let _ = window_vibrancy::apply_blur(frame, Some(tint));
            }
        } else {
            let _ = window_vibrancy::clear_acrylic(frame);
            let _ = window_vibrancy::clear_blur(frame);
        }
        self.applied = Some(key);
    }
}

// ---------------------------------------------------------------- small helpers

fn mono(s: impl Into<String>, size: f32, c: Color32) -> RichText {
    RichText::new(s).family(FontFamily::Monospace).size(size).color(c)
}

fn verdict_color(p: &Pal, v: Verdict) -> Color32 {
    match v {
        Verdict::Safe | Verdict::LooksOk => p.green,
        Verdict::Danger => p.red,
        Verdict::Caution => p.red.gamma_multiply(0.8).linear_multiply(1.0),
        Verdict::Unknown => p.dim,
    }
}

fn level_mark(p: &Pal, l: Level) -> (&'static str, Color32) {
    match l {
        Level::Good => ("+", p.green),
        Level::Info => ("·", p.dim),
        Level::Warn => ("!", p.text),
        Level::Bad => ("×", p.red),
    }
}

fn kind_tag(ui: &mut egui::Ui, p: &Pal, k: Kind) {
    let t = match k { Kind::Http => "http", Kind::Ftp => "ftp", Kind::Torrent => "torrent", Kind::Media => "media" };
    egui::Frame::none()
        .stroke(Stroke::new(1.0_f32, p.line))
        .rounding(Rounding::same(3.0))
        .inner_margin(egui::Margin::symmetric(5.0, 0.0))
        .show(ui, |ui| ui.label(mono(t, 10.5, p.dim)));
}

fn status_color(p: &Pal, s: &Status) -> Color32 {
    match s {
        Status::Done | Status::Seeding => p.green,
        Status::Failed(_) => p.red,
        Status::Downloading | Status::Resolving => p.text,
        Status::Paused | Status::Queued => p.dim,
    }
}

fn pill_button(ui: &mut egui::Ui, p: &Pal, label: &str, primary: bool) -> egui::Response {
    let txt = mono(label, 12.5, if primary { p.bg.to_opaque() } else { p.text });
    let b = egui::Button::new(txt).rounding(Rounding::same(5.0));
    let b = if primary { b.fill(p.fill).stroke(Stroke::NONE) } else { b };
    let r = ui.add(b);
    if primary && r.hovered() {
        ui.painter().rect_stroke(r.rect.expand(1.5), Rounding::same(6.0), Stroke::new(1.0_f32, p.fill.gamma_multiply(0.6)));
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A text-only button (badges, collapse arrows) that brightens and underlines on hover.
fn text_button(ui: &mut egui::Ui, text: RichText, hover_color: Color32) -> egui::Response {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).map(|r| r.hovered()).unwrap_or(false);
    let t = if hovered { text.color(hover_color).underline() } else { text };
    ui.add(egui::Button::new(t).frame(false)).on_hover_cursor(CursorIcon::PointingHand)
}

enum Action {
    Pause(Vec<u64>),
    Resume(Vec<u64>),
    Restart(u64),
    Remove(Vec<u64>, String),
    Reveal(PathBuf),
    Toggle(String),
    ScanJob(u64),
    ScanPkg(PathBuf),
    ShowReport(ReportTarget),
    Open(PathBuf),
    Limit(u64, u64),
    PickFiles(u64),
    Move(u64, bool),
    Extract(PathBuf),
}

fn matches_filter(j: &Job, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Active => matches!(j.status, Status::Queued | Status::Resolving | Status::Downloading | Status::Seeding),
        Filter::Finished => j.status == Status::Done,
        Filter::Torrents => j.kind == Kind::Torrent,
        Filter::Media => j.kind == Kind::Media,
        Filter::Failed => matches!(j.status, Status::Failed(_)),
    }
}

/// Finds the installer to run inside a finished repack folder.
fn find_setup(dir: &std::path::Path) -> Option<PathBuf> {
    // Archives usually unpack into a sub-folder, so look one level down too.
    let mut all: Vec<PathBuf> = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() { if let Ok(rd) = std::fs::read_dir(&p) { all.extend(rd.flatten().map(|x| x.path())); } } else { all.push(p); }
    }
    let mut exes: Vec<PathBuf> = all.into_iter().filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false)).collect();
    exes.sort_by_key(|p| { let n = p.file_name().unwrap().to_string_lossy().to_lowercase(); if n == "setup.exe" { 0 } else if n.contains("setup") { 1 } else { 2 } });
    exes.into_iter().next()
}

// ---------------------------------------------------------------- the app

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let engine = self.engine.clone();
        let settings = engine.settings.lock().clone();
        let p = theme::pal(settings.theme, settings.opacity);
        self.sync_theme(ctx, frame, &p);
        if !self.window_ready {
            self.window_ready = true;
            use raw_window_handle::HasWindowHandle;
            if let Ok(h) = frame.window_handle() {
                if let raw_window_handle::RawWindowHandle::Win32(w) = h.as_raw() { crate::tray::set_hwnd(w.hwnd.get()); }
            }
            self.tray = crate::tray::create(engine.clone(), ctx.clone());
            if self.start_minimized {
                if self.tray.is_some() { crate::tray::hide(); } else { ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
            }
        }
        if let Some(t) = &self.tray {
            if self.last_tooltip.elapsed() > Duration::from_secs(1) {
                self.last_tooltip = Instant::now();
                let active = engine.snapshot().iter().filter(|j| j.status.is_active()).count();
                t.set_tooltip(&if active > 0 { format!("Osmium — {} · {active} active", fmt_speed(engine.total_speed())) } else { "Osmium — idle".into() });
            }
        }
        let to_tray = |close: bool| settings_tray(&settings, close) && crate::tray::available();
        if ctx.input(|i| i.viewport().close_requested()) && to_tray(true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            crate::tray::hide();
        }
        // keyboard shortcuts
        let typing = ctx.wants_keyboard_input();
        ctx.input_mut(|i| {
            use egui::{Key, Modifiers};
            if i.consume_key(Modifiers::COMMAND, Key::N) { self.add_open = true; }
            if i.consume_key(Modifiers::COMMAND, Key::Comma) { self.draft = settings.clone(); self.settings_open = true; }
            if i.consume_key(Modifiers::NONE, Key::F1) { self.guide_open = true; }
            if i.consume_key(Modifiers::COMMAND, Key::F) { ctx.memory_mut(|m| m.request_focus(self.search_id)); }
            if !typing && i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::P) { engine.pause_all(); }
            if !typing && i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::R) { engine.resume_all(); }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                if self.confirm_remove.is_some() { self.confirm_remove = None; }
                else if self.add_open { self.add_open = false; }
                else if self.settings_open { self.settings_open = false; }
                else if self.report.is_some() { self.report = None; }
                else if self.guide_open { self.guide_open = false; }
            }
        });
        if !typing {
            let pasted: Option<String> = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None }));
            if let Some(t) = pasted { if !extract_links(&t).is_empty() { self.open_add(t); } }
        }
        if std::mem::take(&mut *engine.pending_focus.lock()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if engine.pending_quit.swap(false, std::sync::atomic::Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if engine.open_report.swap(false, std::sync::atomic::Ordering::Relaxed) { self.report = Some(ReportTarget::Manual); }
        self.handle_drops(ctx);
        self.check_clipboard();
        let jobs = engine.snapshot();
        let mut actions: Vec<Action> = Vec::new();
        // Taskbar title shows progress while downloading.
        {
            let act: Vec<&Job> = jobs.iter().filter(|j| j.status.is_active()).collect();
            let title = if act.is_empty() { "Osmium".to_string() } else {
                let (d, t): (u64, u64) = act.iter().fold((0, 0), |a, j| (a.0 + j.downloaded, a.1 + j.total.unwrap_or(0)));
                let pct = if t > 0 { format!("{:.0}% · ", d as f64 * 100.0 / t as f64) } else { String::new() };
                format!("↓ {pct}{} — Osmium", fmt_speed(engine.total_speed()).if_empty("…"))
            };
            if title != self.last_title {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                self.last_title = title;
            }
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        // window background (translucent)
        let screen = ctx.screen_rect();
        let px = ctx.pixels_per_point();
        let shape_key = (maximized, (screen.width() * px) as i32, (screen.height() * px) as i32);
        if self.last_shape != Some(shape_key) {
            crate::tray::round_corners(shape_key.0, shape_key.1, shape_key.2);
            self.last_shape = Some(shape_key);
        }
        let bgp = ctx.layer_painter(egui::LayerId::background());
        let round = if maximized { 0.0 } else { 8.0 };
        bgp.rect(screen, Rounding::same(round), p.bg, Stroke::new(1.0_f32, p.line));

        // ---------------- title bar
        egui::TopBottomPanel::top("title").exact_height(62.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 16.0, right: 10.0, top: 8.0, bottom: 4.0 })).show(ctx, |ui| {
            let bar_rect = ui.max_rect();
            let drag = ui.interact(bar_rect, egui::Id::new("titledrag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) { ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag); }
            if drag.double_clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)); }
            ui.horizontal(|ui| {
                theme::logo(ui, &p, 1.0, p.text, true);
                ui.add_space(18.0);
                let hist: Vec<f32> = engine.speed_hist.lock().iter().cloned().collect();
                let w = (ui.available_width() - 470.0).clamp(120.0, 520.0);
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    theme::spectrum(ui, &p, &hist, w, 34.0, self.started.elapsed().as_secs_f64());
                });
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    let sp = engine.total_speed();
                    ui.label(mono(if sp > 1.0 { fmt_speed(sp) } else { "idle".into() }, 15.0, p.text));
                    let peak = hist.iter().cloned().fold(0.0f32, f32::max);
                    ui.label(mono(format!("peak {}", if peak > 1.0 { fmt_speed(peak as f64) } else { "—".into() }), 10.0, p.faint));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.add_space(2.0);
                    if theme::win_button(ui, &p, WinBtn::Close) {
                        if to_tray(true) { crate::tray::hide(); } else { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                    }
                    if theme::win_button(ui, &p, if maximized { WinBtn::Restore } else { WinBtn::Max }) { ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)); }
                    if theme::win_button(ui, &p, WinBtn::Min) {
                        if to_tray(false) { crate::tray::hide(); } else { ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
                    }
                    ui.add_space(10.0);
                    if theme::icon_button(ui, &p, Icon::Gear, "Settings") {
                        self.draft = engine.settings.lock().clone();
                        self.settings_open = true;
                    }
                    if theme::icon_button(ui, &p, Icon::Help, "Guide: how everything works") { self.guide_open = true; }
                    ui.add_space(6.0);
                    if theme::theme_toggle(ui, &p, settings.theme == Theme::Dark) {
                        let mut s = settings.clone();
                        s.theme = if s.theme == Theme::Dark { Theme::Light } else { Theme::Dark };
                        engine.apply_settings(s);
                    }
                });
            });
        });

        // ---------------- toolbar
        egui::TopBottomPanel::top("tools").exact_height(40.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 6.0))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                if pill_button(ui, &p, "+ add links", true).on_hover_text("Paste any links: host links, magnets, YouTube…").clicked() { self.open_add(String::new()); }
                if pill_button(ui, &p, "open .torrent", false).clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Torrent", &["torrent"]).pick_files() {
                        self.open_add(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"));
                    }
                }
                if pill_button(ui, &p, "scan a file", false).on_hover_text("Check any file or folder for malware").clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                        engine.scan_any(f);
                        self.report = Some(ReportTarget::Manual);
                    }
                }
                ui.label(mono("│", 13.0, p.line));
                if pill_button(ui, &p, "resume all", false).clicked() { engine.resume_all(); }
                if pill_button(ui, &p, "pause all", false).clicked() { engine.pause_all(); }
                if pill_button(ui, &p, "clear done", false).clicked() { engine.clear_finished(); }
                ui.label(mono("│", 13.0, p.line));
                let mut wd = *engine.when_done.lock();
                ui.label(mono("when done", 11.5, p.faint));
                egui::ComboBox::from_id_salt("whendone").selected_text(mono(wd.label(), 12.0, if wd == WhenDone::Nothing { p.dim } else { p.text })).width(120.0).show_ui(ui, |ui| {
                    for w in WhenDone::ALL { ui.selectable_value(&mut wd, w, mono(w.label(), 12.0, p.text)); }
                });
                *engine.when_done.lock() = wd;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.search).id(self.search_id).hint_text(mono("/ filter  ctrl+f", 12.5, p.faint)).desired_width(200.0).font(FontId::monospace(12.5)));
                });
            });
        });

        // ---------------- update banner
        let upd = engine.update_available.lock().clone();
        if let Some(a) = upd.filter(|_| !self.update_dismissed) {
            egui::TopBottomPanel::top("update").exact_height(30.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 4.0))).show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(mono(format!("■ osmium {} is available", a.tag), 12.0, p.green));
                    if self.updating {
                        ui.label(mono("downloading update…", 11.5, p.dim));
                    } else {
                        if pill_button(ui, &p, "install + restart", true).clicked() {
                            self.updating = true;
                            let e = engine.clone();
                            let a2 = a.clone();
                            engine.rt.spawn(async move {
                                if let Err(err) = crate::update::install(&e, &a2).await {
                                    *e.update_available.lock() = None;
                                    *e.rules_status.lock() = format!("update failed: {err:#}");
                                }
                            });
                        }
                        if pill_button(ui, &p, "later", false).clicked() { self.update_dismissed = true; }
                        if !a.notes.is_empty() { ui.label(mono("what's new", 11.0, p.faint)).on_hover_text(&a.notes); }
                    }
                });
            });
        }

        // ---------------- status line
        egui::TopBottomPanel::bottom("status").exact_height(26.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 4.0))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let active = jobs.iter().filter(|j| j.status.is_active()).count();
                let queued = jobs.iter().filter(|j| j.status == Status::Queued).count();
                let sep = |ui: &mut egui::Ui| { ui.label(mono("│", 11.0, p.line)); };
                ui.label(mono(format!("↓ {}", fmt_speed(engine.total_speed()).if_empty("0 B/s")), 11.5, p.text));
                sep(ui);
                ui.label(mono(format!("{active} active  {queued} queued"), 11.0, p.dim));
                sep(ui);
                ui.label(mono(format!("Σ {} this session", fmt_bytes(engine.session_bytes.load(std::sync::atomic::Ordering::Relaxed))), 11.0, p.dim));
                sep(ui);
                let alt = engine.alt_active();
                let lim = engine.effective_limit_kbps();
                let label = if alt { format!("◐ alt speed {}/s{}", fmt_bytes(settings.alt_limit_kbps * 1024), if !settings.alt_enabled { " (scheduled)" } else { "" }) }
                    else if lim > 0 { format!("○ limit {}/s", fmt_bytes(lim * 1024)) } else { "○ full speed".into() };
                if ui.add(egui::Button::new(mono(label, 11.0, if alt { p.text } else { p.dim })).frame(false))
                    .on_hover_text("click to switch alternate (slow) speed on/off — set it in settings").clicked() {
                    let mut s = settings.clone();
                    s.alt_enabled = !s.alt_enabled;
                    engine.apply_settings(s);
                }
                if let Some((t, at, ok)) = &self.toast {
                    if at.elapsed() < Duration::from_secs(6) {
                        sep(ui);
                        ui.label(mono(t, 11.0, if *ok { p.green } else { p.red }));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(mono(if settings.vt_api_key.is_empty() { "vt: off" } else { "vt: on" }, 11.0, if settings.vt_api_key.is_empty() { p.faint } else { p.green }));
                    sep(ui);
                    ui.label(mono(engine.ytdlp_status.lock().clone(), 11.0, p.faint));
                    sep(ui);
                    ui.label(mono(engine.bridge_status.lock().clone(), 11.0, p.faint));
                });
            });
        });

        // ---------------- sidebar
        egui::SidePanel::left("side").resizable(false).exact_width(196.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 16.0, right: 6.0, top: 10.0, bottom: 8.0 })).show(ctx, |ui| {
            theme::boxed(ui, &p, "library", |ui| {
                ui.set_width(ui.available_width());
                for (f, name) in [(Filter::All, "all"), (Filter::Active, "active"), (Filter::Finished, "finished"), (Filter::Torrents, "torrents"), (Filter::Media, "media"), (Filter::Failed, "failed")] {
                    let n = jobs.iter().filter(|j| matches_filter(j, f)).count();
                    let sel = self.filter == f;
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                    if sel || resp.hovered() { ui.painter().rect_filled(r, Rounding::same(4.0), if sel { p.track } else { p.card_hi }); }
                    let c = if sel { p.text } else { p.dim };
                    ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} {name}", if sel { "›" } else { " " }), FontId::monospace(12.5), c);
                    let nc = if f == Filter::Failed && n > 0 { p.red } else { p.faint };
                    ui.painter().text(r.right_center() - Vec2::new(8.0, 0.0), egui::Align2::RIGHT_CENTER, n.to_string(), FontId::monospace(12.0), nc);
                    if resp.clicked() { self.filter = f; }
                }
            });
            ui.add_space(14.0);
            theme::boxed(ui, &p, "safety", |ui| {
                ui.set_width(ui.available_width());
                let scanned: Vec<Verdict> = jobs.iter().filter_map(|j| j.scan.as_ref().map(|s| s.verdict)).chain(engine.pkg_scans.lock().values().map(|s| s.verdict)).collect();
                let bad = scanned.iter().filter(|v| **v >= Verdict::Caution).count();
                ui.label(mono(format!("{} checked", scanned.len()), 12.0, p.text));
                ui.label(mono(format!("{bad} need attention"), 12.0, if bad > 0 { p.red } else { p.dim }));
                ui.label(mono(if settings.vt_api_key.is_empty() { "virustotal: not set" } else { "virustotal: on" }, 11.0, p.faint));
            });
            ui.add_space(14.0);
            theme::boxed(ui, &p, "tips", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("copy links anywhere —\nosmium offers to grab\nthem.\n\ndrop a .torrent, a .txt\nof links, or any file\nto scan it.", 10.5, p.faint));
            });
        });

        // ---------------- list
        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(egui::Margin { left: 10.0, right: 16.0, top: 10.0, bottom: 6.0 })).show(ctx, |ui| {
            let q = self.search.to_lowercase();
            let filtered: Vec<&Job> = jobs.iter()
                .filter(|j| matches_filter(j, self.filter))
                .filter(|j| q.is_empty() || j.name.to_lowercase().contains(&q) || j.package.as_deref().unwrap_or("").to_lowercase().contains(&q))
                .collect();
            if filtered.is_empty() {
                empty_state(ui, &p, jobs.is_empty(), &mut self.add_open, &mut self.guide_open);
                return;
            }
            let mut groups: Vec<(Option<String>, Vec<&Job>)> = Vec::new();
            for j in filtered {
                match &j.package {
                    Some(pk) => match groups.iter_mut().find(|g| g.0.as_deref() == Some(pk)) {
                        Some(g) => g.1.push(j),
                        None => groups.push((Some(pk.clone()), vec![j])),
                    },
                    None => groups.push((None, vec![j])),
                }
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (pkg, items) in &groups {
                    match pkg {
                        Some(name) => {
                            let collapsed = self.collapsed.contains(name);
                            let scan = engine.pkg_scans.lock().get(&items[0].dir).cloned();
                            let scanning = engine.scanning_paths.lock().contains(&items[0].dir);
                            let ex = engine.extracting.lock().get(&items[0].dir).cloned();
                            let ex_err = engine.extract_errors.lock().get(&items[0].dir).cloned();
                            package_card(ui, &p, name, items, collapsed, scan.as_ref(), scanning, ex, ex_err, &mut actions);
                            if !collapsed {
                                ui.indent(name, |ui| { for j in items { job_row(ui, &p, j, &mut actions); } });
                            }
                            ui.add_space(6.0);
                        }
                        None => for j in items { job_row(ui, &p, j, &mut actions); },
                    }
                }
                ui.add_space(30.0);
            });
        });

        for a in actions {
            match a {
                Action::Pause(ids) => for id in ids { engine.pause(id) },
                Action::Resume(ids) => for id in ids { engine.resume_manual(id) },
                Action::Restart(id) => engine.restart(id),
                Action::Remove(ids, label) => { self.delete_files = false; self.confirm_remove = Some((ids, label)); }
                Action::Reveal(p) => reveal(&p),
                Action::Toggle(n) => { if !self.collapsed.remove(&n) { self.collapsed.insert(n); } }
                Action::ScanJob(id) => { engine.scan_job(id); self.report = Some(ReportTarget::Job(id)); }
                Action::ScanPkg(d) => { engine.scan_package(d.clone()); self.report = Some(ReportTarget::Package(d)); }
                Action::ShowReport(t) => self.report = Some(t),
                Action::Open(path) => open_file(&path),
                Action::Limit(id, kb) => engine.set_job_limit(id, kb),
                Action::PickFiles(id) => {
                    let n = engine.get(id).and_then(|j| j.torrent_files).map(|f| f.iter().map(|x| x.2).collect()).unwrap_or_default();
                    self.pick_files = Some((id, n));
                }
                Action::Move(id, top) => engine.move_job(id, top),
                Action::Extract(d) => engine.extract_package(d),
            }
        }

        self.add_window(ctx, &p);
        self.settings_window(ctx, &p);
        self.confirm_window(ctx, &p);
        self.report_window(ctx, &p);
        self.guide_window(ctx, &p);
        self.files_window(ctx, &p);

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
            painter.rect_filled(screen, Rounding::same(round), p.bg.to_opaque().gamma_multiply(0.92));
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, "drop .torrent / link list / any file to scan", FontId::monospace(18.0), p.text);
        }
        if !maximized { resize_edges(ctx); }
        ctx.request_repaint_after(Duration::from_millis(if engine.total_speed() > 0.0 { 120 } else { 400 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.save();
    }
}

fn settings_tray(s: &Settings, close: bool) -> bool {
    if close { s.close_to_tray } else { s.minimize_to_tray }
}

fn open_file(path: &std::path::Path) {
    #[cfg(windows)]
    { let _ = std::process::Command::new("explorer").arg(path).spawn(); }
    #[cfg(not(windows))]
    { let _ = std::process::Command::new("xdg-open").arg(path).spawn(); }
}

/// Borderless window: let the user resize from the edges.
fn resize_edges(ctx: &egui::Context) {
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.screen_rect();
    let m = 6.0;
    let (l, rt, t, b) = (pos.x < r.left() + m, pos.x > r.right() - m, pos.y < r.top() + m, pos.y > r.bottom() - m);
    use egui::ResizeDirection as D;
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => Some((D::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((D::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((D::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((D::SouthEast, CursorIcon::ResizeNwSe)),
        (true, ..) => Some((D::West, CursorIcon::ResizeHorizontal)),
        (_, true, ..) => Some((D::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((D::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((D::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((d, c)) = dir {
        ctx.set_cursor_icon(c);
        if ctx.input(|i| i.pointer.primary_pressed()) { ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d)); }
    }
}

trait IfEmpty { fn if_empty(self, d: &str) -> String; }
impl IfEmpty for String {
    fn if_empty(self, d: &str) -> String { if self.is_empty() { d.to_string() } else { self } }
}

fn empty_state(ui: &mut egui::Ui, p: &Pal, nothing: bool, add: &mut bool, guide: &mut bool) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.22);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 250.0) / 2.0);
            theme::logo_spaced(ui, p, 1.3);
        });
        ui.add_space(18.0);
        if nothing {
            ui.label(mono("nothing here yet", 14.0, p.dim));
            ui.add_space(14.0);
            for (n, t) in [("1", "copy or paste links — host links, magnets, youtube"), ("2", "give a batch a package name → one tidy folder"), ("3", "every finished download gets a safety check")] {
                ui.label(mono(format!("{n}  {t}"), 12.0, p.faint));
                ui.add_space(4.0);
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 250.0) / 2.0);
                if pill_button(ui, p, "+ add links", true).clicked() { *add = true; }
                if pill_button(ui, p, "how it works", false).clicked() { *guide = true; }
            });
        } else {
            ui.label(mono("no downloads match this view", 13.0, p.dim));
        }
    });
}

fn scan_badge(ui: &mut egui::Ui, p: &Pal, scan: Option<&ScanReport>, scanning: bool) -> bool {
    if scanning {
        let t = ui.input(|i| i.time);
        let dots = ".".repeat(((t * 3.0) as usize % 3) + 1);
        ui.label(mono(format!("scanning{dots:<3}"), 11.0, p.dim));
        return false;
    }
    let Some(s) = scan else { return false };
    let c = verdict_color(p, s.verdict);
    let r = text_button(ui, mono(format!("● {}", s.verdict.word().to_lowercase()), 11.0, c), c);
    r.on_hover_text(&s.headline).clicked()
}

#[allow(clippy::too_many_arguments)]
fn package_card(ui: &mut egui::Ui, p: &Pal, name: &str, items: &[&Job], collapsed: bool, scan: Option<&ScanReport>, scanning: bool, extracting: Option<String>, ex_err: Option<String>, actions: &mut Vec<Action>) {
    let done = items.iter().filter(|j| j.status == Status::Done).count();
    let failed = items.iter().filter(|j| matches!(j.status, Status::Failed(_))).count();
    let total: u64 = items.iter().filter_map(|j| j.total).sum();
    let got: u64 = items.iter().map(|j| j.downloaded).sum();
    let speed: f64 = items.iter().map(|j| j.speed).sum();
    let ids: Vec<u64> = items.iter().map(|j| j.id).collect();
    let dir = items[0].dir.clone();
    let complete = done == items.len();
    let pid = egui::Id::new(("pkg", name));
    let hov = ui.ctx().data(|d| d.get_temp::<Rect>(pid)).is_some_and(|r| ui.rect_contains_pointer(r));
    let card = egui::Frame::none().fill(p.card_hi).stroke(Stroke::new(1.0_f32, if hov { p.dim.gamma_multiply(0.6) } else { p.line })).rounding(Rounding::same(7.0)).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let arrow = if collapsed { "▸" } else { "▾" };
            if text_button(ui, mono(format!("{arrow} {name}"), 14.0, p.text).strong(), p.text).clicked() {
                actions.push(Action::Toggle(name.to_string()));
            }
            ui.label(mono(format!("{done}/{} files", items.len()), 11.5, p.dim));
            if failed > 0 { ui.label(mono(format!("{failed} failed"), 11.5, p.red)); }
            if scan_badge(ui, p, scan, scanning) { actions.push(Action::ShowReport(ReportTarget::Package(dir.clone()))); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, p, Icon::Close, "Remove package") { actions.push(Action::Remove(ids.clone(), format!("package “{name}” ({} files)", items.len()))); }
                if theme::icon_button(ui, p, Icon::Folder, "Open folder") { actions.push(Action::Reveal(dir.clone())); }
                if theme::icon_button(ui, p, Icon::Shield, "Safety check this package") { actions.push(Action::ScanPkg(dir.clone())); }
                if !complete {
                    if theme::icon_button(ui, p, Icon::Pause, "Pause package") { actions.push(Action::Pause(ids.clone())); }
                    if theme::icon_button(ui, p, Icon::Play, "Resume package") { actions.push(Action::Resume(ids.clone())); }
                }
            });
        });
        ui.horizontal(|ui| {
            let frac = if total > 0 { got as f32 / total as f32 } else { done as f32 / items.len() as f32 };
            theme::bar(ui, p, frac, (ui.available_width() - 330.0).max(120.0), 5.0, if complete { p.green } else { p.fill });
            ui.label(mono(format!("{:>5.1}%", frac * 100.0), 11.5, p.text));
            ui.label(mono(format!("{} / {}", fmt_bytes(got), fmt_bytes(total)), 11.5, p.dim));
            ui.label(mono(fmt_speed(speed), 11.5, p.text));
        });
        if complete {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(mono("■ complete — next:", 11.5, p.green));
                let setup = find_setup(&dir);
                let danger = scan.is_some_and(|s| s.verdict == Verdict::Danger);
                if let Some(e) = &extracting {
                    let t = ui.input(|i| i.time);
                    let pct = e.trim_start_matches("extracting ").trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0;
                    theme::bar(ui, p, pct.max(((t * 0.7).sin() as f32 * 0.02).abs()), 160.0, 4.0, p.fill);
                    ui.label(mono(e, 11.0, p.text));
                } else if setup.is_none() && crate::extract::find_archive(&dir).is_some() {
                    if ui.add(egui::Button::new(mono("extract", 11.0, p.text))).on_hover_text("unpack with 7-Zip").clicked() { actions.push(Action::Extract(dir.clone())); }
                }
                if let Some(e) = &ex_err { ui.label(mono(format!("extract failed: {e} ·"), 11.0, p.red)); }
                if let Some(s) = setup {
                    if danger {
                        ui.label(mono("installer blocked — failed the safety check", 11.0, p.red));
                    } else if ui.add(egui::Button::new(mono("run setup.exe", 11.0, p.text))).on_hover_text(s.display().to_string()).clicked() {
                        actions.push(Action::Open(s));
                    }
                }
                if let Some(sc) = scan { ui.label(mono(&sc.headline, 11.0, verdict_color(p, sc.verdict))); }
            });
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(pid, card.response.rect));
    ui.add_space(4.0);
}

fn job_row(ui: &mut egui::Ui, p: &Pal, j: &Job, actions: &mut Vec<Action>) {
    // Register the row's click area first (using last frame's size) so the buttons drawn
    // on top of it keep priority; the row itself only gets right-click and double-click.
    let rid = egui::Id::new(("row", j.id));
    let prev: Option<Rect> = ui.ctx().data(|d| d.get_temp(rid));
    let row_hit = prev.map(|r| ui.interact(r, rid, Sense::click()));
    let row_hover = prev.is_some_and(|r| ui.rect_contains_pointer(r));
    let frame_resp = egui::Frame::none()
        .fill(if row_hover { p.card_hi } else { p.card })
        .stroke(Stroke::new(1.0_f32, if row_hover { p.dim.gamma_multiply(0.55) } else { p.line.gamma_multiply(0.7) })).rounding(Rounding::same(6.0)).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            kind_tag(ui, p, j.kind);
            let w = (ui.available_width() - 240.0).max(80.0);
            ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(mono(&j.name, 13.0, p.text)).truncate()).on_hover_text(&j.source);
                if scan_badge(ui, p, j.scan.as_ref(), j.scanning) { actions.push(Action::ShowReport(ReportTarget::Job(j.id))); }
                if j.limit_kbps > 0 { ui.label(mono(format!("≤ {}/s", fmt_bytes(j.limit_kbps * 1024)), 10.5, p.faint)).on_hover_text("per-download limit — right-click to change"); }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, p, Icon::Close, "Remove") { actions.push(Action::Remove(vec![j.id], format!("“{}”", j.name))); }
                if theme::icon_button(ui, p, Icon::Folder, "Show in folder") {
                    let o = j.output_path();
                    actions.push(Action::Reveal(if o.exists() { o } else { j.dir.clone() }));
                }
                if j.status == Status::Done && theme::icon_button(ui, p, Icon::Shield, "Safety check") { actions.push(Action::ScanJob(j.id)); }
                if j.torrent_files.is_some() && !j.files_confirmed && j.status == Status::Paused
                    && ui.add(egui::Button::new(mono("choose files", 11.5, p.bg.to_opaque())).fill(p.fill)).clicked() {
                    actions.push(Action::PickFiles(j.id));
                }
                match &j.status {
                    Status::Queued | Status::Resolving | Status::Downloading | Status::Seeding => {
                        if theme::icon_button(ui, p, Icon::Pause, "Pause") { actions.push(Action::Pause(vec![j.id])); }
                    }
                    Status::Paused => { if theme::icon_button(ui, p, Icon::Play, "Resume") { actions.push(Action::Resume(vec![j.id])); } }
                    Status::Failed(_) => { if theme::icon_button(ui, p, Icon::Retry, "Retry (keeps what's downloaded)") { actions.push(Action::Resume(vec![j.id])); } }
                    Status::Done => { if j.kind != Kind::Torrent && theme::icon_button(ui, p, Icon::Retry, "Download again") { actions.push(Action::Restart(j.id)); } }
                }
            });
        });
        ui.horizontal(|ui| {
            let frac = j.progress();
            let color = match j.status { Status::Done => p.green, Status::Failed(_) => p.red, Status::Paused | Status::Queued => p.dim, _ => p.fill };
            let bw = (ui.available_width() - 520.0).clamp(140.0, 420.0);
            if j.segs.is_empty() || j.status != Status::Downloading {
                ui.vertical(|ui| { ui.add_space(6.0); theme::bar(ui, p, frac, bw, 5.0, color); });
            } else {
                ui.vertical(|ui| { ui.add_space(4.0); theme::segmap(ui, p, &j.segs, frac, bw, 8.0, color); }).response.on_hover_text("connection map: each block is one connection");
            }
            let pct = if j.total.is_some() || j.status == Status::Done { format!("{:>5.1}%", frac * 100.0) } else { "  ··· ".into() };
            ui.add_sized([52.0, 18.0], egui::Label::new(mono(pct, 11.5, p.text)));
            let size = match j.total {
                Some(t) if j.status != Status::Done => format!("{} / {}", fmt_bytes(j.downloaded), fmt_bytes(t)),
                Some(t) => fmt_bytes(t),
                None if j.downloaded > 0 => fmt_bytes(j.downloaded),
                None => "—".into(),
            };
            ui.add_sized([150.0, 18.0], egui::Label::new(mono(size, 11.5, p.dim)));
            ui.add_sized([86.0, 18.0], egui::Label::new(mono(fmt_speed(j.speed), 11.5, p.text)));
            ui.add_sized([56.0, 18.0], egui::Label::new(mono(fmt_eta(j.eta_secs()), 11.5, p.faint)));
            if j.hist.len() > 2 && j.status.is_active() { theme::sparkline(ui, p, &j.hist, 60.0, 16.0); }
            let mut st = match &j.status { Status::Failed(_) => "failed".to_string(), s => s.label().to_lowercase() };
            if !j.detail.is_empty() { st = format!("{st} · {}", j.detail); }
            ui.add(egui::Label::new(mono(st, 11.5, status_color(p, &j.status))).truncate());
        });
        if let Status::Failed(e) = &j.status {
            ui.label(mono(format!("  └ {e}"), 11.0, p.red));
            // Sites that need a human (captcha, app blocking): finish in the browser, the extension hands it back.
            let l = e.to_lowercase();
            if l.contains("browser") || l.contains("captcha") || l.contains("web page") {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if ui.add(egui::Button::new(mono("open in browser ↗", 11.0, p.bg.to_opaque())).fill(p.fill)).on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Opens the page in your browser. Do the check there and click download — with the Osmium extension installed, the file comes straight back here.").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(j.source.split("#osmium-").next().unwrap_or(&j.source)));
                    }
                });
            }
        }
        if let Some(s) = &j.scan {
            if s.verdict >= Verdict::Caution {
                ui.label(mono(format!("  └ {}", s.headline), 11.0, verdict_color(p, s.verdict)));
            }
        }
    }).response;
    ui.ctx().data_mut(|d| d.insert_temp(rid, frame_resp.rect));
    let Some(resp) = row_hit else { ui.add_space(4.0); return };
    if resp.double_clicked() && j.status == Status::Done { actions.push(Action::Open(j.output_path())); }
    resp.context_menu(|ui| {
        ui.label(mono("speed limit", 11.0, p.faint));
        ui.horizontal_wrapped(|ui| {
            for (kb, l) in [(0u64, "none"), (256, "256K"), (512, "512K"), (1024, "1M"), (2048, "2M"), (5120, "5M"), (10240, "10M")] {
                let sel = j.limit_kbps == kb;
                if ui.selectable_label(sel, mono(l, 11.5, p.text)).clicked() { actions.push(Action::Limit(j.id, kb)); ui.close_menu(); }
            }
        });
        ui.separator();
        if ui.button(mono("move to top of queue", 12.0, p.text)).clicked() { actions.push(Action::Move(j.id, true)); ui.close_menu(); }
        if ui.button(mono("move to bottom", 12.0, p.text)).clicked() { actions.push(Action::Move(j.id, false)); ui.close_menu(); }
        if ui.button(mono("copy link", 12.0, p.text)).clicked() { ui.ctx().copy_text(j.source.clone()); ui.close_menu(); }
        if j.status == Status::Done {
            if ui.button(mono("open file", 12.0, p.text)).clicked() { actions.push(Action::Open(j.output_path())); ui.close_menu(); }
            if ui.button(mono("safety check", 12.0, p.text)).clicked() { actions.push(Action::ScanJob(j.id)); ui.close_menu(); }
        }
    });
    ui.add_space(4.0);
}

fn window<'a>(title: &'a str, p: &Pal) -> egui::Window<'a> {
    let job = {
        let mut j = egui::text::LayoutJob::default();
        j.append("// ", 0.0, egui::TextFormat::simple(FontId::monospace(13.0), p.dim));
        j.append(title, 0.0, egui::TextFormat::simple(FontId::monospace(13.0), p.text));
        j
    };
    egui::Window::new(job).id(egui::Id::new(title))
        .collapsible(false)
        .frame(egui::Frame::window(&egui::Style::default()).fill(p.card_hi.to_opaque()).stroke(Stroke::new(1.0_f32, p.line)).rounding(Rounding::same(8.0)).inner_margin(egui::Margin::same(14.0)))
}

impl App {
    fn add_window(&mut self, ctx: &egui::Context, p: &Pal) {
        if !self.add_open { return; }
        let mut open = true;
        let mut close = false;
        window("add downloads", p).open(&mut open).default_width(700.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.label(mono("paste anything with links in it — one per line or a whole messy page.", 11.5, p.dim));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.add_text)
                    .desired_rows(9).desired_width(f32::INFINITY).font(FontId::monospace(12.0))
                    .hint_text(mono("https://fuckingfast.co/xxxx#Game.part01.rar\nhttps://fuckingfast.co/yyyy#Game.part02.rar\nmagnet:?xt=urn:btih:…\nhttps://youtu.be/…", 12.0, p.faint)));
            });
            let links = extract_links(&self.add_text);
            let kinds: Vec<Option<Kind>> = links.iter().map(|l| classify(l, self.add_force_media)).collect();
            let c = |k: Kind| kinds.iter().filter(|x| **x == Some(k)).count();
            ui.horizontal(|ui| {
                ui.label(mono(format!("{} link{} found", links.len(), if links.len() == 1 { "" } else { "s" }), 12.0, p.text));
                for k in [Kind::Http, Kind::Torrent, Kind::Media, Kind::Ftp] {
                    if c(k) > 0 { kind_tag(ui, p, k); ui.label(mono(c(k).to_string(), 11.5, p.dim)); }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pill_button(ui, p, "clear", false).clicked() { self.add_text.clear(); }
                    if pill_button(ui, p, "paste", false).clicked() {
                        if let Some(t) = self.clip.as_mut().and_then(|c| c.get_text().ok()) {
                            if !self.add_text.is_empty() { self.add_text.push('\n'); }
                            self.add_text.push_str(&t);
                        }
                    }
                });
            });
            ui.add_space(6.0);
            let suggestion = suggest_package(&links);
            egui::Grid::new("addgrid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label(mono("package", 12.0, p.dim)).on_hover_text("All files go into one folder with this name. Perfect for multi-part repacks.");
                let hint = suggestion.clone().unwrap_or_else(|| "optional folder name".into());
                ui.add(egui::TextEdit::singleline(&mut self.add_package).hint_text(mono(hint, 12.0, p.faint)).desired_width(460.0).font(FontId::monospace(12.0)));
                ui.end_row();
                ui.label(mono("save to", 12.0, p.dim));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.add_dir).desired_width(380.0).font(FontId::monospace(12.0)));
                    if pill_button(ui, p, "browse", false).clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_directory(&self.add_dir).pick_folder() { self.add_dir = d.to_string_lossy().to_string(); }
                    }
                });
                ui.end_row();
                if c(Kind::Media) > 0 || self.add_force_media {
                    ui.label(mono("quality", 12.0, p.dim));
                    egui::ComboBox::from_id_salt("fmt").selected_text(mono(self.add_fmt.label(), 12.0, p.text)).width(220.0).show_ui(ui, |ui| {
                        for f in MediaFormat::ALL { ui.selectable_value(&mut self.add_fmt, f, f.label()); }
                    });
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.checkbox(&mut self.add_force_media, mono("treat every web link as a video page", 12.0, p.dim));
            ui.checkbox(&mut self.add_paused, mono("add paused", 12.0, p.dim));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can = !links.is_empty();
                let r = ui.add_enabled(can, egui::Button::new(mono(format!("download {}", links.len()), 12.5, p.bg.to_opaque())).fill(p.fill).rounding(Rounding::same(5.0)));
                if r.clicked() {
                    let pkg = if self.add_package.trim().is_empty() { suggestion.clone() } else { Some(self.add_package.trim().to_string()) };
                    let (n, rejected) = self.engine.add(AddRequest {
                        links: links.clone(), package: pkg, dir: Some(self.add_dir.clone().into()),
                        media_format: Some(self.add_fmt), force_media: self.add_force_media, paused: self.add_paused, ..Default::default()
                    });
                    let msg = if rejected.is_empty() { format!("added {n}") } else { format!("added {n}, skipped {}", rejected.len()) };
                    self.toast(msg, true);
                    self.add_text.clear();
                    close = true;
                }
                if pill_button(ui, p, "cancel", false).clicked() { close = true; }
            });
        });
        if !open || close { self.add_open = false; }
    }

    fn settings_window(&mut self, ctx: &egui::Context, p: &Pal) {
        if !self.settings_open { return; }
        let mut open = true;
        let mut save = false;
        let mut open_vt_guide = false;
        let engine = self.engine.clone();
        window("settings", p).open(&mut open).default_width(600.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            theme::logo_ruled(ui, p);
            ui.vertical_centered(|ui| ui.label(mono(format!("v{} · element 76 · the densest metal", env!("CARGO_PKG_VERSION")), 10.5, p.faint)));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() - 200.0).show(ui, |ui| {
            let d = &mut self.draft;
            let lab = |ui: &mut egui::Ui, t: &str| { ui.label(mono(t, 12.0, p.dim)); };
            theme::boxed(ui, p, "downloads", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("g1").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "save to");
                    ui.horizontal(|ui| {
                        let mut s = d.download_dir.to_string_lossy().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut s).desired_width(300.0).font(FontId::monospace(12.0))).changed() { d.download_dir = s.into(); }
                        if pill_button(ui, p, "browse", false).clicked() { if let Some(x) = rfd::FileDialog::new().pick_folder() { d.download_dir = x; } }
                    });
                    ui.end_row();
                    lab(ui, "at once"); ui.add(egui::DragValue::new(&mut d.max_active).range(1..=20)); ui.end_row();
                    lab(ui, "connections/file"); ui.add(egui::DragValue::new(&mut d.connections).range(1..=32)).on_hover_text("8–16 is usually fastest. Some hosts allow only 1–2."); ui.end_row();
                    lab(ui, "speed limit KB/s"); ui.add(egui::DragValue::new(&mut d.speed_limit_kbps).range(0..=10_000_000).speed(50)).on_hover_text("0 = unlimited"); ui.end_row();
                    lab(ui, "watch clipboard"); ui.checkbox(&mut d.clipboard_watch, ""); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "system", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("gsys").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "close button"); ui.checkbox(&mut d.close_to_tray, mono("hide to tray instead of quitting (windows)", 11.0, p.faint)); ui.end_row();
                    lab(ui, "minimize button"); ui.checkbox(&mut d.minimize_to_tray, mono("minimize to tray", 11.0, p.faint)); ui.end_row();
                    lab(ui, "startup"); ui.checkbox(&mut d.start_with_os, mono("start with windows (quietly, in the tray)", 11.0, p.faint)); ui.end_row();
                    lab(ui, "notifications"); ui.checkbox(&mut d.notifications, mono("tell me when downloads finish or fail", 11.0, p.faint)); ui.end_row();
                    lab(ui, "auto-retry"); ui.add(egui::DragValue::new(&mut d.auto_retry).range(0..=10).suffix(" times")).on_hover_text("Failed downloads try again by themselves, waiting a little longer each time"); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "file hosts", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("mega, gofile, mediafire, google drive, dropbox, onedrive, pixeldrain, fuckingfast, datanodes, krakenfiles, 1fichier, wetransfer, itch.io, sourceforge and more are built in.", 11.0, p.faint));
                lab(ui, "connections per site (site=number, one per line)");
                ui.add(egui::TextEdit::multiline(&mut d.host_limits).desired_rows(3).desired_width(f32::INFINITY).font(FontId::monospace(11.5)));
                egui::Grid::new("ghost").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "rules update url");
                    ui.add(egui::TextEdit::singleline(&mut d.rules_url).hint_text(mono("raw link to a hosts.json (optional)", 11.0, p.faint)).desired_width(360.0).font(FontId::monospace(11.5)));
                    ui.end_row();
                    lab(ui, "host rules");
                    ui.horizontal(|ui| {
                        ui.label(mono(engine.rules_status.lock().clone(), 11.0, p.dim));
                        if pill_button(ui, p, "reload / update", false).clicked() {
                            let e = engine.clone();
                            let url = d.rules_url.clone();
                            engine.rt.spawn(async move {
                                { let mut s = e.settings.lock(); s.rules_url = url; }
                                e.refresh_rules().await;
                            });
                        }
                        if pill_button(ui, p, "edit hosts.json", false).on_hover_text("Fix or add a site yourself — instructions are inside the file").clicked() { open_file(&data_dir().join("hosts.json")); }
                    });
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "torrents", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("gtor").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "choose files"); ui.checkbox(&mut d.torrent_pick_files, mono("ask which files to get when a torrent has several", 11.0, p.faint)); ui.end_row();
                    lab(ui, "seed until ratio"); ui.add(egui::DragValue::new(&mut d.seed_ratio).range(0.0..=20.0).speed(0.05).fixed_decimals(1)).on_hover_text("0 = seed forever (only when 'keep seeding' is on)"); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "windows integration · updates", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("gwin").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "explorer menu"); ui.checkbox(&mut d.explorer_menu, mono("add “Scan with Osmium” when you right-click a file", 11.0, p.faint)); ui.end_row();
                    lab(ui, "open links"); ui.checkbox(&mut d.default_handler, mono("open magnet links and .torrent files with Osmium", 11.0, p.faint)); ui.end_row();
                    lab(ui, "update from"); ui.add(egui::TextEdit::singleline(&mut d.update_repo).hint_text(mono("github owner/name", 11.0, p.faint)).desired_width(260.0).font(FontId::monospace(11.5))); ui.end_row();
                    lab(ui, "keep yt-dlp fresh"); ui.checkbox(&mut d.auto_update_tools, mono("update weekly so video sites keep working", 11.0, p.faint)); ui.end_row();
                    lab(ui, "portable mode");
                    ui.label(mono(if crate::engine::is_portable() { "on — settings live next to Osmium.exe" } else { "off — put an empty portable.txt next to Osmium.exe to turn on" }, 11.0, p.faint));
                    ui.end_row();
                });
                if pill_button(ui, p, "check for updates now", false).clicked() {
                    let e = engine.clone();
                    let repo = d.update_repo.clone();
                    engine.rt.spawn(async move {
                        { e.settings.lock().update_repo = repo; }
                        match crate::update::check(&e).await {
                            Ok(Some(a)) => *e.update_available.lock() = Some(a),
                            Ok(None) => *e.rules_status.lock() = "osmium is up to date".into(),
                            Err(err) => *e.rules_status.lock() = format!("update check failed: {err:#}"),
                        }
                        e.request_repaint();
                    });
                }
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "alternate speed (turtle mode)", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("a second, lower limit — switch it from the status bar, or schedule it for when you game or work.", 11.0, p.faint));
                egui::Grid::new("galt").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "alt limit KB/s"); ui.add(egui::DragValue::new(&mut d.alt_limit_kbps).range(16..=10_000_000).speed(50)); ui.end_row();
                    lab(ui, "on now"); ui.checkbox(&mut d.alt_enabled, ""); ui.end_row();
                    lab(ui, "schedule");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut d.alt_scheduled, mono("every day from", 11.0, p.faint));
                        ui.add(egui::DragValue::new(&mut d.alt_from_hour).range(0..=23).suffix(":00"));
                        ui.label(mono("to", 11.0, p.faint));
                        ui.add(egui::DragValue::new(&mut d.alt_to_hour).range(0..=23).suffix(":00"));
                    });
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "repacks · extraction", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("gex").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "auto-extract"); ui.checkbox(&mut d.auto_extract, mono("unpack .rar/.7z parts when a package finishes", 11.0, p.faint)); ui.end_row();
                    lab(ui, "clean up"); ui.checkbox(&mut d.delete_archives_after_extract, mono("delete the archive parts after a good extract", 11.0, p.faint)); ui.end_row();
                    lab(ui, "7-zip");
                    match crate::extract::find_7z(&engine) {
                        Some(x) => ui.label(mono(format!("found · {}", x.display()), 11.0, p.green)),
                        None => ui.hyperlink_to(mono("not found — get 7-zip ↗", 11.0, p.red), "https://www.7-zip.org/"),
                    };
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "look", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("g2").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "theme");
                    if theme::theme_toggle(ui, p, d.theme == Theme::Dark) { d.theme = if d.theme == Theme::Dark { Theme::Light } else { Theme::Dark }; }
                    ui.end_row();
                    lab(ui, "opacity"); ui.add(egui::Slider::new(&mut d.opacity, 0.45..=1.0).show_value(true)); ui.end_row();
                    lab(ui, "frosted glass"); ui.checkbox(&mut d.frosted, mono("blur the desktop behind (Windows 10/11)", 11.0, p.faint)); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "safety · virustotal", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("a free key lets osmium ask 70+ antivirus engines about each file.", 11.0, p.faint));
                ui.horizontal(|ui| {
                    ui.hyperlink_to(mono("get a free key ↗", 11.0, p.text), "https://www.virustotal.com/gui/join-us");
                    ui.label(mono("→ sign up → profile → API key", 11.0, p.faint));
                    if text_button(ui, mono("step-by-step guide", 11.0, p.dim), p.text).clicked() { open_vt_guide = true; }
                });
                egui::Grid::new("g3").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "api key"); ui.add(egui::TextEdit::singleline(&mut d.vt_api_key).password(true).desired_width(360.0).font(FontId::monospace(12.0))); ui.end_row();
                    lab(ui, "auto-check"); ui.checkbox(&mut d.auto_scan, mono("scan every finished download", 11.0, p.faint)); ui.end_row();
                    lab(ui, "upload unknown"); ui.checkbox(&mut d.vt_upload, mono("send files VirusTotal hasn't seen (they become public to researchers)", 11.0, p.faint)); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "torrents · media · browser", |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("g4").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    lab(ui, "keep seeding"); ui.checkbox(&mut d.seed_after_download, mono("share finished torrents back", 11.0, p.faint)); ui.end_row();
                    lab(ui, "torrent port"); ui.add(egui::DragValue::new(&mut d.torrent_listen_port).range(1024..=65535)); ui.end_row();
                    lab(ui, "video quality");
                    egui::ComboBox::from_id_salt("deffmt").selected_text(mono(d.default_media_format.label(), 12.0, p.text)).show_ui(ui, |ui| {
                        for f in MediaFormat::ALL { ui.selectable_value(&mut d.default_media_format, f, f.label()); }
                    });
                    ui.end_row();
                    lab(ui, "bridge port"); ui.add(egui::DragValue::new(&mut d.bridge_port).range(1024..=65535)).on_hover_text("Must match the browser extension. Restart after changing."); ui.end_row();
                });
                ui.horizontal(|ui| {
                    ui.label(mono(engine.ytdlp_status.lock().clone(), 11.0, p.dim));
                    if pill_button(ui, p, "install / update yt-dlp", false).clicked() {
                        *engine.ytdlp_status.lock() = "downloading yt-dlp…".into();
                        let e = engine.clone();
                        engine.rt.spawn(async move {
                            let s = match crate::media::install_ytdlp(&e).await {
                                Ok(()) => crate::media::status_line(&e).await,
                                Err(err) => format!("yt-dlp install failed: {err:#}"),
                            };
                            *e.ytdlp_status.lock() = s;
                            e.request_repaint();
                        });
                    }
                    if pill_button(ui, p, "data folder", false).clicked() { reveal(&data_dir()); }
                });
            });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(mono("save", 12.5, p.bg.to_opaque())).fill(p.fill)).clicked() { save = true; }
                if pill_button(ui, p, "cancel", false).clicked() { self.settings_open = false; }
            });
        });
        if open_vt_guide { self.guide_open = true; self.guide_tab = GuideTab::VirusTotal; }
        if save {
            engine.apply_settings(self.draft.clone());
            self.settings_open = false;
            self.toast("settings saved", true);
        }
        if !open { self.settings_open = false; }
    }

    fn confirm_window(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some((ids, label)) = self.confirm_remove.clone() else { return };
        let mut done = false;
        window("remove", p).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.label(mono(format!("remove {label} from the list?"), 12.5, p.text));
            ui.checkbox(&mut self.delete_files, mono("also delete the files from disk", 12.0, p.dim));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let txt = if self.delete_files { "remove + delete files" } else { "remove" };
                if ui.add(egui::Button::new(mono(txt, 12.0, Color32::WHITE)).fill(p.red)).clicked() {
                    for id in &ids { self.engine.remove(*id, self.delete_files); }
                    done = true;
                }
                if pill_button(ui, p, "cancel", false).clicked() { done = true; }
            });
        });
        if done { self.confirm_remove = None; }
    }

    fn report_window(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some(target) = self.report.clone() else { return };
        let engine = self.engine.clone();
        let (report, scanning, rescan): (Option<ScanReport>, bool, Option<Action>) = match &target {
            ReportTarget::Job(id) => {
                let j = engine.get(*id);
                (j.as_ref().and_then(|j| j.scan.clone()), j.as_ref().is_some_and(|j| j.scanning), Some(Action::ScanJob(*id)))
            }
            ReportTarget::Package(d) => {
                let r = engine.pkg_scans.lock().get(d).cloned();
                let busy = engine.scanning_paths.lock().contains(d);
                (r, busy, Some(Action::ScanPkg(d.clone())))
            }
            ReportTarget::Manual => {
                let r = engine.manual_scan.lock().clone();
                let busy = r.is_none() && !engine.scanning_paths.lock().is_empty();
                (r, busy, None)
            }
        };
        let mut open = true;
        let mut again = false;
        window("safety report", p).open(&mut open).default_width(660.0).default_height(520.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            if scanning || report.is_none() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| { ui.add_space((ui.available_width() - 110.0) / 2.0); theme::logo_cursor(ui, p, 20.0); });
                    ui.add_space(8.0);
                    let t = ui.input(|i| i.time);
                    let hist: Vec<f32> = (0..48).map(|i| ((t * 3.0 + i as f64 * 0.4).sin() as f32 + 1.2) * 1e6).collect();
                    theme::spectrum(ui, p, &hist, 300.0, 40.0, t);
                    ui.add_space(10.0);
                    ui.label(mono(if scanning { "inspecting files…" } else { "no report yet" }, 13.0, p.dim));
                    ui.label(mono("hashing · checking installer type · looking for red flags · asking virustotal", 10.5, p.faint));
                });
                ui.add_space(20.0);
                return;
            }
            let r = report.as_ref().unwrap();
            let vc = verdict_color(p, r.verdict);
            ui.horizontal(|ui| {
                egui::Frame::none().stroke(Stroke::new(1.0_f32, vc)).rounding(Rounding::same(4.0)).inner_margin(egui::Margin::symmetric(8.0, 2.0)).show(ui, |ui| {
                    ui.label(mono(r.verdict.word(), 15.0, vc).strong());
                });
                ui.label(mono(r.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), 12.0, p.dim));
            });
            ui.add_space(6.0);
            ui.label(mono(&r.headline, 13.0, p.text));
            ui.add_space(4.0);
            for (l, n) in &r.notes {
                let (m, c) = level_mark(p, *l);
                ui.label(mono(format!("{m} {n}"), 11.5, c));
            }
            ui.add_space(6.0);
            ui.separator();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for f in &r.files {
                    let fc = verdict_color(p, f.verdict);
                    ui.horizontal(|ui| {
                        ui.label(mono("●", 11.0, fc));
                        ui.add(egui::Label::new(mono(&f.name, 12.0, p.text)).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(mono(f.verdict.word().to_lowercase(), 11.0, fc));
                            ui.label(mono(format!("{} · {}", f.kind, fmt_bytes(f.size)), 11.0, p.faint));
                        });
                    });
                    for (l, n) in &f.notes {
                        let (m, c) = level_mark(p, *l);
                        ui.label(mono(format!("    {m} {n}"), 11.0, c));
                    }
                    match &f.vt {
                        Some(v) if v.found => {
                            ui.horizontal(|ui| {
                                ui.label(mono(format!("    vt {}/{}", v.malicious + v.suspicious, v.engines), 11.0, if v.malicious + v.suspicious == 0 { p.green } else { p.text }));
                                ui.hyperlink_to(mono("full report ↗", 11.0, p.dim), &v.link);
                            });
                        }
                        // No key (or unknown file): open the file's VirusTotal page in the browser by its hash.
                        _ if !f.sha256.is_empty() => {
                            ui.horizontal(|ui| {
                                ui.label(mono("   ", 11.0, p.dim));
                                ui.hyperlink_to(mono("check on virustotal ↗", 11.0, p.dim), format!("https://www.virustotal.com/gui/file/{}", f.sha256))
                                    .on_hover_text("Opens VirusTotal in your browser. If it has never seen this file, use its Upload button there.");
                            });
                        }
                        _ => {}
                    }
                    ui.add_space(4.0);
                }
            });
            ui.separator();
            ui.label(mono("how to read this: crack/hacktool labels are normal for repacks from the official site. trojan, stealer, miner or ransom labels are not — delete those files.", 10.5, p.faint));
            if !r.vt_used {
                ui.label(mono("no virustotal key? the “check on virustotal ↗” links open each file's scan in your browser — or add a free key in settings to have it done automatically.", 10.5, p.faint));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if rescan.is_some() && pill_button(ui, p, "scan again", false).clicked() { again = true; }
                if pill_button(ui, p, "open folder", false).clicked() { reveal(&r.path); }
            });
        });
        if again {
            match rescan {
                Some(Action::ScanJob(id)) => engine.scan_job(id),
                Some(Action::ScanPkg(d)) => engine.scan_package(d),
                _ => {}
            }
        }
        if !open { self.report = None; }
    }

    fn files_window(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some((id, mut wanted)) = self.pick_files.clone() else { return };
        let Some(job) = self.engine.get(id) else { self.pick_files = None; return };
        let files = job.torrent_files.clone().unwrap_or_default();
        let mut open = true;
        let mut start = false;
        window("choose files", p).open(&mut open).default_width(640.0).default_height(460.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.label(mono(&job.name, 13.0, p.text));
            ui.label(mono("untick anything you don't need (extra languages, bonus videos, other platforms).", 11.0, p.faint));
            ui.horizontal(|ui| {
                if pill_button(ui, p, "all", false).clicked() { for (w, f) in wanted.iter_mut().zip(&files) { *w = !f.0.starts_with(".pad/"); } }
                if pill_button(ui, p, "none", false).clicked() { wanted.iter_mut().for_each(|w| *w = false); }
                if pill_button(ui, p, "skip optional", false).on_hover_text("Untick files named optional/bonus/selective").clicked() {
                    for (w, f) in wanted.iter_mut().zip(&files) {
                        let n = f.0.to_ascii_lowercase();
                        if n.contains("optional") || n.contains("bonus") || n.contains("selective") { *w = false; }
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for (i, f) in files.iter().enumerate() {
                    if f.0.starts_with(".pad/") { continue; }
                    ui.horizontal(|ui| {
                        if let Some(w) = wanted.get_mut(i) { ui.checkbox(w, ""); }
                        ui.add(egui::Label::new(mono(&f.0, 11.5, p.text)).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(mono(fmt_bytes(f.1), 11.0, p.faint)));
                    });
                }
            });
            ui.separator();
            let sel: u64 = files.iter().zip(&wanted).filter(|(_, w)| **w).map(|(f, _)| f.1).sum();
            let n = files.iter().zip(&wanted).filter(|(f, w)| **w && !f.0.starts_with(".pad/")).count();
            let real = files.iter().filter(|f| !f.0.starts_with(".pad/")).count();
            ui.horizontal(|ui| {
                ui.label(mono(format!("{n} of {real} files · {}", fmt_bytes(sel)), 12.0, p.dim));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(n > 0, egui::Button::new(mono("download selected", 12.5, p.bg.to_opaque())).fill(p.fill)).clicked() { start = true; }
                });
            });
        });
        if start {
            self.engine.confirm_files(id, wanted);
            self.pick_files = None;
        } else if !open {
            self.pick_files = None;
        } else {
            self.pick_files = Some((id, wanted));
        }
    }

    fn guide_window(&mut self, ctx: &egui::Context, p: &Pal) {
        if !self.guide_open { return; }
        let mut open = true;
        window("guide", p).open(&mut open).default_width(640.0).default_height(470.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            theme::logo_prompt(ui, p, "--help");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (t, n) in [(GuideTab::Start, "start"), (GuideTab::Repacks, "repacks"), (GuideTab::Hosts, "hosts"), (GuideTab::Torrents, "torrents"), (GuideTab::Videos, "videos"), (GuideTab::Safety, "safety"), (GuideTab::VirusTotal, "virustotal"), (GuideTab::Help, "help")] {
                    let sel = self.guide_tab == t;
                    if ui.add(egui::Button::new(mono(n, 12.0, if sel { p.bg.to_opaque() } else { p.dim })).fill(if sel { p.fill } else { Color32::TRANSPARENT })).clicked() { self.guide_tab = t; }
                }
            });
            ui.add_space(8.0);
            let body: &[(&str, &str)] = match self.guide_tab {
                GuideTab::Start => &[
                    ("welcome", "osmium downloads anything: normal links, file-host links, torrents and videos — and checks each file for malware when it's done."),
                    ("1 · add", "press “+ add links” (or just copy links — osmium notices) and press download."),
                    ("2 · watch", "the bar shows each connection as a block. more blocks = faster."),
                    ("3 · finish", "a ● safe / caution / danger badge appears when the check is done. click it for details."),
                    ("light/dark", "the sun/moon switch at the top flips the colours."),
                ],
                GuideTab::Repacks => &[
                    ("what's a repack", "a game squeezed into smaller files. you download all the parts, then run its installer."),
                    ("download", "on the repack page copy every link for one mirror (e.g. all fuckingfast links) and paste them into “add links”. osmium fills in the package name, so everything lands in one folder."),
                    ("verify", "fitgirl repacks include an MD5 folder. osmium checks every file against it automatically — “checksums match” means nothing is broken."),
                    ("install", "if the parts are .rar, open part1 with 7-zip or winrar and extract. then run setup.exe — the “run setup.exe” button appears when it's safe."),
                    ("only official sites", "fake repack sites spread malware. fitgirl's only site is fitgirl-repacks.site."),
                ],
                GuideTab::Hosts => &[
                    ("built in", "mega (files + folders) · gofile · mediafire · google drive · dropbox · onedrive · pixeldrain · fuckingfast · datanodes · buzzheavier · krakenfiles · 1fichier · wetransfer · itch.io · sourceforge · send.cm and other “free download” style hosts."),
                    ("folders", "paste a folder link (mega, gofile, mediafire, drive, pixeldrain list) and every file becomes its own download in one package."),
                    ("itch.io", "paste the game's page. free and pay-what-you-want games download directly; files for your system are picked automatically. paid games: buy first, then use the extension on your download page."),
                    ("any other site", "osmium tries the page's redirect, its free-download button, or the one download link it can find. if that fails, click download in your browser — the extension hands it over."),
                    ("limits", "free hosts often allow only 1–2 connections or make you wait between files. osmium respects that (settings → file hosts)."),
                    ("fix it yourself", "settings → edit hosts.json: a tiny recipe can fix a host that changed, without a new version."),
                ],
                GuideTab::Torrents => &[
                    ("magnet / .torrent", "both work. paste a magnet link or drop a .torrent file on the window."),
                    ("peers", "you download pieces from other people. more peers = faster. 0 peers means nobody is sharing right now — leave it running."),
                    ("seeding", "sharing back after you finish. turn on “keep seeding” in settings to help others; it stops at the ratio you pick."),
                    ("choose files", "for torrents with many files a “choose files” button appears — untick optional languages or bonus content to save space."),
                    ("ports", "if torrents are slow, allow osmium through your firewall when windows asks."),
                ],
                GuideTab::Videos => &[
                    ("any site", "paste a youtube (or 1000+ other sites) link. osmium uses yt-dlp, which installs itself."),
                    ("quality", "choose 4K/1080p/720p or mp3 in the add window. for 1080p+ and mp3 you need ffmpeg (included in the windows download)."),
                    ("playlists", "paste a playlist link to get every video."),
                    ("browser", "the extension adds “download this page's video”."),
                ],
                GuideTab::Safety => &[
                    ("the badge", "safe/looks ok = fine. caution = read the note. danger = don't run it, delete it."),
                    ("virustotal", "add a free key in settings and every program is checked by 70+ antivirus engines."),
                    ("false alarms", "cracks are often flagged as “hacktool”, “crack” or “riskware”. that's expected for repacks from the official site."),
                    ("real alarms", "“trojan”, “stealer”, “miner”, “ransom” labels, programs pretending to be videos (movie.mp4.exe), or scripts that switch off defender: delete them."),
                    ("scan anything", "drag any file onto the window or use “scan a file”."),
                ],
                GuideTab::VirusTotal => &[
                    ("what it does", "virustotal checks a file with 70+ antivirus programs at once. osmium can ask it automatically after every download — it's free, you just need your own key."),
                    ("no key? still works", "every file in a safety report has a “check on virustotal ↗” link. it opens that file's results in your browser using only its fingerprint (hash) — nothing is uploaded."),
                    ("1 · make an account", "go to virustotal.com → “sign up” (top right). use any email, confirm it, sign in."),
                    ("2 · copy your key", "click your profile picture (top right) → “API key”. press the copy button next to the long code."),
                    ("3 · paste it in osmium", "settings (gear icon) → “safety · virustotal” → paste into “api key” → save. the status bar now says “vt: on”."),
                    ("limits", "free keys allow 4 checks a minute and about 500 a day — plenty for normal use. osmium waits automatically, so you never hit the limit."),
                    ("privacy", "with a key, osmium only sends fingerprints (hashes) of programs, not the files. “upload unknown” in settings is off by default — turn it on only if you're fine with unknown files becoming visible to security researchers."),
                    ("keep it private", "your key is like a password for your virustotal account: don't share it or post screenshots of it."),
                ],
                GuideTab::Help => &[
                    ("failed: web page", "the link opened a page, not a file. the host may be unsupported — use the browser extension on that page."),
                    ("failed: HTTP 403/429", "the host is limiting you. wait a minute and retry, or lower connections per file to 1–2."),
                    ("slow", "raise connections per file (8–16) or download fewer things at once."),
                    ("resume", "pausing, closing or a crash never loses progress — press play or retry."),
                    ("browser extension", "chrome/edge → extensions → developer mode → load unpacked → pick the browser-extension folder."),
                    ("shortcuts", "ctrl+v paste links · ctrl+n add · ctrl+f filter · ctrl+, settings · ctrl+shift+p pause all · ctrl+shift+r resume all · f1 guide · esc close · double-click a finished file to open it · right-click a download for speed limit / queue order."),
                ],
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (h, t) in body {
                    ui.label(mono(format!("┌ {h}"), 12.5, p.text));
                    ui.label(mono(format!("│ {t}"), 11.5, p.dim));
                    ui.add_space(8.0);
                }
            });
        });
        if !open { self.guide_open = false; }
    }
}

#[allow(dead_code)]
fn _unused(_: Pos2, _: Rect) {}
