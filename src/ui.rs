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
enum GuideTab { Start, Multipart, Hosts, Torrents, Videos, Safety, VirusTotal, Help }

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
    clip: Option<crate::plat::Clip>,
    last_clip: String,
    last_clip_check: Instant,
    confirm_remove: Option<(Vec<u64>, String)>,
    delete_files: bool,
    /// Rows picked for a group action (click, ctrl/shift-click, or drag across rows).
    selected: std::collections::HashSet<u64>,
    /// Where a drag-select started (screen y) and which row was last clicked (for shift-click ranges).
    drag_from: Option<f32>,
    last_clicked: Option<u64>,
    /// Rows on screen, top to bottom, from the last frame.
    order: Vec<u64>,
    collapsed: HashSet<String>,
    toast: Option<(String, Instant, bool)>,
    report: Option<ReportTarget>,
    guide_open: bool,
    guide_tab: GuideTab,
    applied: Option<String>,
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
    last_shape: Option<(bool, i32, i32, u32)>,
    font_applied: String,
    cleanup_remember: bool,
    settings_ask_save: bool,
    ad_offset: usize,
    add_skip_known: bool,
    history_open: bool,
    history_search: String,
    setup_step: usize,
    settings_close_requested: bool,
    zoom_applied: f32,
    /// Phone state: on-screen keyboard shown, and the last background-notification text sent.
    keyboard_shown: bool,
    phone_search: bool,
    insets: (f32, f32),
    insets_check: Instant,
    busy_note: String,
    busy_check: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>, start_minimized: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        *engine.repaint.lock() = Some(Box::new(move || ctx.request_repaint()));
        let font = engine.settings.lock().font.clone();
        theme::install_fonts(&cc.egui_ctx, &font);
        let mut clip = crate::plat::Clip::new();
        // Phones announce every clipboard read, so Osmium only reads it when you press paste there.
        let last_clip = if crate::plat::ANDROID { String::new() } else { clip.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default() };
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
            selected: Default::default(),
            drag_from: None,
            last_clicked: None,
            order: Vec::new(),
            collapsed: HashSet::new(),
            toast: None,
            report: None,
            guide_open: false,
            guide_tab: GuideTab::Start,
            add_skip_known: true,
            history_open: false,
            history_search: String::new(),
            setup_step: 0,
            ad_offset: 0,
            settings_ask_save: false,
            settings_close_requested: false,
            cleanup_remember: false,
            font_applied: font.clone(),
            zoom_applied: 1.0,
            keyboard_shown: false,
            phone_search: false,
            insets: (0.0, 0.0),
            insets_check: Instant::now() - Duration::from_secs(5),
            busy_note: String::new(),
            busy_check: Instant::now(),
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
            // Start in the folder you used last time (falls back to the default download folder).
            let st = self.engine.settings.lock().clone();
            self.add_dir = st.recent_dirs.first().filter(|d| std::path::Path::new(d).exists()).cloned()
                .unwrap_or_else(|| st.download_dir.to_string_lossy().to_string());
            self.add_text = text;
        } else if !text.is_empty() {
            if !self.add_text.is_empty() && !self.add_text.ends_with('\n') { self.add_text.push('\n'); }
            self.add_text.push_str(&text);
        }
        self.add_open = true;
    }

    /// Escape (or the phone's back button): closes whatever is on top. False when nothing was open.
    fn close_top(&mut self) -> bool {
        if !self.engine.settings.lock().setup_done {
            // Back on the welcome screen skips it (everything can still be changed in settings).
            let mut st = self.engine.settings.lock().clone();
            st.setup_done = true;
            self.engine.apply_settings(st);
            return true;
        }
        if self.confirm_remove.is_some() { self.confirm_remove = None; }
        else if self.pick_files.is_some() { self.pick_files = None; }
        else if !self.selected.is_empty() && !self.add_open && !self.settings_open && self.report.is_none() && !self.guide_open { self.selected.clear(); }
        else if self.add_open { self.add_open = false; }
        else if self.settings_open { self.settings_close_requested = true; }
        else if self.report.is_some() { self.report = None; }
        else if self.history_open { self.history_open = false; }
        else if self.guide_open { self.guide_open = false; }
        else { return false; }
        true
    }

    /// Phone-only chores, once a frame: back button, keyboard, shared links, background notification.
    fn phone_frame(&mut self, ctx: &egui::Context) {
        if !crate::plat::ANDROID { return; }
        // Keep clear of the status bar and the navigation bar.
        if self.insets_check.elapsed() > Duration::from_millis(800) {
            self.insets_check = Instant::now();
            let ppp = ctx.pixels_per_point();
            let (t, b) = crate::plat::insets();
            self.insets = (t / ppp, b / ppp);
        }
        let (top, bottom) = self.insets;
        if top > 0.0 { egui::TopBottomPanel::top("inset_top").exact_height(top).frame(egui::Frame::none()).show_separator_line(false).show(ctx, |_| {}); }
        if bottom > 0.0 { egui::TopBottomPanel::bottom("inset_bottom").exact_height(bottom).frame(egui::Frame::none()).show_separator_line(false).show(ctx, |_| {}); }
        if crate::plat::take_back() && !self.close_top() { crate::plat::to_background(); }
        if let Some(t) = crate::plat::take_shared() {
            log::info!("shared with osmium: {} characters", t.len());
            // Someone who shares a link wants it now: skip the welcome if it's still up.
            if !self.engine.settings.lock().setup_done {
                let mut st = self.engine.settings.lock().clone();
                st.setup_done = true;
                self.engine.apply_settings(st);
            }
            if extract_links(&t).is_empty() { self.toast("nothing to download in what was shared", false); } else { self.open_add(t); }
        }
        let wants = ctx.wants_keyboard_input();
        if wants != self.keyboard_shown { self.keyboard_shown = wants; crate::plat::show_keyboard(wants); }
        if self.busy_check.elapsed() > Duration::from_secs(2) {
            self.busy_check = Instant::now();
            let note = busy_note(&self.engine);
            // Start the background service when downloads begin; it then keeps itself up to date and stops on its own.
            if !note.is_empty() && self.busy_note.is_empty() { crate::plat::keep_alive(true, &note); }
            self.busy_note = note;
        }
        // Java can't wake the screen up for new shares or back presses, so look again shortly.
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn check_clipboard(&mut self) {
        if crate::plat::ANDROID || !self.engine.settings.lock().clipboard_watch || self.last_clip_check.elapsed() < Duration::from_millis(900) { return; }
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

    fn sync_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame, p: &Pal, s: &crate::engine::Settings) {
        set_text_case(&s.text_case);
        if self.font_applied != s.font {
            theme::install_fonts(ctx, &s.font);
            self.font_applied = s.font.clone();
        }
        let z = s.ui_zoom.clamp(0.7, 1.8);
        if (self.zoom_applied - z).abs() > 0.001 {
            ctx.set_zoom_factor(z);
            self.zoom_applied = z;
        }
        let key = format!("{:?}{:.2}{}{:.2}{:?}{:?}{}{}{:.2}{:?}{:?}{:?}{:?}", s.theme, s.opacity, s.frosted, s.accent_strength, s.accent_a, s.accent_b, s.backdrop, s.hover_accents, s.roundness, s.dark_bg, s.dark_ink, s.light_bg, s.light_ink);
        if self.applied.as_deref() == Some(key.as_str()) { return; }
        theme::apply(ctx, p);
        // Frosted glass behind the window (Windows 10/11). Other systems just get transparency.
        #[cfg(not(target_os = "android"))]
        if s.frosted {
            let tint = if p.dark { (12, 13, 15, 96) } else { (240, 239, 235, 60) };
            if window_vibrancy::apply_acrylic(frame, Some(tint)).is_err() {
                let _ = window_vibrancy::apply_blur(frame, Some(tint));
            }
        } else {
            let _ = window_vibrancy::clear_acrylic(frame);
            let _ = window_vibrancy::clear_blur(frame);
        }
        #[cfg(target_os = "android")]
        let _ = frame;
        self.applied = Some(key);
    }
}

// ---------------------------------------------------------------- small helpers

/// Text style for the app's own words: 0 = lowercase (as written), 1 = Title Case, 2 = Sentence case.
static TEXT_CASE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_text_case(s: &str) {
    TEXT_CASE.store(match s { "title" => 1, "sentence" => 2, _ => 0 }, std::sync::atomic::Ordering::Relaxed);
}

/// Restyle the app's own wording, word by word. Words that look like the person's content
/// (names with capitals, files, links, paths, the brand) are left exactly as they are.
pub fn cased(s: &str) -> String {
    let mode = TEXT_CASE.load(std::sync::atomic::Ordering::Relaxed);
    if mode == 0 { return s.to_string(); }
    let keep = |w: &str| { let w = w.trim_end_matches(['.', ',', ';', '!', '?']); w.chars().any(|c| c.is_uppercase()) || w.contains(['.', '/', '\\', '@', '_', ':']) && w.trim_end_matches(':').contains(['.', '/', '\\', '@', '_'])
        || w == "hxypa" || w.starts_with('.') };
    let mut out = String::with_capacity(s.len());
    let mut first_word = true;
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String, first_word: &mut bool| {
        if word.is_empty() { return; }
        // Names with their own spelling.
        let fixed = match word.to_ascii_lowercase().trim_end_matches(['.', ',', ':', ';']) {
            "api" => Some("API"), "virustotal" => Some("VirusTotal"), "youtube" => Some("YouTube"),
            "7-zip" => Some("7-Zip"), "osmium" => Some("Osmium"), "osmium's" => Some("Osmium's"), "yt-dlp" => Some("yt-dlp"), "ffmpeg" => Some("ffmpeg"), "md5" => Some("MD5"),
            "kb/s" => Some("KB/s"), "url" => Some("URL"), "http" => Some("HTTP"), "ftp" => Some("FTP"), "github" => Some("GitHub"), "itch.io" => Some("itch.io"),
            _ => None,
        };
        if let Some(f) = fixed {
            let tail: String = word.chars().skip_while(|c| !matches!(c, '.' | ',' | ':' | ';')).collect();
            let tail = if word.to_ascii_lowercase().starts_with("itch.io") || word.to_ascii_lowercase().starts_with("kb/s") { String::new() } else { tail };
            out.push_str(f); out.push_str(&tail);
            *first_word = false; word.clear();
            return;
        }
        let starts_alpha = word.chars().next().is_some_and(|c| c.is_alphabetic());
        let up = starts_alpha && !keep(word) && (mode == 1 || *first_word);
        if up {
            let mut cs = word.chars();
            if let Some(c) = cs.next() { out.extend(c.to_uppercase()); out.push_str(cs.as_str()); }
        } else {
            out.push_str(word);
        }
        *first_word = false;
        word.clear();
    };
    for ch in s.chars() {
        if ch.is_whitespace() || ch == '(' || ch == '"' || ch == '“' {
            flush(&mut word, &mut out, &mut first_word);
            out.push(ch);
            // A new sentence starts after . ! or ? (line breaks alone don't start one).
            if mode == 2 && out.trim_end().ends_with(['.', '!', '?']) && !out.trim_end().ends_with("..") { first_word = true; }
        } else {
            word.push(ch);
        }
    }
    flush(&mut word, &mut out, &mut first_word);
    out
}

/// For the person's own text (download names, paths): never restyled.
fn raw(s: impl Into<String>, size: f32, c: Color32) -> RichText {
    RichText::new(s).family(FontFamily::Monospace).size(size).color(c)
}

fn mono(s: impl Into<String>, size: f32, c: Color32) -> RichText {
    RichText::new(cased(&s.into())).family(FontFamily::Monospace).size(size).color(c)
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
        .rounding(Rounding::same(3.0 * p.round))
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

/// Plain-English help for each setting, shown when you point at its name.
fn setting_tip(label: &str) -> Option<&'static str> {
    Some(match label {
        "save to" => "Where new downloads go unless you pick another folder when adding them.",
        "at once" => "How many downloads run at the same time. The rest wait their turn.",
        "connections/file" => "How many pieces of one file download in parallel. More is usually faster; some hosts limit this.",
        "speed limit KB/s" => "Caps total download speed. 0 means no limit. 1024 KB/s is about 1 MB/s.",
        "watch clipboard" => "When you copy links anywhere, Osmium offers to download them.",
        "close button" => "Whether the X hides Osmium in the tray (downloads keep going) or quits.",
        "minimize button" => "Whether minimise hides Osmium in the tray instead of the taskbar.",
        "startup" => "Start Osmium quietly in the tray when Windows starts.",
        "notifications" => "Windows notifications when downloads finish or fail.",
        "auto-retry" => "How many times a download that hits a temporary error tries again by itself.",
        "connections per site (site=number, one per line)" => "Some hosts block you if you open too many connections. Write site=number to cap one site, e.g. mega.nz=1.",
        "rules update url" => "Where Osmium fetches small fixes for file-host support. Leave as it is unless you know you need another.",
        "host rules" => "Small recipes that teach Osmium a new file host or fix one, without updating the app.",
        "choose files" => "For torrents with many files, ask which ones to download first.",
        "seed until ratio" => "After a torrent finishes, keep sharing until you've uploaded this many times its size. 1.0 = as much as you downloaded.",
        "keep seeding" => "Keep sharing finished torrents with others.",
        "torrent port" => "The network port torrents use. Change only if your router needs a specific one.",
        "video quality" => "Default quality for YouTube and other video sites.",

        "explorer menu" => "Adds \"Scan with Osmium\" when you right-click a file in File Explorer.",
        "open links" => "Makes magnet links and .torrent files open in Osmium.",
        "update from" => "The GitHub project Osmium checks for new versions.",
        "auto-update" => "Osmium checks for a new version every few hours and installs it when no download is running, then restarts itself.",
        "keep yt-dlp fresh" => "Updates the video downloader weekly so YouTube and others keep working.",
        "portable mode" => "Keep all settings next to Osmium.exe (for USB sticks) instead of in your user folder.",
        "alt limit KB/s" => "The slower speed used in slow mode, so games and calls stay smooth.",
        "on now" => "Turn slow mode on right now. You can also click the speed in the status bar.",
        "schedule" => "Turn slow mode on automatically between these hours every day.",
        "auto-extract" => "Unpack .zip, .rar and .7z downloads (and multi-part archives) as soon as they finish.",
        "after extracting" => "What happens to the archive files once their contents are unpacked.",
        "7-zip" => "The program Osmium uses to unpack archives.",
        "api key" => "Your free VirusTotal key. With it, finished files are also checked by 70+ antivirus engines.",
        "auto-check" => "Check every finished download automatically.",
        "upload unknown" => "Send files VirusTotal has never seen for a fresh scan. Off by default for privacy.",
        "theme" => "Dark or light.",
        "presets" => "Ready-made looks. Pick one, then fine-tune anything below.",
        "see-through" => "How much of your desktop shows through the window.",
        "frosted glass" => "Blurs whatever is behind the window (Windows 10/11).",
        "accents" => "The faint gold and blue touches. Slide to off for pure black and white.",
        "accent colours" => "Pick your own two accent colours.",
        "base colours" => "Your own background and text colours for this mode. Everything else is shaded from these two.",
        "background glow" => "A faint coloured wash behind everything.",
        "hover accents" => "Tint a few buttons when the pointer is over them.",
        "font" => "The typeface used everywhere in Osmium.",
        "text style" => "How Osmium writes its own words. Your file names are never changed.",
        "text size" => "Makes all text and buttons bigger or smaller.",
        "corners" => "How rounded buttons, boxes and windows are.",
        _ => return None,
    })
}

/// A quiet secondary button with proper padding.
fn small(ui: &mut egui::Ui, p: &Pal, text: RichText) -> egui::Response {
    ui.add(egui::Button::new(text).rounding(Rounding::same(5.0 * p.round)).min_size(Vec2::new(0.0, 24.0))).on_hover_cursor(CursorIcon::PointingHand)
}

/// A settings table: label and control side by side on computers, label above control on phones.
struct SGrid(&'static str);
impl SGrid {
    fn show<R>(self, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
        if theme::narrow() {
            ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 6.0; add(ui) })
        } else {
            egui::Grid::new(self.0).num_columns(2).min_col_width(150.0).spacing([14.0, 8.0]).show(ui, add)
        }
    }
}

/// A row of controls that wraps onto a second line on phones instead of running off the screen.
fn row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    if theme::narrow() { ui.horizontal_wrapped(add) } else { ui.horizontal(add) }
}

/// A field width that never runs off a phone screen.
fn fit(ui: &egui::Ui, w: f32) -> f32 { w.min(ui.available_width() - 4.0).max(80.0) }

fn pill_button(ui: &mut egui::Ui, p: &Pal, label: &str, primary: bool) -> egui::Response {
    let txt = mono(label, 12.5, if primary { p.bg.to_opaque() } else { p.text });
    let b = egui::Button::new(txt).rounding(Rounding::same(5.0 * p.round));
    let b = if primary { b.fill(p.fill).stroke(Stroke::NONE) } else { b };
    let r = ui.add(b);
    if primary && r.hovered() {
        let ring = if p.hover_accent { theme::mix(p.fill, p.gold, 0.75).gamma_multiply(0.9) } else { p.fill.gamma_multiply(0.6) };
        ui.painter().rect_stroke(r.rect.expand(1.5), Rounding::same(6.0 * p.round), Stroke::new(1.0_f32, ring));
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
    Share(PathBuf),
    Copy(String),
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
    /// A row was clicked: (id, ctrl held, shift held).
    Select(u64, bool, bool),
    DragSelect(f32),
    Solve(u64),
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
        // While settings are open, the look previews the unsaved choices; cancel simply drops them.
        let look = if self.settings_open { self.draft.clone() } else { settings.clone() };
        let mut p = theme::pal(look.theme, look.opacity);
        theme::customize(&mut p, &look);
        theme::backdrop(ctx, &p);
        self.sync_theme(ctx, frame, &p, &look);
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
        self.phone_frame(ctx);
        if let Some(t) = &self.tray {
            if self.last_tooltip.elapsed() > Duration::from_secs(1) {
                self.last_tooltip = Instant::now();
                let active = engine.snapshot().iter().filter(|j| j.status.is_active()).count();
                t.set_tooltip(&if active > 0 { format!("Osmium by hxypa — {} · {active} downloading", fmt_speed(engine.total_speed())) } else { "Osmium by hxypa — idle".into() });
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
            if !typing && self.confirm_remove.is_none() && !self.selected.is_empty()
                && (i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)) {
                let ids: Vec<u64> = self.selected.iter().copied().collect();
                let n = ids.len();
                self.confirm_remove = Some((ids, format!("{n} download{}", if n == 1 { "" } else { "s" })));
            }
            if !typing && i.consume_key(Modifiers::COMMAND, Key::A) { self.selected = self.order.iter().copied().collect(); }
            if i.consume_key(Modifiers::COMMAND, Key::H) { self.history_open = !self.history_open; }
            if i.consume_key(Modifiers::NONE, Key::Escape) { self.close_top(); }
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
            let title = if act.is_empty() { "Osmium by hxypa".to_string() } else {
                let (d, t): (u64, u64) = act.iter().fold((0, 0), |a, j| (a.0 + j.downloaded, a.1 + j.total.unwrap_or(0)));
                let pct = if t > 0 { format!("{:.0}% · ", d as f64 * 100.0 / t as f64) } else { String::new() };
                format!("↓ {pct}{} — Osmium by hxypa", fmt_speed(engine.total_speed()).if_empty("…"))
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
        let shape_key = (maximized, (screen.width() * px) as i32, (screen.height() * px) as i32, (p.round * 100.0) as u32);
        if self.last_shape != Some(shape_key) {
            crate::tray::round_corners(shape_key.0, shape_key.1, shape_key.2, p.round);
            self.last_shape = Some(shape_key);
        }
        theme::set_screen(screen.width());
        let narrow = theme::narrow();
        let bgp = ctx.layer_painter(egui::LayerId::background());
        let round = if maximized { 0.0 } else { 8.0 * p.round };
        bgp.rect(screen, Rounding::same(round), p.bg, Stroke::new(1.0_f32, p.line));

        // ---------------- title bar
        if narrow {
            self.phone_title(ctx, &p, &engine, &settings);
        } else {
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
                    theme::spectrum(ui, &p, &hist, w, 34.0, self.started.elapsed().as_secs_f64()).on_hover_text("Download speed over the last minute");
                });
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    let sp = engine.total_speed();
                    ui.label(mono(if sp > 1.0 { fmt_speed(sp) } else { "idle".into() }, 15.0, p.text)).on_hover_text("Total download speed right now");
                    let peak = hist.iter().cloned().fold(0.0f32, f32::max);
                    ui.label(mono(format!("peak {}", if peak > 1.0 { fmt_speed(peak as f64) } else { "—".into() }), 10.0, p.faint)).on_hover_text("Fastest speed in the last minute");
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
        }

        // ---------------- toolbar
        if narrow {
            self.phone_tools(ctx, &p, &engine, &jobs);
        } else {
        egui::TopBottomPanel::top("tools").exact_height(40.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 6.0))).show(ctx, |ui| {
            // Search and "when done" keep their place on the right; buttons fill the rest from the left.
            ui.horizontal_centered(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.search).id(self.search_id).hint_text(mono("search", 12.5, p.faint)).desired_width(150.0).font(FontId::monospace(12.5)).vertical_align(Align::Center).margin(egui::Margin::symmetric(8.0, 5.0))).on_hover_text("Find a download by name (Ctrl+F)");
                    ui.add_space(4.0);
                    let mut wd = *engine.when_done.lock();
                    egui::ComboBox::from_id_salt("whendone").selected_text(mono(wd.label(), 12.0, if wd == WhenDone::Nothing { p.dim } else { p.text })).width(118.0).show_ui(ui, |ui| {
                        for w in WhenDone::ALL { ui.selectable_value(&mut wd, w, mono(w.label(), 12.0, p.text)); }
                    }).response.on_hover_text("What your PC does after every download finishes: nothing, sleep, shut down, or hide Osmium in the tray");
                    *engine.when_done.lock() = wd;
                    ui.label(mono("when done", 11.5, p.faint));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if pill_button(ui, &p, "+ add links", true).on_hover_text("Paste any links: host links, magnets, YouTube…").clicked() { self.open_add(String::new()); }
                if pill_button(ui, &p, "torrent…", false).on_hover_text("Open a .torrent file from your computer").clicked() {
                    if let Some(files) = crate::plat::FileDialog::new().add_filter("Torrent", &["torrent"]).pick_files() {
                        self.open_add(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"));
                    }
                }
                if pill_button(ui, &p, "history", false).on_hover_text("Everything you've downloaded, with totals and the fastest sites (Ctrl+H)").clicked() { self.history_open = true; }
                if pill_button(ui, &p, "scan…", false).on_hover_text("Check any file on your computer for malware").clicked() {
                    if let Some(f) = crate::plat::FileDialog::new().pick_file() {
                        engine.scan_any(f);
                        self.report = Some(ReportTarget::Manual);
                    }
                }
                ui.label(mono("│", 13.0, p.line));
                if theme::icon_button(ui, &p, Icon::Play, "Resume all (Ctrl+Shift+R)") { engine.resume_all(); }
                if theme::icon_button(ui, &p, Icon::Pause, "Pause all (Ctrl+Shift+P)") { engine.pause_all(); }
                let failed: Vec<u64> = jobs.iter().filter(|j| matches!(j.status, Status::Failed(_))).map(|j| j.id).collect();
                let done_n = jobs.iter().filter(|j| j.status == Status::Done).count();
                ui.menu_button(mono("clear ▾", 12.5, p.text), |ui| {
                    if ui.add_enabled(done_n > 0, egui::Button::new(mono(format!("finished ({done_n})"), 12.0, p.text))).on_hover_text("Take finished downloads off the list. Your files stay where they are.").clicked() { engine.clear_finished(); ui.close_menu(); }
                    if ui.add_enabled(!failed.is_empty(), egui::Button::new(mono(format!("failed ({})", failed.len()), 12.0, p.text))).on_hover_text("Remove every failed download from the list").clicked() {
                        let n = failed.len();
                        self.confirm_remove = Some((failed.clone(), format!("{n} failed download{}", if n == 1 { "" } else { "s" })));
                        ui.close_menu();
                    }
                }).response.on_hover_text("Tidy the list: remove finished or failed downloads");
                let waiting = engine.needs_person();
                if !waiting.is_empty() {
                    let label = format!("solve {}", waiting.len());
                    if pill_button(ui, &p, &label, true).on_hover_text("These hosts want a person (a captcha or a check). One window walks you through them: do the check, press download, and the file comes back here.").clicked() {
                        crate::solve::launch(&waiting);
                    }
                }
                    });
                });
            });
        });
        }

        // ---------------- update banner
        let upd = engine.update_available.lock().clone();
        if let Some(a) = upd.filter(|_| !self.update_dismissed) {
            egui::TopBottomPanel::top("update").exact_height(if narrow { 64.0 } else { 30.0 }).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(if narrow { 12.0 } else { 16.0 }, 4.0))).show(ctx, |ui| {
                let body = |ui: &mut egui::Ui| {
                    ui.label(mono(format!("■ osmium {} is available", a.tag), 12.0, p.green));
                    if let Some(err) = engine.update_error.lock().clone() {
                        ui.label(mono(format!("update failed: {err}"), 11.0, p.red));
                    }
                    if self.updating && crate::update::HANDED_OFF.load(std::sync::atomic::Ordering::Relaxed) {
                        ui.label(mono("confirm the install on your phone", 11.5, p.dim));
                        if pill_button(ui, &p, "again", false).on_hover_text("Shows the install prompt again").clicked() {
                            crate::update::HANDED_OFF.store(false, std::sync::atomic::Ordering::Relaxed);
                            self.updating = false;
                        }
                    } else if self.updating {
                        ui.label(mono("downloading update…", 11.5, p.dim));
                    } else if !crate::update::can_install() {
                        if pill_button(ui, &p, "get it", true).on_hover_text("Opens the download page").clicked() { ctx.open_url(egui::OpenUrl::new_tab(&a.url)); }
                        if pill_button(ui, &p, "later", false).clicked() { self.update_dismissed = true; }
                    } else {
                        if engine.settings.lock().auto_install_updates && !crate::plat::ANDROID {
                            ui.label(mono(if engine.busy() { "installs by itself when downloads finish" } else { "installing in a moment…" }, 11.0, p.faint));
                        }
                        if pill_button(ui, &p, if crate::plat::ANDROID { "install" } else { "install + restart" }, true).clicked() {
                            self.updating = true;
                            let e = engine.clone();
                            let a2 = a.clone();
                            engine.rt.spawn(async move {
                                if let Err(err) = crate::update::install(&e, &a2, false).await {
                                    *e.update_error.lock() = Some(format!("{err:#}"));
                                    e.request_repaint();
                                }
                            });
                        }
                        if pill_button(ui, &p, "later", false).clicked() { self.update_dismissed = true; }
                        if !a.notes.is_empty() { ui.label(mono("what's new", 11.0, p.faint)).on_hover_text(&a.notes); }
                    }
                };
                if narrow { ui.horizontal_wrapped(body); } else { ui.horizontal_centered(body); }
            });
        }

        // ---------------- status line
        if narrow {
            self.phone_status(ctx, &p, &engine, &jobs);
        } else {
        egui::TopBottomPanel::bottom("status").exact_height(26.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 4.0))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let active = jobs.iter().filter(|j| j.status.is_active()).count();
                let queued = jobs.iter().filter(|j| j.status == Status::Queued).count();
                let sep = |ui: &mut egui::Ui| { ui.label(mono("│", 11.0, p.line)); };
                // Keeps the clickable part on the same line as the rest.
                ui.spacing_mut().interact_size.y = 0.0;
                ui.spacing_mut().button_padding.y = 0.0;
                // Only what is going on; the speed itself is at the top.
                if active + queued > 0 {
                    ui.label(mono(format!("{active} downloading · {queued} waiting"), 11.0, p.dim))
                        .on_hover_text("Waiting downloads start on their own when a slot frees up. Change how many run at once in settings.");
                    sep(ui);
                }
                let so_far = engine.session_bytes.load(std::sync::atomic::Ordering::Relaxed);
                if so_far > 0 {
                    ui.label(mono(format!("{} this time", fmt_bytes(so_far)), 11.0, p.dim))
                        .on_hover_text("Everything Osmium has downloaded since you opened it");
                    sep(ui);
                }
                let alt = engine.alt_active();
                let lim = engine.effective_limit_kbps();
                let label = if alt { format!("slow mode on · {}/s{}", fmt_bytes(settings.alt_limit_kbps * 1024), if !settings.alt_enabled { " (scheduled)" } else { "" }) }
                    else if lim > 0 { format!("speed limit {}/s", fmt_bytes(lim * 1024)) } else { "speed: no limit".into() };
                if ui.add(egui::Button::new(mono(label, 11.0, if alt { p.text } else { p.dim })).frame(false))
                    .on_hover_text(format!("Click to turn slow mode {}. Slow mode caps downloads at {}/s so games and calls stay smooth. Change the cap or schedule it in settings.", if alt { "off" } else { "on" }, fmt_bytes(settings.alt_limit_kbps * 1024))).clicked() {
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
                    ui.label(theme::grad_text("by hxypa", 11.0, p.gold, p.blue)).on_hover_text("Osmium is made by hxypa");
                    sep(ui);
                    let vt = !settings.vt_api_key.is_empty();
                    ui.label(mono(if vt { "virustotal: on" } else { "virustotal: off" }, 11.0, if vt { p.green } else { p.faint }))
                        .on_hover_text(if vt { "Finished files are also checked by VirusTotal's 70+ antivirus engines." } else { "Files are checked by Osmium's own scanner. Add a free VirusTotal key in settings to also check them with 70+ antivirus engines." });
                    sep(ui);
                    let yt = engine.ytdlp_status.lock().clone();
                    let yt_ok = yt.starts_with("yt-dlp 2") || yt.contains("ffmpeg found");
                    ui.label(mono(if yt_ok { "videos: ready" } else if yt.contains("downloading") { "videos: updating…" } else { "videos: needs setup" }, 11.0, p.faint))
                        .on_hover_text(format!("YouTube and other video sites use yt-dlp and ffmpeg.\n{yt}"));
                });
            });
        });
        }

        // ---------------- sidebar
        if narrow {
            // Phones: the lists are picked from the toolbar instead.
        } else {
        egui::SidePanel::left("side").resizable(false).exact_width(206.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 16.0, right: 12.0, top: 6.0, bottom: 8.0 })).show(ctx, |ui| {
            // Scrolls only when the window is too short for everything.
            egui::ScrollArea::vertical().id_salt("sidebar").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            theme::boxed(ui, &p, "library", |ui| {
                ui.set_width(ui.available_width());
                for (f, name) in [(Filter::All, "all"), (Filter::Active, "active"), (Filter::Finished, "finished"), (Filter::Torrents, "torrents"), (Filter::Media, "media"), (Filter::Failed, "failed")] {
                    let n = jobs.iter().filter(|j| matches_filter(j, f)).count();
                    let sel = self.filter == f;
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                    if sel || resp.hovered() { ui.painter().rect_filled(r, Rounding::same(4.0 * p.round), if sel { p.track } else { p.card_hi }); }
                    if sel {
                        // a thin gold-to-blue marker on the chosen list
                        let m = Rect::from_min_size(r.left_top() + Vec2::new(0.0, 5.0), Vec2::new(2.0, r.height() - 10.0));
                        let pt = ui.painter();
                        let mut mesh = egui::Mesh::default();
                        mesh.colored_vertex(m.left_top(), p.gold); mesh.colored_vertex(m.right_top(), p.gold);
                        mesh.colored_vertex(m.right_bottom(), p.blue); mesh.colored_vertex(m.left_bottom(), p.blue);
                        mesh.add_triangle(0, 1, 2); mesh.add_triangle(0, 2, 3);
                        pt.add(egui::Shape::mesh(mesh));
                    }
                    let c = if sel { p.text } else { p.dim };
                    ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} {}", if sel { "›" } else { " " }, cased(name)), FontId::monospace(12.5), c);
                    let nc = if f == Filter::Failed && n > 0 { p.red } else { p.faint };
                    ui.painter().text(r.right_center() - Vec2::new(8.0, 0.0), egui::Align2::RIGHT_CENTER, n.to_string(), FontId::monospace(12.0), nc);
                    let tip = match f {
                        Filter::All => "Every download",
                        Filter::Active => "Downloading or waiting to start",
                        Filter::Finished => "Downloaded and checked",
                        Filter::Torrents => "Torrents and magnet links",
                        Filter::Media => "Videos and songs from YouTube and other sites",
                        Filter::Failed => "Downloads that stopped with a problem. The red line under each one says why.",
                    };
                    if resp.on_hover_text(tip).clicked() { self.filter = f; }
                }
            });
            ui.add_space(6.0);
            theme::boxed(ui, &p, "safety", |ui| {
                ui.set_width(ui.available_width());
                let scanned: Vec<Verdict> = jobs.iter().filter_map(|j| j.scan.as_ref().map(|s| s.verdict)).chain(engine.pkg_scans.lock().values().map(|s| s.verdict)).collect();
                let bad = scanned.iter().filter(|v| **v >= Verdict::Caution).count();
                ui.label(mono(format!("{} checked", scanned.len()), 12.0, p.text));
                if bad > 0 { ui.label(mono(format!("{bad} need attention"), 12.0, p.red)); }
            });
            ui.add_space(6.0);
            theme::boxed(ui, &p, "tips", |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.0;
                for t in ["copy links anywhere and osmium offers to grab them.", "drop a .torrent, a .txt of links, or any file to scan it.", "drag across rows to select several."] {
                    ui.add(egui::Label::new(mono(t, 10.5, p.dim)).wrap());
                }
            });
            ui.add_space(6.0);
            self.sponsor_card(ui, &p, &engine);
            ui.add_space(8.0);
            ui.label(mono(format!("v{}", env!("CARGO_PKG_VERSION")), 10.0, p.faint)).on_hover_text("Osmium version. Updates come from github.com/hxypa/osmium.");
            });
        });
        }

        // ---------------- list
        let list_margin = if narrow { egui::Margin { left: 10.0, right: 10.0, top: 6.0, bottom: 6.0 } } else { egui::Margin { left: 12.0, right: 16.0, top: 17.0, bottom: 8.0 } };
        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(list_margin)).show(ctx, |ui| {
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
            // Group actions for the selected rows.
            self.order = groups.iter().flat_map(|(pk, items)| {
                let hidden = pk.as_ref().is_some_and(|n| self.collapsed.contains(n));
                items.iter().filter(move |_| !hidden).map(|j| j.id)
            }).collect();
            self.selected.retain(|id| jobs.iter().any(|j| j.id == *id));
            if !self.selected.is_empty() {
                let ids: Vec<u64> = self.order.iter().copied().filter(|id| self.selected.contains(id)).collect();
                let n = self.selected.len();
                egui::Frame::none().fill(p.card_hi).stroke(Stroke::new(1.0_f32, p.dim.gamma_multiply(0.6))).rounding(Rounding::same(6.0 * p.round)).inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(mono(format!("{n} selected"), 12.5, p.text));
                        ui.label(mono("│", 13.0, p.line));
                        if pill_button(ui, &p, "remove", true).on_hover_text("Remove from the list (Delete key)").clicked() {
                            self.confirm_remove = Some((self.selected.iter().copied().collect(), format!("{n} download{}", if n == 1 { "" } else { "s" })));
                        }
                        if pill_button(ui, &p, "resume", false).clicked() { for id in &ids { engine.resume_manual(*id); } }
                        if pill_button(ui, &p, "pause", false).clicked() { for id in &ids { engine.pause(*id); } }
                        if pill_button(ui, &p, "select all", false).on_hover_text("Ctrl+A").clicked() { self.selected = self.order.iter().copied().collect(); }
                        if pill_button(ui, &p, "clear", false).on_hover_text("Esc").clicked() { self.selected.clear(); }
                        if !narrow {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(mono("drag across rows to pick more · shift/ctrl-click", 10.5, p.faint));
                            });
                        }
                    });
                });
                ui.add_space(6.0);
            }
            let selected = self.selected.clone();
            // Phones scroll by dragging; on a computer, dragging selects rows instead.
            egui::ScrollArea::vertical().auto_shrink([false, false]).drag_to_scroll(narrow).show(ui, |ui| {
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
                                ui.indent(name, |ui| { for j in items { job_row(ui, &p, j, selected.contains(&j.id), ex_of(&engine, j), &mut actions); } });
                            }
                            ui.add_space(6.0);
                        }
                        None => for j in items { job_row(ui, &p, j, selected.contains(&j.id), ex_of(&engine, j), &mut actions); },
                    }
                }
                ui.add_space(30.0);
            });
        });

        // Drag-select: every row the band touches gets picked.
        if let Some(y0) = self.drag_from {
            let (down, pos) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
            if !down { self.drag_from = None; }
            else if let Some(pos) = pos {
                let (lo, hi) = (y0.min(pos.y), y0.max(pos.y));
                for id in &self.order {
                    let r: Option<Rect> = ctx.data(|d| d.get_temp(egui::Id::new(("row", *id))));
                    if let Some(r) = r {
                        if r.max.y >= lo && r.min.y <= hi { self.selected.insert(*id); } else { self.selected.remove(id); }
                    }
                }
                let band = Rect::from_x_y_ranges(screen.left() + 206.0..=screen.right() - 16.0, lo..=hi);
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("band")));
                painter.rect(band, Rounding::same(4.0 * p.round), p.blue.gamma_multiply(0.10), Stroke::new(1.0_f32, p.blue.gamma_multiply(0.7)));
                ctx.request_repaint();
            }
        }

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
                Action::Share(path) => crate::plat::share_file(&path),
                Action::Copy(t) => {
                    if crate::plat::ANDROID { if let Some(c) = self.clip.as_mut() { let _ = c.set_text(t); } } else { ctx.copy_text(t); }
                    self.toast("link copied", true);
                }
                Action::Limit(id, kb) => engine.set_job_limit(id, kb),
                Action::PickFiles(id) => {
                    let n = engine.get(id).and_then(|j| j.torrent_files).map(|f| f.iter().map(|x| x.2).collect()).unwrap_or_default();
                    self.pick_files = Some((id, n));
                }
                Action::Solve(id) => {
                    let t: Vec<_> = engine.needs_person().into_iter().filter(|t| t.id == id).collect();
                    crate::solve::launch(&t);
                }
                Action::Select(id, ctrl, shift) => {
                    if shift {
                        if let (Some(a), Some(b)) = (self.last_clicked.and_then(|l| self.order.iter().position(|x| *x == l)), self.order.iter().position(|x| *x == id)) {
                            let (lo, hi) = (a.min(b), a.max(b));
                            if !ctrl { self.selected.clear(); }
                            self.selected.extend(self.order[lo..=hi].iter().copied());
                        }
                    } else if ctrl {
                        if !self.selected.remove(&id) { self.selected.insert(id); }
                        self.last_clicked = Some(id);
                    } else {
                        let only = self.selected.len() == 1 && self.selected.contains(&id);
                        self.selected.clear();
                        if !only { self.selected.insert(id); }
                        self.last_clicked = Some(id);
                    }
                }
                Action::DragSelect(y) => { self.drag_from = Some(y); self.selected.clear(); }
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
        self.cleanup_window(ctx, &p);
        self.history_window(ctx, &p);
        self.setup_window(ctx, &p);
        // Window × buttons: show the pointing hand like every other button.
        if let Some(pos) = ctx.pointer_hover_pos() {
            for t in ["add downloads", "settings", "safety report", "guide", "choose files", "history"] {
                if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::new(t))) {
                    let close = Rect::from_min_max(Pos2::new(r.right() - 44.0, r.top()), Pos2::new(r.right(), r.top() + 46.0));
                    if close.contains(pos) { ctx.set_cursor_icon(CursorIcon::PointingHand); }
                }
            }
        }

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
            painter.rect_filled(screen, Rounding::same(round), p.bg.to_opaque().gamma_multiply(0.92));
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, "drop .torrent / link list / any file to scan", FontId::monospace(18.0), p.text);
        }
        if !maximized && !crate::plat::ANDROID { resize_edges(ctx); }
        // Phones: links and copied text go through Osmium's own Java helpers.
        if crate::plat::ANDROID {
            if let Some(u) = ctx.output_mut(|o| o.open_url.take()) { crate::plat::open_url(&u.url); }
            let copied = ctx.output_mut(|o| std::mem::take(&mut o.copied_text));
            if !copied.is_empty() { if let Some(c) = self.clip.as_mut() { let _ = c.set_text(copied); } }
        }
        ctx.request_repaint_after(Duration::from_millis(if engine.total_speed() > 0.0 { 120 } else { 400 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.save();
    }
}

/// "2 downloading · 4.1 MB/s · 37%", or empty when nothing is downloading.
pub fn busy_note(engine: &Engine) -> String {
    let jobs = engine.snapshot();
    let active: Vec<_> = jobs.iter().filter(|j| j.status.is_active()).collect();
    if active.is_empty() { return String::new(); }
    let (done, total) = active.iter().fold((0u64, 0u64), |(d, t), j| (d + j.downloaded, t + j.total.unwrap_or(0)));
    let pct = if total > 0 { format!(" · {}%", done * 100 / total) } else { String::new() };
    format!("{} downloading · {}{pct}", active.len(), fmt_speed(engine.total_speed()))
}

fn settings_tray(s: &Settings, close: bool) -> bool {
    if close { s.close_to_tray } else { s.minimize_to_tray }
}

fn open_file(path: &std::path::Path) {
    crate::plat::open_file(path);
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
        ui.vertical_centered(|ui| ui.label(theme::grad_text("by hxypa", 12.0, p.gold, p.blue)));
        ui.add_space(18.0);
        if nothing {
            ui.label(mono("nothing here yet", 14.0, p.dim));
            ui.add_space(14.0);
            for (n, t) in [("1", "copy or paste links — host links, magnets, youtube"), ("2", "give a batch a package name → one tidy folder"), ("3", "every finished download gets a safety check")] {
                ui.label(mono(format!("{n}  {t}"), 12.0, p.dim));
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
    let card = egui::Frame::none().fill(p.card_hi).stroke(Stroke::new(1.0_f32, if hov { p.dim.gamma_multiply(0.6) } else { p.line })).rounding(Rounding::same(7.0 * p.round)).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let arrow = if collapsed { "▸" } else { "▾" };
            if text_button(ui, raw(format!("{arrow} {name}"), 14.0, p.text).strong(), p.text).clicked() {
                actions.push(Action::Toggle(name.to_string()));
            }
            ui.label(mono(format!("{done}/{} files", items.len()), 11.5, p.dim));
            if failed > 0 { ui.label(mono(format!("{failed} failed"), 11.5, p.red)); }
            if complete { ui.label(raw(fmt_bytes(total), 11.5, p.dim)); ui.label(mono("done", 11.5, p.green)); }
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
        if !complete { ui.horizontal(|ui| {
            let frac = if total > 0 { got as f32 / total as f32 } else { done as f32 / items.len() as f32 };
            theme::bar(ui, p, frac, (ui.available_width() - 330.0).max(120.0), 5.0, p.fill);
            ui.label(mono(format!("{:>5.1}%", frac * 100.0), 11.5, p.text));
            ui.label(mono(format!("{} / {}", fmt_bytes(got), fmt_bytes(total)), 11.5, p.dim));
            ui.label(mono(fmt_speed(speed), 11.5, p.text));
        }); }
        // What can be done with it now; nothing when there is nothing left to do.
        let setup = if complete { find_setup(&dir) } else { None };
        let packed = complete && setup.is_none() && crate::extract::find_archive(&dir).is_some();
        if complete && (setup.is_some() || packed || extracting.is_some() || ex_err.is_some() || scan.is_some()) {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let danger = scan.is_some_and(|s| s.verdict == Verdict::Danger);
                if let Some(e) = &extracting {
                    let t = ui.input(|i| i.time);
                    let pct = e.trim_start_matches("extracting ").trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0;
                    theme::bar(ui, p, pct.max(((t * 0.7).sin() as f32 * 0.02).abs()), 160.0, 4.0, p.fill);
                    ui.label(mono(e, 11.0, p.text));
                } else if packed {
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

/// Unpacking status for a single downloaded archive: (progress, error).
fn ex_of(engine: &Engine, j: &Job) -> (Option<String>, Option<String>) {
    let Some(p) = &j.file_path else { return (None, None) };
    (engine.extracting.lock().get(p).cloned(), engine.extract_errors.lock().get(p).cloned())
}

fn job_row(ui: &mut egui::Ui, p: &Pal, j: &Job, sel: bool, ex: (Option<String>, Option<String>), actions: &mut Vec<Action>) {
    if theme::narrow() { return job_card(ui, p, j, sel, ex, actions); }
    // Register the row's click area first (using last frame's size) so the buttons drawn
    // on top of it keep priority; the row itself only gets right-click and double-click.
    let rid = egui::Id::new(("row", j.id));
    let prev: Option<Rect> = ui.ctx().data(|d| d.get_temp(rid));
    let row_hit = prev.map(|r| ui.interact(r, rid, Sense::click_and_drag()));
    let row_hover = prev.is_some_and(|r| ui.rect_contains_pointer(r));
    let frame_resp = egui::Frame::none()
        .fill(if sel { theme::mix(p.track, p.blue, 0.26) } else if row_hover { p.card_hi } else { p.card })
        .stroke(Stroke::new(if sel { 1.5_f32 } else { 1.0_f32 }, if sel { theme::mix(p.blue, p.text, 0.35) } else if row_hover { p.dim.gamma_multiply(0.55) } else { p.line.gamma_multiply(0.7) })).rounding(Rounding::same(6.0 * p.round)).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            kind_tag(ui, p, j.kind);
            // A finished download needs no bar: one line says it all.
            let done = j.status == Status::Done;
            let w = (ui.available_width() - if done { 330.0 } else { 240.0 }).max(80.0);
            ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(raw(&j.name, 13.0, p.text)).truncate()).on_hover_text(&j.source);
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
                if done {
                    // Torrents have one button fewer; keep the words in line all the same.
                    if j.kind == Kind::Torrent { ui.add_space(32.0); }
                    ui.add_space(6.0);
                    ui.label(mono("done", 11.5, p.green));
                    ui.add_space(6.0);
                    ui.label(raw(fmt_bytes(j.total.unwrap_or(j.downloaded)), 11.5, p.dim));
                }
            });
        });
        if j.status != Status::Done { ui.horizontal(|ui| {
            let frac = j.progress();
            let color = match j.status { Status::Failed(_) => p.red, Status::Paused | Status::Queued => p.dim, _ => p.fill };
            let bw = (ui.available_width() - 520.0).clamp(140.0, 420.0);
            if j.segs.is_empty() || j.status != Status::Downloading {
                ui.vertical(|ui| { ui.add_space(8.5); theme::bar(ui, p, frac, bw, 5.0, color); });
            } else {
                ui.vertical(|ui| { ui.add_space(7.0); theme::segmap(ui, p, &j.segs, frac, bw, 8.0, color); }).response.on_hover_text("connection map: each block is one connection");
            }
            let pct = if j.total.is_some() { format!("{:>5.1}%", frac * 100.0) } else { "  ···".into() };
            // Fixed-width, left-aligned columns, so every row lines up.
            let cell = |ui: &mut egui::Ui, w: f32, t: RichText| {
                ui.allocate_ui_with_layout(Vec2::new(w, 18.0), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(w); ui.add(egui::Label::new(t).truncate()); });
            };
            ui.add_space(6.0);
            cell(ui, 58.0, mono(pct, 11.5, p.text));
            let size = match j.total {
                Some(t) => format!("{} / {}", fmt_bytes(j.downloaded), fmt_bytes(t)),
                None if j.downloaded > 0 => fmt_bytes(j.downloaded),
                None => "—".into(),
            };
            cell(ui, 170.0, raw(size, 11.5, p.dim));
            cell(ui, 92.0, raw(fmt_speed(j.speed), 11.5, p.text));
            cell(ui, 60.0, raw(fmt_eta(j.eta_secs()), 11.5, p.faint));
            if j.hist.len() > 2 && j.status.is_active() { theme::sparkline(ui, p, &j.hist, 60.0, 16.0); }
            let mut st = match &j.status { Status::Failed(_) => "failed".to_string(), s => s.label().to_lowercase() };
            if !j.detail.is_empty() { st = format!("{st} · {}", j.detail); }
            ui.add(egui::Label::new(mono(st, 11.5, status_color(p, &j.status))).truncate());
        }); }
        if let Some(x) = &ex.0 { ui.label(mono(format!("  └ unpacking · {x}"), 11.0, p.blue)); }
        if let Some(x) = &ex.1 { ui.label(mono(format!("  └ couldn't unpack: {x}"), 11.0, p.red)); }
        if let Status::Failed(e) = &j.status {
            ui.label(mono(format!("  └ {e}"), 11.0, p.red));
            let _ = e;
            // Sites that want a person (captcha, app blocking): solve it in Osmium's own window,
            // or download it yourself in the normal browser.
            if crate::engine::needs_person(j) {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if ui.add(egui::Button::new(mono("solve it here", 11.0, p.bg.to_opaque())).fill(p.fill)).on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Opens the page in a small Osmium window. Do the check, press the site's download button, and the download carries on in this row.").clicked() {
                        actions.push(Action::Solve(j.id));
                    }
                    if ui.add(egui::Button::new(mono("open in browser ↗", 11.0, p.dim))).on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Opens the page in your normal browser to download it there yourself.").clicked() {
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
    else if resp.clicked() {
        let m = ui.input(|i| i.modifiers);
        actions.push(Action::Select(j.id, m.command, m.shift));
    }
    if resp.drag_started() {
        if let Some(y) = resp.interact_pointer_pos().map(|p| p.y) { actions.push(Action::DragSelect(y)); }
    }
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
        j.append(&cased(title), 0.0, egui::TextFormat::simple(FontId::monospace(13.0), p.text));
        j
    };
    let w = egui::Window::new(job).id(egui::Id::new(title));
    // On a phone every window is as wide as the screen allows.
    let w = if theme::narrow() { let sw = theme::screen_width() - 52.0; w.max_width(sw).default_width(sw).min_width(sw.min(260.0)) } else { w };
    w.collapsible(false)
        .frame(egui::Frame::window(&egui::Style::default()).fill(p.card_hi.to_opaque()).stroke(Stroke::new(1.0_f32, p.line)).rounding(Rounding::same(8.0 * p.round)).inner_margin(egui::Margin::same(16.0)))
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
                ui.add(egui::TextEdit::multiline(&mut self.add_text).margin(egui::Margin::symmetric(8.0, 5.0))
                    .desired_rows(9).desired_width(f32::INFINITY).font(FontId::monospace(12.0))
                    .hint_text(raw("https://example.com/file.zip\nhttps://host.example/files/Setup.part1.rar\nmagnet:?xt=urn:btih:…\nhttps://youtu.be/…", 12.0, p.faint)));
            });
            let links = extract_links(&self.add_text);
            let kinds: Vec<Option<Kind>> = links.iter().map(|l| classify(l, self.add_force_media)).collect();
            let c = |k: Kind| kinds.iter().filter(|x| **x == Some(k)).count();
            // How many links, by kind. On phones the paste/clear buttons get their own line.
            let counts = |ui: &mut egui::Ui| {
                ui.label(mono(format!("{} link{} found", links.len(), if links.len() == 1 { "" } else { "s" }), 12.0, p.text));
                for k in [Kind::Http, Kind::Torrent, Kind::Media, Kind::Ftp] {
                    if c(k) > 0 { kind_tag(ui, p, k); ui.label(mono(c(k).to_string(), 11.5, p.dim)); }
                }
            };
            if theme::narrow() { ui.horizontal_wrapped(counts); }
            ui.horizontal(|ui| {
                if !theme::narrow() { counts(ui); }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pill_button(ui, p, "clear", false).clicked() { self.add_text.clear(); }
                    if pill_button(ui, p, "paste", false).clicked() {
                        let t = self.clip.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
                        // Only add links that aren't in the box yet, so nothing shows up twice.
                        let fresh: Vec<String> = extract_links(&t).into_iter().filter(|l| !self.add_text.contains(l.as_str())).collect();
                        if fresh.is_empty() {
                            let why = if extract_links(&t).is_empty() { "no links on the clipboard" } else { "those links are already here" };
                            self.toast(why, false);
                        } else {
                            if !self.add_text.trim().is_empty() && !self.add_text.ends_with('\n') { self.add_text.push('\n'); }
                            self.add_text.push_str(&fresh.join("\n"));
                        }
                    }
                });
            });
            ui.add_space(6.0);
            let suggestion = suggest_package(&links);
            // A two-column grid on computers; on phones each label sits above its field.
            let narrow = theme::narrow();
            let body = |ui: &mut egui::Ui| {
                ui.label(mono("package", 12.0, p.dim)).on_hover_text("All files go into one folder with this name. Handy for multi-part downloads.");
                let hint = suggestion.clone().unwrap_or_else(|| "optional folder name".into());
                ui.add(egui::TextEdit::singleline(&mut self.add_package).margin(egui::Margin::symmetric(8.0, 5.0)).hint_text(mono(hint, 12.0, p.faint)).desired_width(if narrow { ui.available_width() } else { fit(ui, 460.0) }).font(FontId::monospace(12.0)));
                ui.end_row();
                ui.label(mono("save to", 12.0, p.dim));
                if narrow {
                    ui.add(egui::TextEdit::singleline(&mut self.add_dir).margin(egui::Margin::symmetric(8.0, 5.0)).desired_width(ui.available_width()).font(FontId::monospace(12.0)));
                }
                ui.horizontal(|ui| {
                    if !narrow { ui.add(egui::TextEdit::singleline(&mut self.add_dir).margin(egui::Margin::symmetric(8.0, 5.0)).desired_width(fit(ui, 380.0)).font(FontId::monospace(12.0))); }
                    if !crate::plat::ANDROID && pill_button(ui, p, "browse", false).on_hover_text("Pick a folder").clicked() {
                        if let Some(d) = crate::plat::FileDialog::new().set_directory(&self.add_dir).pick_folder() { self.add_dir = d.to_string_lossy().to_string(); }
                    }
                    let recent = self.engine.settings.lock().recent_dirs.clone();
                    if !recent.is_empty() {
                        ui.menu_button(mono("recent ▾", 12.0, p.text), |ui| {
                            for d in &recent {
                                if ui.button(raw(d.as_str(), 12.0, p.text)).clicked() { self.add_dir = d.clone(); ui.close_menu(); }
                            }
                            let def = self.engine.settings.lock().download_dir.to_string_lossy().to_string();
                            ui.separator();
                            if ui.button(mono("default folder", 12.0, p.dim)).on_hover_text(def.clone()).clicked() { self.add_dir = def; ui.close_menu(); }
                        }).response.on_hover_text("Folders you saved to recently");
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
            };
            if narrow { ui.vertical(body); } else { egui::Grid::new("addgrid").num_columns(2).spacing([12.0, 8.0]).show(ui, body); }
            ui.add_space(4.0);
            let known = links.iter().filter(|l| self.engine.known(l)).count();
            if known > 0 {
                ui.horizontal(|ui| {
                    ui.label(mono(format!("⚠ {known} of these {} downloaded before", if known == 1 { "was" } else { "were" }), 12.0, p.gold));
                    ui.checkbox(&mut self.add_skip_known, mono("skip them", 12.0, p.dim)).on_hover_text("Leave out links you've already downloaded");
                });
            }
            ui.checkbox(&mut self.add_force_media, mono("treat every web link as a video page", 12.0, p.dim));
            ui.checkbox(&mut self.add_paused, mono("add paused", 12.0, p.dim));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can = !links.is_empty();
                // Always show the button; when there's nothing to add it's greyed out instead of vanishing.
                let (label, fill, ink) = if can { (format!("download {}", links.len()), p.fill, p.bg.to_opaque()) } else { ("download".to_string(), p.track, p.dim) };
                // (Drawn as a plain, unclickable button: egui's own disabled look fades it out completely here.)
                let r = ui.add(egui::Button::new(mono(label, 12.5, ink)).fill(fill).stroke(Stroke::new(1.0_f32, if can { p.fill } else { p.dim.gamma_multiply(0.6) }))
                    .rounding(Rounding::same(5.0 * p.round)).sense(if can { Sense::click() } else { Sense::hover() }));
                let r = if can { r } else { r.on_hover_text("Paste or type at least one link first") };
                // Enter starts it too, unless you're typing in a box.
                let enter = can && ui.ctx().memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if r.clicked() || enter {
                    let pkg = if self.add_package.trim().is_empty() { suggestion.clone() } else { Some(self.add_package.trim().to_string()) };
                    let (n, rejected) = self.engine.add(AddRequest {
                        links: links.clone(), package: pkg, dir: Some(self.add_dir.clone().into()),
                        media_format: Some(self.add_fmt), force_media: self.add_force_media, paused: self.add_paused, skip_known: self.add_skip_known, ..Default::default()
                    });
                    // Remember this folder for next time.
                    {
                        let mut st = self.engine.settings.lock().clone();
                        let d = self.add_dir.trim().to_string();
                        st.recent_dirs.retain(|x| x != &d);
                        st.recent_dirs.insert(0, d);
                        st.recent_dirs.truncate(6);
                        self.engine.apply_settings(st);
                    }
                    log::info!("added {n} downloads ({} skipped)", rejected.len());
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
        let current = engine.settings.lock().clone();
        let unsaved = serde_json::to_string(&self.draft).ok() != serde_json::to_string(&current).ok();
        let mut cancel = std::mem::take(&mut self.settings_close_requested);
        window("settings", p).open(&mut open).default_width(600.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            theme::logo_ruled(ui, p);
            ui.vertical_centered(|ui| ui.label(mono(format!("v{} · by hxypa · element 76 · the densest metal", env!("CARGO_PKG_VERSION")), 10.5, p.faint)));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() - 200.0).show(ui, |ui| {
            let d = &mut self.draft;
            let lab = |ui: &mut egui::Ui, t: &str| {
                let r = ui.add(egui::Label::new(mono(t, 12.0, p.dim)).sense(Sense::hover()));
                if let Some(tip) = setting_tip(t) { r.on_hover_text(tip); }
            };
            theme::boxed(ui, p, "downloads", |ui| {
                ui.set_width(ui.available_width());
                SGrid("g1").show(ui, |ui| {
                    lab(ui, "save to");
                    row(ui, |ui| {
                        let mut s = d.download_dir.to_string_lossy().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut s).margin(egui::Margin::symmetric(8.0, 5.0)).desired_width(fit(ui, 300.0)).font(FontId::monospace(12.0))).changed() { d.download_dir = s.into(); }
                        if !crate::plat::ANDROID && pill_button(ui, p, "browse", false).clicked() { if let Some(x) = crate::plat::FileDialog::new().pick_folder() { d.download_dir = x; } }
                    });
                    ui.end_row();
                    lab(ui, "at once"); ui.add(egui::DragValue::new(&mut d.max_active).range(1..=20)); ui.end_row();
                    lab(ui, "connections/file"); ui.add(egui::DragValue::new(&mut d.connections).range(1..=32)).on_hover_text("8–16 is usually fastest. Some hosts allow only 1–2."); ui.end_row();
                    lab(ui, "speed limit KB/s"); ui.add(egui::DragValue::new(&mut d.speed_limit_kbps).range(0..=10_000_000).speed(50)).on_hover_text("0 = unlimited"); ui.end_row();
                    if !crate::plat::ANDROID { lab(ui, "watch clipboard"); ui.checkbox(&mut d.clipboard_watch, ""); ui.end_row(); }
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "system", |ui| {
                ui.set_width(ui.available_width());
                SGrid("gsys").show(ui, |ui| {
                    if !crate::plat::ANDROID {
                        lab(ui, "close button"); ui.checkbox(&mut d.close_to_tray, mono("hide to tray instead of quitting (windows)", 11.0, p.faint)); ui.end_row();
                        lab(ui, "minimize button"); ui.checkbox(&mut d.minimize_to_tray, mono("minimize to tray", 11.0, p.faint)); ui.end_row();
                        lab(ui, "startup"); ui.checkbox(&mut d.start_with_os, mono("start with windows (quietly, in the tray)", 11.0, p.faint)); ui.end_row();
                    }
                    lab(ui, "notifications"); ui.checkbox(&mut d.notifications, mono("tell me when downloads finish or fail", 11.0, p.faint)); ui.end_row();
                    lab(ui, "auto-retry"); ui.add(egui::DragValue::new(&mut d.auto_retry).range(0..=10).suffix(" times")).on_hover_text("Failed downloads try again by themselves, waiting a little longer each time"); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "file hosts", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("mega, gofile, mediafire, google drive, dropbox, onedrive, pixeldrain, fuckingfast, datanodes, krakenfiles, 1fichier, wetransfer, itch.io, sourceforge and more are built in.", 11.0, p.faint));
                lab(ui, "connections per site (site=number, one per line)");
                ui.add(egui::TextEdit::multiline(&mut d.host_limits).margin(egui::Margin::symmetric(8.0, 5.0)).desired_rows(3).desired_width(f32::INFINITY).font(FontId::monospace(11.5)));
                SGrid("ghost").show(ui, |ui| {
                    lab(ui, "rules update url");
                    ui.add(egui::TextEdit::singleline(&mut d.rules_url).margin(egui::Margin::symmetric(8.0, 5.0)).hint_text(mono("raw link to a hosts.json (optional)", 11.0, p.faint)).desired_width(fit(ui, 360.0)).font(FontId::monospace(11.5)));
                    ui.end_row();
                    lab(ui, "host rules");
                    row(ui, |ui| {
                        ui.label(mono(engine.rules_status.lock().clone(), 11.0, p.dim));
                        if pill_button(ui, p, "reload / update", false).clicked() {
                            let e = engine.clone();
                            let url = d.rules_url.clone();
                            engine.rt.spawn(async move {
                                { let mut s = e.settings.lock(); s.rules_url = url; }
                                e.refresh_rules().await;
                            });
                        }
                        if !crate::plat::ANDROID && pill_button(ui, p, "edit hosts.json", false).on_hover_text("Fix or add a site yourself — instructions are inside the file").clicked() { open_file(&data_dir().join("hosts.json")); }
                    });
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "torrents", |ui| {
                ui.set_width(ui.available_width());
                SGrid("gtor").show(ui, |ui| {
                    lab(ui, "choose files"); ui.checkbox(&mut d.torrent_pick_files, mono("ask which files to get when a torrent has several", 11.0, p.faint)); ui.end_row();
                    lab(ui, "seed until ratio"); ui.add(egui::DragValue::new(&mut d.seed_ratio).range(0.0..=20.0).speed(0.05).fixed_decimals(1)).on_hover_text("0 = seed forever (only when 'keep seeding' is on)"); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, if crate::plat::ANDROID { "updates" } else { "windows integration · updates" }, |ui| {
                ui.set_width(ui.available_width());
                SGrid("gwin").show(ui, |ui| {
                    if !crate::plat::ANDROID {
                        lab(ui, "explorer menu"); ui.checkbox(&mut d.explorer_menu, mono("add “Scan with Osmium” when you right-click a file", 11.0, p.faint)); ui.end_row();
                        lab(ui, "open links"); ui.checkbox(&mut d.default_handler, mono("open magnet links and .torrent files with Osmium", 11.0, p.faint)); ui.end_row();
                    }
                    lab(ui, "update from"); ui.add(egui::TextEdit::singleline(&mut d.update_repo).margin(egui::Margin::symmetric(8.0, 5.0)).hint_text(mono("github owner/name", 11.0, p.faint)).desired_width(fit(ui, 260.0)).font(FontId::monospace(11.5))); ui.end_row();
                    lab(ui, "auto-update");
                    ui.checkbox(&mut d.auto_install_updates, mono(if crate::plat::ANDROID { "check for new versions and offer to install them" } else if crate::update::can_install() { "install new versions by itself when nothing is downloading" } else { "this copy can't update itself — get new versions from the website" }, 11.0, p.faint));
                    ui.end_row();
                    if !crate::plat::ANDROID {
                        lab(ui, "keep yt-dlp fresh"); ui.checkbox(&mut d.auto_update_tools, mono("update weekly so video sites keep working", 11.0, p.faint)); ui.end_row();
                        lab(ui, "portable mode");
                        ui.label(mono(if crate::engine::is_portable() { "on — settings live next to Osmium.exe" } else { "off — put an empty portable.txt next to Osmium.exe to turn on" }, 11.0, p.faint));
                        ui.end_row();
                    }
                });
                if pill_button(ui, p, "check for updates now", false).clicked() {
                    let e = engine.clone();
                    let repo = d.update_repo.clone();
                    engine.rt.spawn(async move {
                        { e.settings.lock().update_repo = repo; }
                        match crate::update::check(&e).await {
                            Ok(Some(a)) => {
                                *e.update_available.lock() = Some(a);
                                // Let the updater take it from here (installs when nothing is downloading).
                                e.update_wake.notify_one();
                            }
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
                SGrid("galt").show(ui, |ui| {
                    lab(ui, "alt limit KB/s"); ui.add(egui::DragValue::new(&mut d.alt_limit_kbps).range(16..=10_000_000).speed(50)); ui.end_row();
                    lab(ui, "on now"); ui.checkbox(&mut d.alt_enabled, ""); ui.end_row();
                    lab(ui, "schedule");
                    ui.vertical(|ui| {
                        row(ui, |ui| {
                            ui.checkbox(&mut d.alt_scheduled, mono("from", 11.0, p.faint));
                            ui.add(egui::DragValue::new(&mut d.alt_from_hour).range(0..=23).suffix(":00"));
                            ui.label(mono("to", 11.0, p.faint));
                            ui.add(egui::DragValue::new(&mut d.alt_to_hour).range(0..=23).suffix(":00"));
                        });
                        row(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (i, day) in ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].iter().enumerate() {
                                let on = d.alt_days[i];
                                if ui.selectable_label(on, mono(*day, 11.0, if on { p.text } else { p.faint })).on_hover_text("Click to include or skip this day").clicked() { d.alt_days[i] = !on; }
                            }
                        });
                    });
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "extraction", |ui| {
                ui.set_width(ui.available_width());
                SGrid("gex").show(ui, |ui| {
                    lab(ui, "auto-extract"); ui.checkbox(&mut d.auto_extract, mono("unpack .zip/.rar/.7z downloads and multi-part archives when they finish", 11.0, p.faint)); ui.end_row();
                    lab(ui, "after extracting");
                    row(ui, |ui| {
                        for (v, l, tip) in [("ask", "ask me", "Ask each time whether to delete the archive files"), ("delete", "delete archives", "Send the archive files to the Recycle Bin straight away to save space"), ("keep", "keep archives", "Leave the archive files where they are")] {
                            ui.selectable_value(&mut d.archive_cleanup, v.to_string(), mono(l, 11.5, p.text)).on_hover_text(tip);
                        }
                    });
                    ui.end_row();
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
                ui.label(mono("changes here show up straight away; cancel undoes them", 10.5, p.faint));
                ui.add_space(4.0);
                SGrid("g2").show(ui, |ui| {
                    lab(ui, "presets");
                    ui.horizontal_wrapped(|ui| {
                        for pr in theme::PRESETS {
                            if small(ui, p, mono(pr.name, 11.0, p.text)).on_hover_text(pr.about).clicked() { theme::apply_preset(d, pr); }
                        }
                    });
                    ui.end_row();
                    lab(ui, "theme");
                    if theme::theme_toggle(ui, p, d.theme == Theme::Dark) { d.theme = if d.theme == Theme::Dark { Theme::Light } else { Theme::Dark }; }
                    ui.end_row();
                    lab(ui, "see-through"); ui.add(egui::Slider::new(&mut d.opacity, 0.45..=1.0).custom_formatter(|v, _| format!("{:.0}%", (1.0 - v) * 100.0)))
                        .on_hover_text("How much of your desktop shows through the window. Left = more solid."); ui.end_row();
                    if !crate::plat::ANDROID { lab(ui, "frosted glass"); ui.checkbox(&mut d.frosted, mono("blur the desktop behind (Windows 10/11)", 11.0, p.faint)); ui.end_row(); }
                    lab(ui, "accents");
                    ui.add(egui::Slider::new(&mut d.accent_strength, 0.0..=1.0).custom_formatter(|v, _| if v <= 0.0 { "off".into() } else { format!("{:.0}%", v * 100.0) }))
                        .on_hover_text("The faint gold and blue touches. Slide to off for pure black and white.");
                    ui.end_row();
                    lab(ui, "accent colours");
                    row(ui, |ui| {
                        ui.color_edit_button_srgb(&mut d.accent_a).on_hover_text("First accent (default: dull gold)");
                        ui.color_edit_button_srgb(&mut d.accent_b).on_hover_text("Second accent (default: dusty blue)");
                        if small(ui, p, mono("default", 11.0, p.dim)).on_hover_text("Back to dull gold and dusty blue").clicked() {
                            let def = crate::engine::Settings::default();
                            d.accent_a = def.accent_a; d.accent_b = def.accent_b;
                        }
                    });
                    ui.end_row();
                    lab(ui, "base colours");
                    row(ui, |ui| {
                        let dark = d.theme == Theme::Dark;
                        let base = theme::pal(d.theme, 1.0);
                        let (bg, ink) = if dark { (&mut d.dark_bg, &mut d.dark_ink) } else { (&mut d.light_bg, &mut d.light_ink) };
                        let mut b = bg.unwrap_or([base.bg.r(), base.bg.g(), base.bg.b()]);
                        let mut t = ink.unwrap_or([base.text.r(), base.text.g(), base.text.b()]);
                        if ui.color_edit_button_srgb(&mut b).on_hover_text("Background").changed() { *bg = Some(b); }
                        if ui.color_edit_button_srgb(&mut t).on_hover_text("Text").changed() { *ink = Some(t); }
                        ui.label(mono(if dark { "for dark mode" } else { "for light mode" }, 11.0, p.faint));
                        if small(ui, p, mono("default", 11.0, p.dim)).on_hover_text("Back to Osmium's black and white").clicked() { *bg = None; *ink = None; }
                    });
                    ui.end_row();
                    lab(ui, "background glow"); ui.checkbox(&mut d.backdrop, mono("a faint wash of your accent colours behind everything", 11.0, p.faint)); ui.end_row();
                    lab(ui, "hover accents"); ui.checkbox(&mut d.hover_accents, mono("tint a few buttons when the pointer is over them", 11.0, p.faint)); ui.end_row();
                    lab(ui, "font");
                    row(ui, |ui| {
                        let shown = if theme::font_file(&d.font).is_some() || d.font.starts_with("Built-in") { d.font.clone() } else { format!("{} (not installed)", d.font) };
                        let shown = std::path::Path::new(&shown).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(shown);
                        egui::ComboBox::from_id_salt("font").selected_text(mono(shown, 12.0, p.text)).width(190.0).show_ui(ui, |ui| {
                            for (name, _) in theme::FONTS {
                                let have = name.starts_with("Built-in") || theme::font_file(name).is_some();
                                let label = if have { name.to_string() } else { format!("{name} (not installed)") };
                                ui.add_enabled_ui(have, |ui| { ui.selectable_value(&mut d.font, name.to_string(), mono(label, 12.0, p.text)); });
                            }
                        });
                        if !crate::plat::ANDROID && small(ui, p, mono("other font file…", 11.0, p.dim)).on_hover_text("Use any .ttf or .otf font file on your PC").clicked() {
                            if let Some(f) = crate::plat::FileDialog::new().add_filter("Font", &["ttf", "otf", "ttc"]).pick_file() { d.font = f.to_string_lossy().to_string(); }
                        }
                    });
                    ui.end_row();
                    lab(ui, "text style");
                    row(ui, |ui| {
                        for (v, l, tip) in [("lower", "lowercase", "Osmium's quiet default: all lowercase"), ("title", "Title Case", "First Letter Of Every Word Capitalised"), ("sentence", "Sentence case", "Only the first letter capitalised")] {
                            if ui.selectable_label(d.text_case == v, RichText::new(l).family(FontFamily::Monospace).size(11.5).color(p.text)).on_hover_text(tip).clicked() { d.text_case = v.to_string(); }
                        }
                    });
                    ui.end_row();
                    lab(ui, "text size"); ui.add(egui::Slider::new(&mut d.ui_zoom, 0.8..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)))
                        .on_hover_text("Makes all text and buttons bigger or smaller"); ui.end_row();
                    lab(ui, "corners"); ui.add(egui::Slider::new(&mut d.roundness, 0.0..=2.0).custom_formatter(|v, _| if v <= 0.05 { "square".into() } else if v < 0.8 { "slightly round".into() } else if v <= 1.2 { "round".into() } else { "very round".into() }))
                        .on_hover_text("How rounded buttons, boxes and windows are"); ui.end_row();
                    lab(ui, "");
                    if small(ui, p, mono("reset look", 11.0, p.dim)).on_hover_text("Put every option in this box back to how Osmium ships").clicked() {
                        let def = crate::engine::Settings::default();
                        d.theme = def.theme; d.opacity = def.opacity; d.frosted = def.frosted;
                        d.accent_strength = def.accent_strength; d.accent_a = def.accent_a; d.accent_b = def.accent_b;
                        d.backdrop = def.backdrop; d.hover_accents = def.hover_accents; d.font = def.font; d.ui_zoom = def.ui_zoom; d.roundness = def.roundness;
                        d.text_case = def.text_case;
                        d.dark_bg = None; d.dark_ink = None; d.light_bg = None; d.light_ink = None;
                    }
                    ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, "safety · virustotal", |ui| {
                ui.set_width(ui.available_width());
                ui.label(mono("a free key lets osmium ask 70+ antivirus engines about each file.", 11.0, p.faint));
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(mono("get a free key ↗", 11.0, p.text), "https://www.virustotal.com/gui/join-us");
                    ui.label(mono("→ sign up → profile → API key", 11.0, p.faint));
                    if text_button(ui, mono("step-by-step guide", 11.0, p.dim), p.text).clicked() { open_vt_guide = true; }
                });
                SGrid("g3").show(ui, |ui| {
                    lab(ui, "api key"); ui.add(egui::TextEdit::singleline(&mut d.vt_api_key).margin(egui::Margin::symmetric(8.0, 5.0)).password(true).desired_width(fit(ui, 360.0)).font(FontId::monospace(12.0))); ui.end_row();
                    lab(ui, "auto-check"); ui.checkbox(&mut d.auto_scan, mono("scan every finished download", 11.0, p.faint)); ui.end_row();
                    lab(ui, "upload unknown"); ui.checkbox(&mut d.vt_upload, mono("send files VirusTotal hasn't seen (they become public to researchers)", 11.0, p.faint)); ui.end_row();
                });
            });
            ui.add_space(12.0);
            theme::boxed(ui, p, if crate::plat::ANDROID { "torrents" } else { "torrents · videos" }, |ui| {
                ui.set_width(ui.available_width());
                SGrid("g4").show(ui, |ui| {
                    lab(ui, "keep seeding"); ui.checkbox(&mut d.seed_after_download, mono("share finished torrents back", 11.0, p.faint)); ui.end_row();
                    lab(ui, "torrent port"); ui.add(egui::DragValue::new(&mut d.torrent_listen_port).range(1024..=65535)); ui.end_row();
                    if !crate::plat::ANDROID {
                        lab(ui, "video quality");
                        egui::ComboBox::from_id_salt("deffmt").selected_text(mono(d.default_media_format.label(), 12.0, p.text)).show_ui(ui, |ui| {
                            for f in MediaFormat::ALL { ui.selectable_value(&mut d.default_media_format, f, f.label()); }
                        });
                        ui.end_row();
                    }
                });
                if !crate::plat::ANDROID { ui.horizontal_wrapped(|ui| {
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
                }); }
            });
            });
            ui.add_space(10.0);
            row(ui, |ui| {
                if pill_button(ui, p, "save", true).on_hover_text("Keep these settings").clicked() { save = true; }
                if small(ui, p, mono("export…", 11.5, p.dim)).on_hover_text("Save all settings to a file, to back them up or move them to another PC. Your VirusTotal key is left out.").clicked() {
                    if let Some(f) = crate::plat::FileDialog::new().set_file_name("osmium-settings.json").add_filter("Osmium settings", &["json"]).save_file() {
                        let mut out = self.draft.clone();
                        out.vt_api_key.clear();
                        let ok = serde_json::to_string_pretty(&out).ok().and_then(|j| std::fs::write(&f, j).ok()).is_some();
                        let msg = if !ok { "couldn't save that file".to_string() } else if crate::plat::ANDROID { format!("saved to {}", f.display()) } else { "settings exported".into() };
                        self.toast(msg, ok);
                    }
                }
                if small(ui, p, mono("import…", 11.5, p.dim)).on_hover_text("Load settings from a file you exported. Nothing changes until you press save.").clicked() {
                    let picked = crate::plat::FileDialog::new().add_filter("Osmium settings", &["json"]).pick_file();
                    if picked.is_none() && crate::plat::ANDROID { self.toast("put osmium-settings.json in Download/Osmium first", false); }
                    if let Some(f) = picked {
                        match std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<crate::engine::Settings>(&b).ok()) {
                            Some(mut imported) => {
                                if imported.vt_api_key.is_empty() { imported.vt_api_key = self.draft.vt_api_key.clone(); }
                                self.draft = imported;
                                self.toast("settings loaded — press save to keep them", true);
                            }
                            None => self.toast("that isn't an Osmium settings file", false),
                        }
                    }
                }
                if pill_button(ui, p, "cancel", false).on_hover_text("Close without saving").clicked() { cancel = true; }
                if unsaved { ui.label(mono("● unsaved changes", 11.0, p.gold)); }
            });
        });
        if open_vt_guide { self.guide_open = true; self.guide_tab = GuideTab::VirusTotal; }
        if save {
            engine.apply_settings(self.draft.clone());
            self.settings_open = false;
            self.toast("settings saved", true);
        }
        if !open || cancel {
            if unsaved { self.settings_ask_save = true; } else { self.settings_open = false; }
        }
        if self.settings_ask_save {
            let mut choice = None;
            window("save changes?", p).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.label(mono("you changed some settings.", 12.5, p.text));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if pill_button(ui, p, "save", true).clicked() { choice = Some(1); }
                    if pill_button(ui, p, "discard", false).on_hover_text("Close and forget the changes").clicked() { choice = Some(2); }
                    if pill_button(ui, p, "keep editing", false).clicked() { choice = Some(3); }
                });
            });
            match choice {
                Some(1) => { engine.apply_settings(self.draft.clone()); self.settings_open = false; self.settings_ask_save = false; self.toast("settings saved", true); }
                Some(2) => { self.settings_open = false; self.settings_ask_save = false; }
                Some(3) => { self.settings_ask_save = false; }
                _ => {}
            }
        }
    }

    /// The sidebar card: sponsors and partner links from ads/ads.json, or a quiet note when there are none.
    fn sponsor_card(&mut self, ui: &mut egui::Ui, p: &Pal, engine: &Arc<Engine>) {
        let ads = engine.ads.lock().clone();
        let fallback = crate::engine::Ad {
            label: "support".into(),
            title: cased("osmium is free"),
            text: cased("if it saves you time, a star on github helps others find it."),
            url: "https://github.com/hxypa/osmium".into(),
            button: cased("star on github"),
        };
        let n = ads.len().max(1);
        // Rotate every 40 seconds when there are several.
        let i = ((self.started.elapsed().as_secs() / 40) as usize + self.ad_offset) % n;
        let ad = ads.get(i).cloned().unwrap_or(fallback);
        if n > 1 { ui.ctx().request_repaint_after(std::time::Duration::from_secs(5)); }
        let label = if ad.label.trim().is_empty() { "sponsored".to_string() } else { ad.label.clone() };
        let resp = theme::boxed(ui, p, &label, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.add(egui::Label::new(raw(ad.title.as_str(), 12.5, p.text)).wrap());
            if !ad.text.is_empty() { ui.add(egui::Label::new(raw(ad.text.as_str(), 10.5, p.dim)).wrap()); }
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                if !ad.url.is_empty() {
                    let b = if ad.button.trim().is_empty() { "learn more".to_string() } else { ad.button.clone() };
                    if small(ui, p, mono(format!("{b} ↗"), 11.0, p.text)).on_hover_text(ad.url.clone()).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&ad.url));
                    }
                }
                if n > 1 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small(ui, p, mono("›", 12.0, p.dim)).on_hover_text("next").clicked() { self.ad_offset += 1; }
                        ui.label(mono(format!("{}/{n}", i + 1), 10.0, p.faint));
                    });
                }
            });
        });
        let _ = resp;
    }

    /// Everything downloaded so far: totals, a 14-day chart, the fastest sites and a searchable list.
    fn history_window(&mut self, ctx: &egui::Context, p: &Pal) {
        if !self.history_open { return; }
        let mut open = true;
        let hist = self.engine.history.lock().clone();
        let now = crate::util::now_secs();
        let day = 86_400u64;
        let today_start = {
            use chrono::{Local, TimeZone, Timelike};
            let n = Local::now();
            let mid = n.date_naive().and_hms_opt(0, 0, 0).unwrap();
            Local.from_local_datetime(&mid).single().map(|d| d.timestamp() as u64).unwrap_or(now - (n.num_seconds_from_midnight() as u64))
        };
        let sum = |from: u64| hist.iter().filter(|h| h.finished >= from).map(|h| h.size).sum::<u64>();
        let (t_day, t_week, t_all) = (sum(today_start), sum(today_start.saturating_sub(6 * day)), sum(0));
        window("history", p).open(&mut open).default_width(720.0).default_height(560.0).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            // Totals: three tiles side by side (narrower on phones).
            let narrow = theme::narrow();
            let tile_w = if narrow { ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0 - 22.0).max(60.0) } else { 150.0 };
            ui.horizontal(|ui| {
                for (label, v, n) in [("today", t_day, hist.iter().filter(|h| h.finished >= today_start).count()), ("last 7 days", t_week, hist.iter().filter(|h| h.finished >= today_start.saturating_sub(6 * day)).count()), ("all time", t_all, hist.len())] {
                    egui::Frame::none().fill(p.card).stroke(Stroke::new(1.0_f32, p.line)).rounding(Rounding::same(6.0 * p.round)).inner_margin(egui::Margin::symmetric(if narrow { 11.0 } else { 14.0 }, 10.0)).show(ui, |ui| {
                        ui.set_min_width(tile_w);
                        ui.set_max_width(tile_w);
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(mono(label, 11.0, p.faint)).truncate());
                            ui.add(egui::Label::new(raw(fmt_bytes(v), if narrow { 14.5 } else { 18.0 }, p.text)).extend());
                            ui.label(mono(format!("{n} file{}", if n == 1 { "" } else { "s" }), 11.0, p.dim));
                        });
                    });
                }
            });
            ui.add_space(12.0);
            // Last 14 days
            ui.label(mono("last 14 days", 11.5, p.dim));
            let days: Vec<u64> = (0..14).rev().map(|k| {
                let from = today_start.saturating_sub(k * day);
                hist.iter().filter(|h| h.finished >= from && h.finished < from + day).map(|h| h.size).sum()
            }).collect();
            let peak = days.iter().copied().max().unwrap_or(0).max(1);
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 90.0), Sense::hover());
            let w = r.width() / 14.0;
            for (k, v) in days.iter().enumerate() {
                let h = (*v as f32 / peak as f32) * (r.height() - 16.0);
                let bar = Rect::from_min_max(Pos2::new(r.left() + k as f32 * w + 3.0, r.bottom() - 14.0 - h.max(1.0)), Pos2::new(r.left() + (k as f32 + 1.0) * w - 3.0, r.bottom() - 14.0));
                theme::hgrad(ui.painter(), bar, theme::mix(p.fill, p.blue, 0.6), theme::mix(p.fill, p.gold, 0.6));
                let hover = ui.rect_contains_pointer(bar.expand2(Vec2::new(0.0, 40.0)));
                if hover {
                    egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new(("histbar", k)), |ui| { ui.label(raw(fmt_bytes(*v), 12.0, p.text)); });
                }
                if k == 13 || k % 2 == 1 {
                    let t = today_start.saturating_sub((13 - k as u64) * day) as i64;
                    let lbl = chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local).format("%d").to_string()).unwrap_or_default();
                    ui.painter().text(Pos2::new(bar.center().x, r.bottom() - 6.0), egui::Align2::CENTER_CENTER, lbl, FontId::monospace(9.5), p.faint);
                }
            }
            ui.add_space(10.0);
            // Fastest sites (average speed over downloads that took at least a few seconds)
            let mut by_host: std::collections::HashMap<String, (u64, u64, usize)> = Default::default();
            for h in hist.iter().filter(|h| h.secs >= 3 && h.size > 0) {
                let e = by_host.entry(h.host.clone()).or_default();
                e.0 += h.size; e.1 += h.secs; e.2 += 1;
            }
            let mut hosts: Vec<(String, f64, usize)> = by_host.into_iter().map(|(k, (b, t, n))| (k, b as f64 / t.max(1) as f64, n)).collect();
            hosts.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            if !hosts.is_empty() {
                ui.label(mono("fastest sites", 11.5, p.dim));
                egui::Grid::new("hosts").num_columns(3).spacing([24.0, 4.0]).show(ui, |ui| {
                    for (h, sp, n) in hosts.iter().take(5) {
                        ui.label(raw(h.as_str(), 12.0, p.text));
                        ui.label(raw(fmt_speed(*sp), 12.0, p.gold));
                        ui.label(mono(format!("{n} file{}", if *n == 1 { "" } else { "s" }), 11.0, p.faint));
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
            }
            // Searchable list
            row(ui, |ui| {
                let sw = if narrow { (ui.available_width() - 130.0).max(100.0) } else { fit(ui, 260.0) };
                ui.add(egui::TextEdit::singleline(&mut self.history_search).margin(egui::Margin::symmetric(8.0, 5.0)).hint_text(mono("search history", 12.0, p.faint)).desired_width(sw).font(FontId::monospace(12.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small(ui, p, mono("clear history", 11.0, p.dim)).on_hover_text("Forget the list. Your files stay where they are.").clicked() { self.engine.clear_history(); }
                });
            });
            ui.add_space(6.0);
            let q = self.history_search.to_lowercase();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let items: Vec<_> = hist.iter().rev().filter(|h| q.is_empty() || h.name.to_lowercase().contains(&q) || h.host.contains(&q)).take(500).collect();
                if items.is_empty() { ui.label(mono(if hist.is_empty() { "nothing downloaded yet" } else { "no matches" }, 12.0, p.faint)); }
                for h in items {
                    if narrow {
                        // Phones: name and size on one line, when and where on the next, with the buttons.
                        let when = chrono::DateTime::from_timestamp(h.finished as i64, 0).map(|d| d.with_timezone(&chrono::Local).format("%d %b %H:%M").to_string()).unwrap_or_default();
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 90.0).max(60.0);
                            ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.set_min_width(w);
                                ui.add(egui::Label::new(raw(h.name.as_str(), 12.5, p.text)).truncate());
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(raw(fmt_bytes(h.size), 11.0, p.dim)); });
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(raw(format!("{when} · {}", h.host), 11.0, p.faint)).truncate());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small(ui, p, mono("again", 11.5, p.dim)).clicked() { self.open_add(h.source.clone()); self.add_skip_known = false; }
                                if h.path.is_file() && small(ui, p, mono("open", 11.5, p.dim)).clicked() { open_file(&h.path); }
                            });
                        });
                        ui.add_space(6.0);
                        continue;
                    }
                    row(ui, |ui| {
                        let when = chrono::DateTime::from_timestamp(h.finished as i64, 0).map(|d| d.with_timezone(&chrono::Local).format("%d %b %H:%M").to_string()).unwrap_or_default();
                        let cell = |ui: &mut egui::Ui, w: f32, t: RichText| -> egui::Response {
                            ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(w); ui.add(egui::Label::new(t).truncate()) }).inner
                        };
                        // The name column gives way so the buttons never cover the site name.
                        let name_w = (ui.available_width() - 104.0 - 86.0 - 120.0 - 150.0).clamp(100.0, 250.0);
                        cell(ui, 104.0, raw(when, 11.0, p.faint));
                        cell(ui, name_w, raw(h.name.as_str(), 12.0, p.text)).on_hover_text(h.path.display().to_string());
                        cell(ui, 86.0, raw(fmt_bytes(h.size), 11.0, p.dim));
                        cell(ui, 120.0, raw(h.host.as_str(), 11.0, p.faint));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small(ui, p, mono("again", 11.0, p.dim)).on_hover_text("Download it again").clicked() { self.open_add(h.source.clone()); self.add_skip_known = false; }
                            if h.path.exists() && small(ui, p, mono("show", 11.0, p.dim)).on_hover_text("Show in folder").clicked() { reveal(&h.path); }
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        });
        if !open { self.history_open = false; }
    }

    /// The welcome setup on first start: look, folder, and a few choices.
    fn setup_window(&mut self, ctx: &egui::Context, p: &Pal) {
        if self.engine.settings.lock().setup_done { return; }
        let mut s = self.engine.settings.lock().clone();
        let mut finish = false;
        let step = self.setup_step;
        window("welcome", p).resizable(false).collapsible(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Foreground).show(ctx, |ui| {
            ui.set_width(if theme::narrow() { theme::screen_width() - 52.0 } else { 460.0 });
            row(ui, |ui| {
                theme::logo_tile(ui, p, 34.0);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(mono("welcome to osmium", 15.0, p.text));
                    ui.label(theme::grad_text("by hxypa", 11.0, p.gold, p.blue));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(mono(format!("{} / 3", step + 1), 11.0, p.faint)); });
            });
            ui.add_space(12.0);
            match step {
                0 => {
                    ui.label(mono("pick a look. you can change everything later in settings.", 12.0, p.dim));
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for pr in theme::PRESETS {
                            if pill_button(ui, p, pr.name, false).on_hover_text(pr.about).clicked() { theme::apply_preset(&mut s, pr); }
                        }
                    });
                    ui.add_space(8.0);
                    row(ui, |ui| {
                        ui.label(mono("text style", 12.0, p.dim));
                        for (v, l) in [("lower", "lowercase"), ("title", "Title Case"), ("sentence", "Sentence case")] {
                            if ui.selectable_label(s.text_case == v, RichText::new(l).family(FontFamily::Monospace).size(11.5).color(p.text)).clicked() { s.text_case = v.into(); }
                        }
                    });
                }
                1 => {
                    ui.label(mono("where should downloads go?", 12.0, p.dim));
                    ui.add_space(6.0);
                    row(ui, |ui| {
                        let mut d = s.download_dir.to_string_lossy().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut d).margin(egui::Margin::symmetric(8.0, 5.0)).desired_width(fit(ui, 330.0)).font(FontId::monospace(12.0))).changed() { s.download_dir = d.into(); }
                        if pill_button(ui, p, "browse", false).clicked() {
                            if let Some(f) = crate::plat::FileDialog::new().set_directory(&s.download_dir).pick_folder() { s.download_dir = f; }
                        }
                    });
                    ui.add_space(8.0);
                    ui.checkbox(&mut s.auto_extract, mono("unpack .zip / .rar / .7z downloads by themselves", 12.0, p.dim));
                }
                _ => {
                    ui.label(mono("a few last choices", 12.0, p.dim));
                    ui.add_space(6.0);
                    let mut startup = s.start_with_os;
                    if ui.checkbox(&mut startup, mono("start osmium when i log in", 12.0, p.dim)).changed() { s.start_with_os = startup; }
                    ui.checkbox(&mut s.auto_install_updates, mono("install updates by themselves", 12.0, p.dim));
                    ui.checkbox(&mut s.clipboard_watch, mono("offer to download links i copy", 12.0, p.dim));
                    ui.checkbox(&mut s.auto_scan, mono("safety-check every finished download", 12.0, p.dim));
                }
            }
            ui.add_space(14.0);
            row(ui, |ui| {
                if step < 2 {
                    if pill_button(ui, p, "next", true).clicked() { self.setup_step += 1; }
                } else if pill_button(ui, p, "start using osmium", true).clicked() { finish = true; }
                if step > 0 && pill_button(ui, p, "back", false).clicked() { self.setup_step -= 1; }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small(ui, p, mono("skip", 11.0, p.faint)).on_hover_text("Keep the defaults").clicked() { finish = true; }
                });
            });
        });
        // After the welcome, open the short guide once.
        if finish { s.setup_done = true; self.guide_open = true; self.guide_tab = GuideTab::Start; }
        if finish || serde_json::to_string(&s).ok() != serde_json::to_string(&*self.engine.settings.lock()).ok() {
            self.engine.apply_settings(s);
        }
    }

    /// "Unpacked — delete the archive files?"
    fn cleanup_window(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some(offer) = self.engine.cleanup_offers.lock().first().cloned() else { return };
        let more = self.engine.cleanup_offers.lock().len() - 1;
        let mut answer: Option<bool> = None;
        window("free up space?", p).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(raw(format!("{} is unpacked.", offer.title), 13.0, p.text));
            ui.add_space(2.0);
            let n = offer.files.len();
            ui.label(mono(if n == 1 { format!("the archive file ({}) isn't needed any more.", fmt_bytes(offer.bytes)) } else { format!("the {n} archive files ({}) aren't needed any more.", fmt_bytes(offer.bytes)) }, 12.0, p.dim));
            if ui.link(mono(format!("open {}", offer.out.display()), 11.0, p.faint)).on_hover_text("See what was unpacked").clicked() { reveal(&offer.out); }
            ui.add_space(8.0);
            ui.checkbox(&mut self.cleanup_remember, mono("always do this", 11.5, p.dim)).on_hover_text("Remember this answer. You can change it later in settings → extraction.");
            ui.add_space(6.0);
            row(ui, |ui| {
                if pill_button(ui, p, &format!("delete · free {}", fmt_bytes(offer.bytes)), true).on_hover_text("Moves the archive files to the Recycle Bin").clicked() { answer = Some(true); }
                if pill_button(ui, p, "keep them", false).clicked() { answer = Some(false); }
                if more > 0 { ui.label(mono(format!("+{more} more"), 11.0, p.faint)); }
            });
        });
        if let Some(del) = answer {
            if del { for f in &offer.files { if !crate::util::recycle(f) { let _ = std::fs::remove_file(f); } } }
            if self.cleanup_remember {
                let mut s = self.engine.settings.lock().clone();
                s.archive_cleanup = if del { "delete".into() } else { "keep".into() };
                self.engine.apply_settings(s);
                self.cleanup_remember = false;
            }
            self.engine.cleanup_offers.lock().remove(0);
            self.toast(if del { format!("freed {}", fmt_bytes(offer.bytes)) } else { "kept the archives".to_string() }, true);
        }
    }

    fn confirm_window(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some((ids, label)) = self.confirm_remove.clone() else { return };
        let mut done = false;
        window("remove", p).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.label(mono(format!("remove {label}?"), 12.5, p.text));
            ui.label(mono("enter = remove from list · esc = cancel", 10.5, p.faint));
            ui.add_space(6.0);
            let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            row(ui, |ui| {
                if pill_button(ui, p, "remove from list", true).on_hover_text("Files you already downloaded stay on disk").clicked() || enter {
                    for id in &ids { self.engine.remove(*id, false); }
                    done = true;
                }
                if ui.add(egui::Button::new(mono("delete files too", 12.0, Color32::WHITE)).fill(p.red)).on_hover_text("Also deletes the downloaded files (and unfinished parts) from disk").clicked() {
                    for id in &ids { self.engine.remove(*id, true); }
                    done = true;
                }
                if pill_button(ui, p, "cancel", false).clicked() { done = true; }
            });
        });
        if done { for id in &ids { self.selected.remove(id); } self.confirm_remove = None; }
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
                    row(ui, |ui| { ui.add_space((ui.available_width() - 110.0) / 2.0); theme::logo_cursor(ui, p, 20.0); });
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
            row(ui, |ui| {
                egui::Frame::none().stroke(Stroke::new(1.0_f32, vc)).rounding(Rounding::same(4.0 * p.round)).inner_margin(egui::Margin::symmetric(8.0, 2.0)).show(ui, |ui| {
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
                    row(ui, |ui| {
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
                            row(ui, |ui| {
                                ui.label(mono(format!("    vt {}/{}", v.malicious + v.suspicious, v.engines), 11.0, if v.malicious + v.suspicious == 0 { p.green } else { p.text }));
                                ui.hyperlink_to(mono("full report ↗", 11.0, p.dim), &v.link);
                            });
                        }
                        // No key (or unknown file): open the file's VirusTotal page in the browser by its hash.
                        _ if !f.sha256.is_empty() => {
                            row(ui, |ui| {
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
            ui.label(mono("how to read this: a few engines flagging a file is common for harmless tools. trojan, stealer, miner or ransom labels from several engines are a real warning — delete the file.", 10.5, p.faint));
            if !r.vt_used {
                ui.label(mono("no virustotal key? the “check on virustotal ↗” links open each file's scan in your browser — or add a free key in settings to have it done automatically.", 10.5, p.faint));
            }
            ui.add_space(6.0);
            row(ui, |ui| {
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
            ui.label(raw(&job.name, 13.0, p.text));
            ui.label(mono("untick anything you don't need (extra languages, bonus videos, other platforms).", 11.0, p.faint));
            row(ui, |ui| {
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
                    row(ui, |ui| {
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
            row(ui, |ui| {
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
            row(ui, |ui| {
                for (t, n) in [(GuideTab::Start, "start"), (GuideTab::Multipart, "multi-part"), (GuideTab::Hosts, "hosts"), (GuideTab::Torrents, "torrents"), (GuideTab::Videos, "videos"), (GuideTab::Safety, "safety"), (GuideTab::VirusTotal, "virustotal"), (GuideTab::Help, "help")] {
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
                GuideTab::Multipart => &[
                    ("what it is", "big downloads are often split into parts (part1, part2…). you need every part, then unpack the first one."),
                    ("download", "copy all the part links and paste them into “add links”. osmium fills in a package name, so everything lands in one folder."),
                    ("mirrors", "if a list has the same part on several hosts, paste them all: osmium keeps one download per part and switches host if one fails."),
                    ("verify", "if the download includes an .md5 list, osmium checks every file against it — “checksums match” means nothing is broken."),
                    ("unpack", "with auto-extract on, osmium unpacks the parts when the last one finishes, then offers to delete the archives to free space."),
                ],
                GuideTab::Hosts => &[
                    ("built in", "mega (files + folders) · gofile · mediafire · google drive · dropbox · onedrive · pixeldrain · fuckingfast · datanodes · buzzheavier · krakenfiles · 1fichier · wetransfer · itch.io · sourceforge · send.cm and other “free download” style hosts."),
                    ("folders", "paste a folder link (mega, gofile, mediafire, drive, pixeldrain list) and every file becomes its own download in one package."),
                    ("itch.io", "paste the game's page. free and pay-what-you-want games download directly; files for your system are picked automatically. paid games: buy first, then press “solve it here” and download from your library page."),
                    ("any other site", "osmium tries the page's redirect, its free-download button, or the one download link it can find. if that fails, press “solve it here”: the page opens in a small window, you press download, and the file comes back to osmium."),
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
                ],
                GuideTab::Safety => &[
                    ("the badge", "safe/looks ok = fine. caution = read the note. danger = don't run it, delete it."),
                    ("virustotal", "add a free key in settings and every program is checked by 70+ antivirus engines."),
                    ("false alarms", "some harmless tools get labels like “riskware” or “hacktool”. if you trust where a file came from, that alone is not a reason to panic."),
                    ("real alarms", "“trojan”, “stealer”, “miner”, “ransom” labels, programs pretending to be videos (movie.mp4.exe), or scripts that switch off defender: delete them."),
                    ("scan anything", "drag any file onto the window or use “scan a file”."),
                ],
                GuideTab::VirusTotal => &[
                    ("what it does", "virustotal checks a file with 70+ antivirus programs at once. osmium can ask it automatically after every download — it's free, you just need your own key."),
                    ("no key? still works", "every file in a safety report has a “check on virustotal ↗” link. it opens that file's results in your browser using only its fingerprint (hash) — nothing is uploaded."),
                    ("1 · make an account", "go to virustotal.com → “sign up” (top right). use any email, confirm it, sign in."),
                    ("2 · copy your key", "click your profile picture (top right) → “API key”. press the copy button next to the long code."),
                    ("3 · paste it in osmium", "settings (gear icon) → “safety · virustotal” → paste into “api key” → save. the status bar now says “virustotal: on”."),
                    ("limits", "free keys allow 4 checks a minute and about 500 a day — plenty for normal use. osmium waits automatically, so you never hit the limit."),
                    ("privacy", "with a key, osmium only sends fingerprints (hashes) of programs, not the files. “upload unknown” in settings is off by default — turn it on only if you're fine with unknown files becoming visible to security researchers."),
                    ("keep it private", "your key is like a password for your virustotal account: don't share it or post screenshots of it."),
                ],
                GuideTab::Help => &[
                    ("about", "osmium is made by hxypa. updates come from github.com/hxypa/osmium."),
                    ("failed: web page", "the link opened a page, not a file. press “solve it here”, then press the page's download button."),
                    ("failed: HTTP 403/429", "the host is limiting you. wait a minute and retry, or lower connections per file to 1–2."),
                    ("slow", "raise connections per file (8–16) or download fewer things at once."),
                    ("resume", "pausing, closing or a crash never loses progress — press play or retry."),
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

#[cfg(test)]
mod case_tests {
    use super::*;
    #[test]
    fn text_styles() {
        set_text_case("title");
        assert_eq!(cased("solve it here"), "Solve It Here");
        assert_eq!(cased("open in browser ↗"), "Open In Browser ↗");
        assert_eq!(cased("notes.zip"), "notes.zip");
        assert_eq!(cased("Sintel"), "Sintel");
        assert_eq!(cased("open .torrent"), "Open .torrent");
        assert_eq!(cased("datanodes.to: needs a captcha"), "datanodes.to: Needs A Captcha");
        assert_eq!(cased("0 B this time"), "0 B This Time");
        assert_eq!(cased("api key"), "API Key");
        assert_eq!(cased("yt-dlp 2026.12.12 · ffmpeg found"), "yt-dlp 2026.12.12 · ffmpeg Found");
        assert_eq!(cased("virustotal: off"), "VirusTotal: Off");
        set_text_case("sentence");
        assert_eq!(cased("3 of 5 files"), "3 of 5 files");
        assert_eq!(cased("remove from list"), "Remove from list");
        assert_eq!(cased("copy links anywhere —\nosmium offers to grab\nthem.\n\ndrop a file"), "Copy links anywhere —\nOsmium offers to grab\nthem.\n\nDrop a file");
        set_text_case("lower");
        assert_eq!(cased("remove from list"), "remove from list");
    }
}

// ---------------------------------------------------------------- phone layout

const FILTERS: [(Filter, &str); 6] = [(Filter::All, "all"), (Filter::Active, "active"), (Filter::Finished, "finished"), (Filter::Torrents, "torrents"), (Filter::Media, "media"), (Filter::Failed, "failed")];

impl App {
    /// Phone header: logo, live speed, and the settings/guide/theme buttons. No window buttons.
    fn phone_title(&mut self, ctx: &egui::Context, p: &Pal, engine: &Arc<Engine>, settings: &Settings) {
        egui::TopBottomPanel::top("title").exact_height(86.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 12.0, right: 8.0, top: 10.0, bottom: 4.0 })).show(ctx, |ui| {
            ui.horizontal(|ui| {
                // The small subtitle only when there's room next to the buttons.
                theme::logo(ui, p, 0.82, p.text, ui.available_width() > 370.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, p, Icon::Gear, "Settings") {
                        self.draft = engine.settings.lock().clone();
                        self.settings_open = true;
                    }
                    if theme::icon_button(ui, p, Icon::Help, "Guide") { self.guide_open = true; }
                    if theme::theme_toggle(ui, p, settings.theme == Theme::Dark) {
                        let mut s = settings.clone();
                        s.theme = if s.theme == Theme::Dark { Theme::Light } else { Theme::Dark };
                        engine.apply_settings(s);
                    }
                });
            });
            // The speed graph runs the full width under the name, with the current speed at its end.
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let sp = engine.total_speed();
                let label = if sp > 1.0 { fmt_speed(sp) } else { "idle".into() };
                let hist: Vec<f32> = engine.speed_hist.lock().iter().cloned().collect();
                let w = (ui.available_width() - 96.0).max(60.0);
                theme::spectrum(ui, p, &hist, w, 18.0, self.started.elapsed().as_secs_f64());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(mono(label, 12.5, if sp > 1.0 { p.text } else { p.dim }));
                });
            });
        });
    }

    /// Phone toolbar: add, resume/pause, which list, and a "more" menu for the rest.
    fn phone_tools(&mut self, ctx: &egui::Context, p: &Pal, engine: &Arc<Engine>, jobs: &[Job]) {
        egui::TopBottomPanel::top("tools").exact_height(46.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 6.0))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                if pill_button(ui, p, "+ add", true).clicked() { self.open_add(String::new()); }
                if theme::icon_button(ui, p, Icon::Play, "Resume all") { engine.resume_all(); }
                if theme::icon_button(ui, p, Icon::Pause, "Pause all") { engine.pause_all(); }
                let count = |f: Filter| jobs.iter().filter(|j| matches_filter(j, f)).count();
                let cur = FILTERS.iter().find(|x| x.0 == self.filter).map(|x| x.1).unwrap_or("all");
                egui::ComboBox::from_id_salt("phonefilter").selected_text(mono(format!("{cur} {}", count(self.filter)), 12.5, p.text)).width(108.0).show_ui(ui, |ui| {
                    for (f, name) in FILTERS {
                        let n = count(f);
                        let c = if f == Filter::Failed && n > 0 { p.red } else { p.text };
                        ui.selectable_value(&mut self.filter, f, mono(format!("{name} {n}"), 13.0, c));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let waiting = engine.needs_person();
                    ui.menu_button(mono("⋯", 18.0, p.text), |ui| {
                        ui.set_min_width(200.0);
                        let item = |ui: &mut egui::Ui, t: &str| ui.add(egui::Button::new(mono(t, 13.5, p.text)).min_size(Vec2::new(200.0, 36.0)));
                        if item(ui, if self.phone_search { "hide search" } else { "search" }).clicked() {
                            self.phone_search = !self.phone_search;
                            if !self.phone_search { self.search.clear(); }
                            ui.close_menu();
                        }
                        if item(ui, "history").clicked() { self.history_open = true; ui.close_menu(); }
                        let done_n = jobs.iter().filter(|j| j.status == Status::Done).count();
                        let failed: Vec<u64> = jobs.iter().filter(|j| matches!(j.status, Status::Failed(_))).map(|j| j.id).collect();
                        if done_n > 0 && item(ui, &format!("clear finished ({done_n})")).clicked() { engine.clear_finished(); ui.close_menu(); }
                        if !failed.is_empty() && item(ui, &format!("clear failed ({})", failed.len())).clicked() {
                            let n = failed.len();
                            self.confirm_remove = Some((failed.clone(), format!("{n} failed download{}", if n == 1 { "" } else { "s" })));
                            ui.close_menu();
                        }
                        if !waiting.is_empty() && item(ui, &format!("solve {} in the browser", waiting.len())).clicked() {
                            crate::solve::launch(&waiting);
                            ui.close_menu();
                        }
                        if !crate::plat::ANDROID {
                            if item(ui, "torrent file…").clicked() {
                                if let Some(files) = crate::plat::FileDialog::new().add_filter("Torrent", &["torrent"]).pick_files() {
                                    self.open_add(files.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n"));
                                }
                                ui.close_menu();
                            }
                            if item(ui, "scan a file…").clicked() {
                                if let Some(f) = crate::plat::FileDialog::new().pick_file() { engine.scan_any(f); self.report = Some(ReportTarget::Manual); }
                                ui.close_menu();
                            }
                        }
                        if item(ui, "guide").clicked() { self.guide_open = true; ui.close_menu(); }
                        if crate::plat::ANDROID {
                            ui.separator();
                            if item(ui, "quit (stops downloads)").clicked() { engine.save(); crate::plat::quit(); }
                        }
                    });
                    // Only when there's room; the menu lists them either way.
                    if !waiting.is_empty() && ui.available_width() > 90.0 { ui.label(mono(format!("{} to solve", waiting.len()), 11.5, p.gold)); }
                });
            });
        });
        if self.phone_search || !self.search.is_empty() {
            egui::TopBottomPanel::top("phonesearch").exact_height(42.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 4.0))).show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.search).id(self.search_id).hint_text(mono("search downloads", 13.0, p.faint))
                    .desired_width(f32::INFINITY).font(FontId::monospace(13.5)).margin(egui::Margin::symmetric(10.0, 7.0)));
                if self.phone_search && self.search.is_empty() && !r.has_focus() && !r.lost_focus() { r.request_focus(); }
            });
        }
    }

    /// Phone status line: speed, how many are running, messages, and the name.
    fn phone_status(&mut self, ctx: &egui::Context, p: &Pal, engine: &Arc<Engine>, jobs: &[Job]) {
        egui::TopBottomPanel::bottom("status").exact_height(28.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 4.0))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let toast = self.toast.as_ref().filter(|t| t.1.elapsed() < Duration::from_secs(6)).cloned();
                if let Some((t, _, ok)) = toast {
                    ui.add(egui::Label::new(mono(t, 11.5, if ok { p.green } else { p.red })).truncate());
                } else {
                    let active = jobs.iter().filter(|j| j.status.is_active()).count();
                    let queued = jobs.iter().filter(|j| j.status == Status::Queued).count();
                    ui.label(mono(format!("↓ {}", fmt_speed(engine.total_speed()).if_empty("0 B/s")), 11.5, p.text));
                    ui.label(mono("│", 11.0, p.line));
                    ui.label(mono(format!("{active} active · {queued} waiting"), 11.0, p.dim));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(theme::grad_text("by hxypa", 11.0, p.gold, p.blue));
                });
            });
        });
    }
}

/// One download as a phone card: name, a full-width bar, the numbers, and big buttons.
fn job_card(ui: &mut egui::Ui, p: &Pal, j: &Job, sel: bool, ex: (Option<String>, Option<String>), actions: &mut Vec<Action>) {
    let rid = egui::Id::new(("row", j.id));
    let prev: Option<Rect> = ui.ctx().data(|d| d.get_temp(rid));
    let row_hit = prev.map(|r| ui.interact(r, rid, Sense::click()));
    let frame_resp = egui::Frame::none()
        .fill(if sel { theme::mix(p.track, p.blue, 0.26) } else { p.card })
        .stroke(Stroke::new(if sel { 1.5_f32 } else { 1.0_f32 }, if sel { theme::mix(p.blue, p.text, 0.35) } else { p.line.gamma_multiply(0.7) }))
        .rounding(Rounding::same(8.0 * p.round)).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            kind_tag(ui, p, j.kind);
            ui.add(egui::Label::new(raw(&j.name, 13.5, p.text)).truncate());
            if scan_badge(ui, p, j.scan.as_ref(), j.scanning) { actions.push(Action::ShowReport(ReportTarget::Job(j.id))); }
        });
        ui.add_space(6.0);
        let frac = j.progress();
        let color = match j.status { Status::Done => p.green, Status::Failed(_) => p.red, Status::Paused | Status::Queued => p.dim, _ => p.fill };
        let w = ui.available_width();
        if j.segs.is_empty() || j.status != Status::Downloading { theme::bar(ui, p, frac, w, 6.0, color); }
        else { theme::segmap(ui, p, &j.segs, frac, w, 8.0, color); }
        ui.add_space(4.0);
        let size = match j.total {
            Some(t) if j.status != Status::Done => format!("{} / {}", fmt_bytes(j.downloaded), fmt_bytes(t)),
            Some(t) => fmt_bytes(t),
            None if j.downloaded > 0 => fmt_bytes(j.downloaded),
            None => "—".into(),
        };
        // Only the numbers that mean something yet.
        let mut nums: Vec<String> = Vec::new();
        if j.total.is_some() || j.status == Status::Done { nums.push(format!("{:.1}%", frac * 100.0)); }
        if size != "—" { nums.push(size); }
        if j.status.is_active() && j.speed > 0.0 { nums.push(fmt_speed(j.speed)); nums.push(fmt_eta(j.eta_secs())); }
        if !nums.is_empty() { ui.add(egui::Label::new(raw(nums.join(" · "), 12.0, p.dim)).truncate()); }
        let mut st = match &j.status { Status::Failed(_) => "failed".to_string(), s => s.label().to_lowercase() };
        if !j.detail.is_empty() { st = format!("{st} · {}", j.detail); }
        ui.add(egui::Label::new(mono(st, 12.0, status_color(p, &j.status))).truncate());
        if let Some(x) = &ex.0 { ui.label(mono(format!("unpacking · {x}"), 11.5, p.blue)); }
        if let Some(x) = &ex.1 { ui.add(egui::Label::new(raw(format!("couldn't unpack: {x}"), 11.5, p.red)).wrap()); }
        if let Status::Failed(e) = &j.status {
            let e = if crate::plat::ANDROID { e.replace("press “solve it here”", "press “open in browser”") } else { e.clone() };
            ui.add(egui::Label::new(raw(e, 11.5, p.red)).wrap());
        }
        if let Some(s) = &j.scan {
            if s.verdict >= Verdict::Caution { ui.add(egui::Label::new(raw(&s.headline, 11.5, verdict_color(p, s.verdict))).wrap()); }
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            match &j.status {
                Status::Queued | Status::Resolving | Status::Downloading | Status::Seeding => {
                    if theme::icon_button(ui, p, Icon::Pause, "Pause") { actions.push(Action::Pause(vec![j.id])); }
                }
                Status::Paused => { if theme::icon_button(ui, p, Icon::Play, "Resume") { actions.push(Action::Resume(vec![j.id])); } }
                Status::Failed(_) => { if theme::icon_button(ui, p, Icon::Retry, "Retry") { actions.push(Action::Resume(vec![j.id])); } }
                Status::Done => {}
            }
            if j.status == Status::Done {
                if pill_button(ui, p, "open", true).clicked() { actions.push(Action::Open(j.output_path())); }
                if crate::plat::ANDROID && pill_button(ui, p, "share", false).clicked() { actions.push(Action::Share(j.output_path())); }
                if theme::icon_button(ui, p, Icon::Shield, "Safety check") { actions.push(Action::ScanJob(j.id)); }
            }
            if j.torrent_files.is_some() && !j.files_confirmed && j.status == Status::Paused && pill_button(ui, p, "choose files", true).clicked() {
                actions.push(Action::PickFiles(j.id));
            }
            if matches!(j.status, Status::Failed(_)) && crate::engine::needs_person(j) && pill_button(ui, p, "open in browser", false).clicked() {
                actions.push(Action::Solve(j.id));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, p, Icon::Close, "Remove") { actions.push(Action::Remove(vec![j.id], format!("“{}”", j.name))); }
            });
        });
    }).response;
    ui.ctx().data_mut(|d| d.insert_temp(rid, frame_resp.rect));
    if let Some(resp) = row_hit {
        if resp.clicked() { actions.push(Action::Select(j.id, true, false)); }
        resp.context_menu(|ui| {
            if ui.button(mono("move to top of queue", 13.0, p.text)).clicked() { actions.push(Action::Move(j.id, true)); ui.close_menu(); }
            if ui.button(mono("copy link", 13.0, p.text)).clicked() { actions.push(Action::Copy(j.source.clone())); ui.close_menu(); }
            if j.status != Status::Done && j.kind != Kind::Torrent && ui.button(mono("start over", 13.0, p.text)).clicked() { actions.push(Action::Restart(j.id)); ui.close_menu(); }
        });
    }
    ui.add_space(6.0);
}
