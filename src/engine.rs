use std::collections::HashSet;
use crate::util;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Osmium is made by hxypa.
#[allow(dead_code)]
pub const AUTHOR: &str = "hxypa";
#[allow(dead_code)]
pub const CREDIT: &str = "osmium by hxypa";

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Default: the app's own name. Many hosts turn away a browser name from something that isn't a browser;
/// `UA` is the fallback for the few that only talk to browsers.
pub const PLAIN_UA: &str = concat!("Osmium/", env!("CARGO_PKG_VERSION"), " (by hxypa; Windows NT 10.0; Win64; x64)");

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Http,
    Ftp,
    Torrent,
    Media,
}

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Http => "HTTP",
            Kind::Ftp => "FTP",
            Kind::Torrent => "Torrent",
            Kind::Media => "Media",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub enum Status {
    Queued,
    Resolving,
    Downloading,
    Paused,
    Seeding,
    Done,
    Failed(String),
}

impl Status {
    pub fn is_active(&self) -> bool {
        matches!(self, Status::Resolving | Status::Downloading)
    }
    pub fn label(&self) -> String {
        match self {
            Status::Queued => "Queued".into(),
            Status::Resolving => "Starting…".into(),
            Status::Downloading => "Downloading".into(),
            Status::Paused => "Paused".into(),
            Status::Seeding => "Seeding".into(),
            Status::Done => "Done".into(),
            Status::Failed(e) => format!("Failed: {e}"),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    pub kind: Kind,
    pub source: String,
    pub name: String,
    pub dir: PathBuf,
    pub package: Option<String>,
    pub status: Status,
    pub downloaded: u64,
    pub total: Option<u64>,
    #[serde(skip)]
    pub speed: f64,
    #[serde(default)]
    pub media_format: MediaFormat,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default)]
    pub cookies: Option<String>,
    #[serde(default)]
    pub file_path: Option<PathBuf>,
    pub added: u64,
    #[serde(skip)]
    pub detail: String,
    /// Connection map for the visualizer: (start, pos, end) as fractions of the file, plus "live".
    #[serde(skip)]
    pub segs: Vec<(f32, f32, f32, bool)>,
    /// Recent speed samples for the sparkline.
    #[serde(skip)]
    pub hist: Vec<f32>,
    #[serde(skip)]
    hist_t: Option<Instant>,
    #[serde(default)]
    pub scan: Option<crate::scan::ScanReport>,
    #[serde(skip)]
    pub scanning: bool,
    /// Per-download speed cap in KB/s (0 = no cap).
    #[serde(default)]
    pub limit_kbps: u64,
    #[serde(default)]
    pub retries: u32,
    /// Failed for now; it starts again by itself in a moment.
    #[serde(skip)]
    pub retry_soon: bool,
    /// Extra request headers a host needs (e.g. a session cookie).
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// Files inside a torrent, for the picker: (path, size, wanted).
    #[serde(default)]
    pub torrent_files: Option<Vec<(String, u64, bool)>>,
    #[serde(default)]
    pub files_confirmed: bool,
    /// Metadata saved after the first magnet lookup, so restarts don't wait for peers again.
    #[serde(default)]
    pub torrent_cache: Option<PathBuf>,
    /// The file address a person unlocked in the solver window; skips the host's pages.
    #[serde(default)]
    pub direct: Option<String>,
    /// The same file on other hosts; used one by one if the current host fails.
    #[serde(default)]
    pub mirrors: Vec<String>,
    /// When the download first started (unix seconds), for average-speed stats.
    #[serde(default)]
    pub started_at: Option<u64>,
}

fn push_hist(j: &mut Job, speed: f64) {
    if j.hist_t.is_some_and(|t| t.elapsed() < Duration::from_millis(450)) { return; }
    j.hist_t = Some(Instant::now());
    j.hist.push(speed as f32);
    if j.hist.len() > 60 { j.hist.remove(0); }
}

impl Job {
    /// The site a download comes from, for stats ("mega.nz", "torrent", …).
    pub fn kind_host(&self) -> String {
        match self.kind {
            Kind::Torrent => "torrent".into(),
            _ => url::Url::parse(&self.source).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| "local".into()),
        }
    }

    /// Still has something to do: running, waiting its turn, or about to try again.
    pub fn working(&self) -> bool {
        self.retry_soon || matches!(self.status, Status::Queued | Status::Resolving | Status::Downloading)
    }

    pub fn progress(&self) -> f32 {
        match self.total {
            Some(t) if t > 0 => (self.downloaded as f64 / t as f64).min(1.0) as f32,
            _ => if self.status == Status::Done { 1.0 } else { 0.0 },
        }
    }
    pub fn eta_secs(&self) -> f64 {
        match self.total {
            Some(t) if self.speed > 1.0 && t > self.downloaded => (t - self.downloaded) as f64 / self.speed,
            _ => 0.0,
        }
    }
    /// Where this job's output lives (file, or folder for torrents/media).
    pub fn output_path(&self) -> PathBuf {
        self.file_path.clone().unwrap_or_else(|| self.dir.clone())
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum MediaFormat {
    #[default]
    Best,
    P2160,
    P1080,
    P720,
    P480,
    AudioMp3,
    AudioBest,
}

impl MediaFormat {
    pub const ALL: [MediaFormat; 7] = [
        MediaFormat::Best, MediaFormat::P2160, MediaFormat::P1080, MediaFormat::P720,
        MediaFormat::P480, MediaFormat::AudioMp3, MediaFormat::AudioBest,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            MediaFormat::Best => "Best video + audio",
            MediaFormat::P2160 => "Up to 4K",
            MediaFormat::P1080 => "Up to 1080p",
            MediaFormat::P720 => "Up to 720p",
            MediaFormat::P480 => "Up to 480p",
            MediaFormat::AudioMp3 => "Audio only (MP3)",
            MediaFormat::AudioBest => "Audio only (original)",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    pub max_active: usize,
    pub connections: usize,
    pub speed_limit_kbps: u64,
    pub clipboard_watch: bool,
    pub bridge_port: u16,
    pub ytdlp_path: Option<PathBuf>,
    pub seed_after_download: bool,
    pub torrent_listen_port: u16,
    pub default_media_format: MediaFormat,
    pub theme: Theme,
    pub opacity: f32,
    pub frosted: bool,
    /// Look: how strong the gold/blue accents are (0 = pure black and white).
    pub accent_strength: f32,
    pub accent_a: [u8; 3],
    pub accent_b: [u8; 3],
    /// The faint coloured glow behind the window.
    pub backdrop: bool,
    /// Accent tint on a few buttons when the pointer is over them.
    pub hover_accents: bool,
    /// A font name from the list, or a path to a .ttf/.otf file.
    pub font: String,
    /// Text and controls size (1.0 = normal).
    pub ui_zoom: f32,
    /// Corner roundness (1.0 = normal, 0 = square).
    pub roundness: f32,
    /// How the app's own words are written: "lower", "title" or "sentence".
    pub text_case: String,
    /// Your own base colours (None = Osmium's): background and text, for each mode.
    pub dark_bg: Option<[u8; 3]>,
    pub dark_ink: Option<[u8; 3]>,
    pub light_bg: Option<[u8; 3]>,
    pub light_ink: Option<[u8; 3]>,
    /// Folders you saved to recently (newest first), offered in "add links".
    pub recent_dirs: Vec<String>,
    /// Bumped when a default changes, so older settings files pick up the new default once.
    #[serde(default)]
    pub look_version: u32,
    pub vt_api_key: String,
    pub vt_upload: bool,
    pub auto_scan: bool,
    pub seen_guide: bool,
    /// "Turtle mode": a second, lower speed limit you can switch on or schedule.
    pub alt_limit_kbps: u64,
    pub alt_enabled: bool,
    pub alt_scheduled: bool,
    pub alt_from_hour: u32,
    pub alt_to_hour: u32,
    /// Which days slow mode's schedule applies (Monday first).
    pub alt_days: [bool; 7],
    /// The welcome setup has been completed.
    #[serde(default)]
    pub setup_done: bool,
    pub auto_extract: bool,
    pub delete_archives_after_extract: bool,
    /// After a good extract: "ask", "keep" or "delete" (to the Recycle Bin) the archive files.
    pub archive_cleanup: String,
    pub sevenzip_path: Option<PathBuf>,
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    pub start_with_os: bool,
    pub notifications: bool,
    pub auto_retry: u32,
    /// Lines like "1fichier.com=1" — max connections per file for that site.
    pub host_limits: String,
    /// Ask which files to download when a torrent has several.
    pub torrent_pick_files: bool,
    /// Stop seeding at this upload/download ratio (0 = keep seeding).
    pub seed_ratio: f32,
    pub explorer_menu: bool,
    pub default_handler: bool,
    /// GitHub "owner/name" to check for new Osmium releases.
    pub update_repo: String,
    pub auto_update_tools: bool,
    /// Install new Osmium versions by itself when nothing is downloading.
    pub auto_install_updates: bool,
    pub tools_checked: u64,
    /// Where to fetch shared host rules from (raw hosts.json URL). Empty = local rules only.
    pub rules_url: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhenDone {
    #[default]
    Nothing,
    OpenFolder,
    Tray,
    Quit,
    Sleep,
    Shutdown,
}

impl WhenDone {
    pub const ALL: [WhenDone; 6] = [WhenDone::Nothing, WhenDone::OpenFolder, WhenDone::Tray, WhenDone::Quit, WhenDone::Sleep, WhenDone::Shutdown];
    pub fn label(&self) -> &'static str {
        match self {
            WhenDone::Nothing => "do nothing",
            WhenDone::OpenFolder => "open folder",
            WhenDone::Tray => "hide to tray",
            WhenDone::Quit => "quit osmium",
            WhenDone::Sleep => "sleep pc",
            WhenDone::Shutdown => "shut down pc",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Default for Settings {
    fn default() -> Self {
        let base = crate::plat::downloads_dir().or_else(dirs::download_dir).or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
        Settings {
            download_dir: base.join("Osmium"),
            max_active: 4,
            connections: 8,
            speed_limit_kbps: 0,
            clipboard_watch: true,
            bridge_port: 52525,
            ytdlp_path: None,
            seed_after_download: false,
            torrent_listen_port: 42069,
            default_media_format: MediaFormat::Best,
            theme: Theme::Dark,
            opacity: 0.9,
            accent_strength: 1.0,
            accent_a: [196, 176, 118],
            accent_b: [116, 142, 176],
            backdrop: true,
            hover_accents: true,
            font: "Consolas".into(),
            ui_zoom: 1.0,
            roundness: 1.0,
            text_case: "title".into(),
            dark_bg: None,
            dark_ink: None,
            light_bg: None,
            light_ink: None,
            recent_dirs: Vec::new(),
            look_version: 2,
            frosted: true,
            vt_api_key: String::new(),
            vt_upload: false,
            auto_scan: true,
            seen_guide: false,
            alt_limit_kbps: 1024,
            alt_enabled: false,
            alt_scheduled: false,
            alt_from_hour: 9,
            alt_to_hour: 18,
            alt_days: [true; 7],
            setup_done: false,
            auto_extract: true,
            delete_archives_after_extract: false,
            archive_cleanup: "ask".into(),
            sevenzip_path: None,
            close_to_tray: true,
            minimize_to_tray: false,
            start_with_os: false,
            notifications: true,
            auto_retry: 3,
            host_limits: "1fichier.com=1\nmega.nz=1\ndatanodes.to=2\ngofile.io=4".into(),
            rules_url: "https://raw.githubusercontent.com/hxypa/osmium/main/host-rules/hosts.json".into(),
            torrent_pick_files: true,
            seed_ratio: 1.0,
            explorer_menu: false,
            default_handler: false,
            update_repo: "hxypa/osmium".into(),
            auto_update_tools: true,
            auto_install_updates: true,
            tools_checked: 0,
        }
    }
}

/// Where settings and state live. Portable mode: put an empty `portable.txt` next to Osmium.exe
/// and everything is kept in a `data` folder beside it (great for USB sticks).
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let d = DIR.get_or_init(|| {
        // Tests never touch the real list or settings.
        if cfg!(test) { return std::env::temp_dir().join(format!("osmium-tests-{}", std::process::id())); }
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            if exe_dir.join("portable.txt").exists() || exe_dir.join("osmium.portable").exists() {
                return exe_dir.join("data");
            }
        }
        if let Some(d) = crate::plat::data_dir() { return d; }
        dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Osmium")
    }).clone();
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn is_portable() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("portable.txt").exists() || d.join("osmium.portable").exists())).unwrap_or(false)
}

/// One finished download, kept for history, stats and duplicate warnings.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct HistoryEntry {
    pub name: String,
    pub source: String,
    /// Site it came from ("youtube.com", "torrent", …).
    pub host: String,
    pub size: u64,
    pub path: PathBuf,
    /// Unix seconds.
    pub finished: u64,
    /// How long it took, in seconds (0 if unknown).
    pub secs: u64,
}

fn load_history() -> Vec<HistoryEntry> {
    std::fs::read_to_string(data_dir().join("history.jsonl")).unwrap_or_default()
        .lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// One entry in the sidebar's sponsor card, read from ads/ads.json in the project on GitHub.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Ad {
    /// Small label above the card, e.g. "sponsored" or "affiliate".
    pub label: String,
    pub title: String,
    pub text: String,
    /// Where the card leads (https only).
    pub url: String,
    /// Button text, e.g. "learn more".
    pub button: String,
}

/// Archive files that were extracted successfully and could now be deleted.
#[derive(Clone, Debug)]
pub struct CleanupOffer {
    pub title: String,
    pub files: Vec<PathBuf>,
    pub bytes: u64,
    pub out: PathBuf,
}

/// A request to add one or more links.
#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub struct AddRequest {
    pub links: Vec<String>,
    pub package: Option<String>,
    pub dir: Option<PathBuf>,
    pub media_format: Option<MediaFormat>,
    pub force_media: bool,
    pub paused: bool,
    /// Leave out links you've already downloaded before.
    pub skip_known: bool,
    pub referer: Option<String>,
    pub cookies: Option<String>,
    pub filename: Option<String>,
    /// The browser's own name, sent with its cookies: sites that checked the browser expect the same one.
    pub user_agent: Option<String>,
}

pub fn classify(link: &str, force_media: bool) -> Option<Kind> {
    let l = link.trim();
    let lower = l.to_ascii_lowercase();
    if lower.starts_with("magnet:?") {
        return Some(Kind::Torrent);
    }
    if lower.starts_with("ftp://") {
        return Some(Kind::Ftp);
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if force_media { return Some(Kind::Media); }
        let path_lower = url::Url::parse(l).map(|u| u.path().to_ascii_lowercase()).unwrap_or_default();
        if path_lower.ends_with(".torrent") {
            return Some(Kind::Torrent);
        }
        if crate::media::is_media_site(l) {
            return Some(Kind::Media);
        }
        return Some(Kind::Http);
    }
    if lower.ends_with(".torrent") && Path::new(l).is_file() {
        return Some(Kind::Torrent);
    }
    None
}

/// Pulls every link-looking token out of pasted text.
pub fn extract_links(text: &str) -> Vec<String> {
    let re = regex::Regex::new(r#"(?i)(magnet:\?[^\s"'<>]+|(?:https?|ftp)://[^\s"'<>]+)"#).unwrap();
    let mut out: Vec<String> = Vec::new();
    for m in re.find_iter(text) {
        let s = m.as_str().trim_end_matches([')', ',', ';', ']']).to_string();
        if !out.contains(&s) { out.push(s); }
    }
    // Local .torrent paths, one per line
    for line in text.lines() {
        let t = line.trim().trim_matches('"');
        if t.to_ascii_lowercase().ends_with(".torrent") && Path::new(t).is_file() && !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn suggest_package(links: &[String]) -> Option<String> {
    // Only group links that are clearly parts of one release (same base name, e.g. Game.part01/02.rar).
    let names: Vec<String> = links.iter()
        .filter(|l| classify(l, false) == Some(Kind::Http))
        .filter_map(|l| util::filename_from_fragment(l).or_else(|| util::filename_from_url(l)))
        .filter(|n| n.contains('.'))
        .collect();
    // The same file from two hosts is a mirror, not a package: need at least two different files.
    let distinct: HashSet<&String> = names.iter().collect();
    if distinct.len() < 2 { return None; }
    let names: Vec<String> = names.iter().map(|n| util::package_name_from_file(n)).collect();
    let first = names[0].clone();
    if first == "download" || first.len() < 2 { return None; }
    let same = names.iter().filter(|n| **n == first).count();
    if same == names.len() { Some(first) } else { None }
}

struct Meter {
    last_t: Instant,
    last_b: u64,
    ema: f64,
}

/// Handle given to a running job for reporting progress.
pub struct JobCtl {
    pub engine: Arc<Engine>,
    pub id: u64,
    pub token: CancellationToken,
    meter: Mutex<Meter>,
}

impl JobCtl {
    pub fn job(&self) -> Option<Job> {
        self.engine.get(self.id)
    }
    pub fn update(&self, f: impl FnOnce(&mut Job)) {
        self.engine.update(self.id, f);
    }
    pub fn set_status(&self, s: Status) {
        if self.token.is_cancelled() { return; }
        if s == Status::Seeding { self.engine.ended.store(true, Ordering::Relaxed); }
        self.update(|j| j.status = s);
    }
    pub fn set_detail(&self, d: impl Into<String>) {
        let d = d.into();
        self.update(|j| j.detail = d);
    }
    /// Report bytes done; speed is measured here.
    pub fn progress(&self, downloaded: u64, total: Option<u64>) {
        let speed = {
            let mut m = self.meter.lock();
            let dt = m.last_t.elapsed().as_secs_f64();
            if downloaded < m.last_b {
                m.last_b = downloaded;
                m.last_t = Instant::now();
            } else if dt >= 0.5 {
                let inst = (downloaded - m.last_b) as f64 / dt;
                m.ema = if m.ema == 0.0 { inst } else { 0.5 * inst + 0.5 * m.ema };
                m.last_b = downloaded;
                m.last_t = Instant::now();
            }
            m.ema
        };
        self.update(|j| {
            j.downloaded = downloaded;
            if total.is_some() { j.total = total; }
            j.speed = speed;
            push_hist(j, speed);
        });
    }
    pub fn progress_with_speed(&self, downloaded: u64, total: Option<u64>, speed: f64) {
        self.update(|j| {
            j.downloaded = downloaded;
            if total.is_some() { j.total = total; }
            j.speed = speed;
            push_hist(j, speed);
        });
    }
}

/// Simple global token bucket shared by HTTP workers. 0 = unlimited.
pub struct RateLimiter {
    pub bytes_per_sec: AtomicU64,
    state: Mutex<(Instant, f64)>,
}

impl RateLimiter {
    pub fn new(bps: u64) -> Self {
        RateLimiter { bytes_per_sec: AtomicU64::new(bps), state: Mutex::new((Instant::now(), 0.0)) }
    }
    pub async fn acquire(&self, n: usize) {
        let lim = self.bytes_per_sec.load(Ordering::Relaxed) as f64;
        if lim <= 0.0 { return; }
        let wait = {
            let mut s = self.state.lock();
            let el = s.0.elapsed().as_secs_f64();
            s.0 = Instant::now();
            s.1 = (s.1 + el * lim).min(lim);
            s.1 -= n as f64;
            if s.1 < 0.0 { -s.1 / lim } else { 0.0 }
        };
        if wait > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(wait.min(5.0))).await;
        }
    }
}

pub struct Engine {
    jobs: Mutex<Vec<Job>>,
    pub settings: Mutex<Settings>,
    pub rt: tokio::runtime::Handle,
    running: Mutex<HashMap<u64, CancellationToken>>,
    next_id: AtomicU64,
    pub client: reqwest::Client,
    pub limiter: RateLimiter,
    dirty: AtomicBool,
    /// Something ran to its end since "when done" last looked. Pausing by hand doesn't count.
    ended: AtomicBool,
    /// What each file on disk holds, so only changes are written. Also keeps saves apart.
    saved: Mutex<HashMap<&'static str, Vec<u8>>>,
    pub repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    pub bridge_status: Mutex<String>,
    pub torrent: crate::torrent::TorrentState,
    pub ytdlp_status: Mutex<String>,
    pub pending_focus: Mutex<bool>,
    pub speed_hist: Mutex<std::collections::VecDeque<f32>>,
    pub pkg_scans: Mutex<HashMap<PathBuf, crate::scan::ScanReport>>,
    pub scanning_paths: Mutex<std::collections::HashSet<PathBuf>>,
    pub manual_scan: Mutex<Option<crate::scan::ScanReport>>,
    pub session_bytes: AtomicU64,
    pub when_done: Mutex<WhenDone>,
    pub pending_quit: AtomicBool,
    pub open_report: AtomicBool,
    pub extracting: Mutex<HashMap<PathBuf, String>>,
    pub extract_errors: Mutex<HashMap<PathBuf, String>>,
    /// Extracted archives waiting for "delete the leftovers?"
    pub cleanup_offers: Mutex<Vec<CleanupOffer>>,
    pub update_available: Mutex<Option<crate::update::Available>>,
    pub update_error: Mutex<Option<String>>,
    /// Wakes the updater early (after a manual "check for updates now").
    pub update_wake: tokio::sync::Notify,
    pub ads: Mutex<Vec<Ad>>,
    pub history: Mutex<Vec<HistoryEntry>>,
    pub rules_status: Mutex<String>,
}

impl Engine {
    pub fn new(rt: tokio::runtime::Handle) -> Arc<Self> {
        let dd = data_dir();
        let mut settings: Settings = util::read_saved(&dd.join("settings.json")).unwrap_or_default();
        // Settings saved by older versions left these blank, which turned updates off for good.
        let defaults = Settings::default();
        if settings.update_repo.trim().is_empty() { settings.update_repo = defaults.update_repo; }
        if settings.rules_url.trim().is_empty() { settings.rules_url = defaults.rules_url; }
        if settings.look_version < 2 { settings.text_case = "title".into(); settings.look_version = 2; }
        if settings.delete_archives_after_extract { settings.archive_cleanup = "delete".into(); settings.delete_archives_after_extract = false; }
        let mut jobs: Vec<Job> = util::read_saved(&dd.join("jobs.json")).unwrap_or_default();
        for j in jobs.iter_mut() {
            match j.status {
                Status::Resolving | Status::Downloading => j.status = Status::Queued,
                Status::Seeding => j.status = Status::Done,
                _ => {}
            }
        }
        let next = jobs.iter().map(|j| j.id).max().unwrap_or(0) + 1;
        let client = reqwest::Client::builder()
            .user_agent(PLAIN_UA)
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(25))
            .redirect(reqwest::redirect::Policy::limited(15));
        // Android: check certificates against the standard (Mozilla) list built into Osmium,
        // since the system checker needs extra Java parts.
        #[cfg(target_os = "android")]
        let client = client.tls_certs_only(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().filter_map(|c| reqwest::Certificate::from_der(c).ok()));
        let client = client.build().expect("http client");
        let limit = if settings.alt_enabled { settings.alt_limit_kbps } else { settings.speed_limit_kbps } * 1024;
        Arc::new(Engine {
            jobs: Mutex::new(jobs),
            settings: Mutex::new(settings),
            rt,
            running: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(next),
            client,
            limiter: RateLimiter::new(limit),
            dirty: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            saved: Mutex::new(HashMap::new()),
            repaint: Mutex::new(None),
            bridge_status: Mutex::new("starting…".into()),
            torrent: Default::default(),
            ytdlp_status: Mutex::new(String::new()),
            pending_focus: Mutex::new(false),
            speed_hist: Mutex::new(std::collections::VecDeque::from(vec![0.0; 96])),
            pkg_scans: Mutex::new(std::fs::read(dd.join("scans.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()),
            scanning_paths: Mutex::new(Default::default()),
            manual_scan: Mutex::new(None),
            session_bytes: AtomicU64::new(0),
            when_done: Mutex::new(WhenDone::Nothing),
            pending_quit: AtomicBool::new(false),
            open_report: AtomicBool::new(false),
            extracting: Mutex::new(HashMap::new()),
            extract_errors: Mutex::new(HashMap::new()),
            cleanup_offers: Mutex::new(Vec::new()),
            update_available: Mutex::new(None),
            update_error: Mutex::new(None),
            update_wake: tokio::sync::Notify::new(),
            ads: Mutex::new(Vec::new()),
            history: Mutex::new(load_history()),
            rules_status: Mutex::new(String::new()),
        })
    }

    /// Starts the scheduler, autosave and browser bridge.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        self.rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(300));
            loop {
                tick.tick().await;
                me.schedule();
            }
        });
        let me = self.clone();
        self.rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(2));
            loop {
                tick.tick().await;
                if me.dirty.swap(false, Ordering::Relaxed) {
                    me.save();
                }
                me.request_repaint();
            }
        });
        let me = self.clone();
        self.rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(250));
            let mut quiet = 0u32;
            loop {
                tick.tick().await;
                me.limiter.bytes_per_sec.store(me.effective_limit_kbps() * 1024, Ordering::Relaxed);
                quiet = if me.busy() || !me.scanning_paths.lock().is_empty() { 0 } else { quiet + 1 };
                // Two quiet seconds: unpacking and checking start a moment after a download ends.
                if quiet >= 8 && me.ended.swap(false, Ordering::Relaxed) { me.run_when_done(); }
                let sp = me.total_speed();
                me.session_bytes.fetch_add((sp / 4.0) as u64, Ordering::Relaxed);
                let mut h = me.speed_hist.lock();
                h.push_back(sp as f32);
                while h.len() > 96 { h.pop_front(); }
            }
        });
        let me = self.clone();
        self.rt.spawn(async move { crate::server::run(me).await });
        // Housekeeping: old exe after an update, shared host rules, new releases, yt-dlp.
        crate::update::cleanup_old();
        let rules_file = data_dir().join("hosts.json");
        if !rules_file.exists() { let _ = std::fs::write(&rules_file, crate::hosters::rules::EXAMPLE); }
        let me = self.clone();
        self.rt.spawn(async move {
            me.refresh_rules().await;
            crate::update::refresh_tools(&me).await;
        });
        self.rt.spawn(crate::update::auto_loop(self.clone()));
        // Sponsor card entries: refreshed every few hours, so they can change without an update.
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                me.refresh_ads().await;
                tokio::time::sleep(std::time::Duration::from_secs(4 * 3600)).await;
            }
        });
        let me = self.clone();
        self.rt.spawn(async move {
            let s = crate::media::status_line(&me).await;
            *me.ytdlp_status.lock() = s;
        });
    }

    pub fn request_repaint(&self) {
        if let Some(f) = self.repaint.lock().as_ref() { f(); }
    }

    pub fn save(&self) {
        let dd = data_dir();
        let mut saved = self.saved.lock();
        let mut put = |name: &'static str, b: serde_json::Result<Vec<u8>>| {
            let Ok(b) = b else { return };
            if saved.get(name) != Some(&b) && util::replace_file(&dd.join(name), &b).is_ok() {
                saved.insert(name, b);
            }
        };
        let jobs = self.jobs.lock().clone();
        put("jobs.json", serde_json::to_vec_pretty(&jobs));
        let scans = serde_json::to_vec(&*self.pkg_scans.lock());
        put("scans.json", scans);
        let settings = self.settings.lock().clone();
        put("settings.json", serde_json::to_vec_pretty(&settings));
    }

    /// The global cap right now: turtle mode (manual or scheduled) wins over the normal limit.
    pub fn effective_limit_kbps(&self) -> u64 {
        let s = self.settings.lock();
        if self.alt_active_with(&s) { s.alt_limit_kbps } else { s.speed_limit_kbps }
    }

    pub fn alt_active(&self) -> bool {
        let s = self.settings.lock();
        self.alt_active_with(&s)
    }

    fn alt_active_with(&self, s: &Settings) -> bool {
        if s.alt_enabled { return true; }
        if !s.alt_scheduled { return false; }
        use chrono::{Datelike, Timelike};
        let now = chrono::Local::now();
        if !s.alt_days[now.weekday().num_days_from_monday() as usize] { return false; }
        let h = now.hour();
        let (a, b) = (s.alt_from_hour % 24, s.alt_to_hour % 24);
        if a <= b { h >= a && h < b } else { h >= a || h < b }
    }

    fn run_when_done(self: &Arc<Self>) {
        let action = std::mem::take(&mut *self.when_done.lock());
        match action {
            WhenDone::Nothing => {}
            WhenDone::OpenFolder => util::reveal(&self.settings.lock().download_dir),
            WhenDone::Tray => crate::tray::hide(),
            WhenDone::Quit => {
                self.pending_quit.store(true, Ordering::Relaxed);
                if crate::tray::HIDDEN.load(Ordering::Relaxed) { self.save(); std::process::exit(0); }
            }
            WhenDone::Sleep => {
                #[cfg(windows)]
                { let _ = std::process::Command::new("rundll32.exe").args(["powrprof.dll,SetSuspendState", "0,1,0"]).spawn(); }
                #[cfg(not(windows))]
                { let _ = std::process::Command::new("systemctl").arg("suspend").spawn(); }
            }
            WhenDone::Shutdown => {
                // 60 s grace period; `shutdown /a` cancels it.
                #[cfg(windows)]
                { let _ = std::process::Command::new("shutdown").args(["/s", "/t", "60", "/c", "Osmium: downloads finished. Run 'shutdown /a' to cancel."]).spawn(); }
                #[cfg(not(windows))]
                { let _ = std::process::Command::new("shutdown").args(["-h", "+1"]).spawn(); }
            }
        }
        self.request_repaint();
    }

    pub async fn refresh_ads(&self) {
        let repo = self.settings.lock().update_repo.trim().trim_matches('/').to_string();
        if repo.is_empty() { return; }
        let url = format!("https://raw.githubusercontent.com/{repo}/main/ads/ads.json");
        let Ok(r) = self.client.get(&url).send().await else { return };
        let Ok(v) = r.error_for_status() else { return };
        #[derive(Deserialize)]
        struct File { #[serde(default)] ads: Vec<Ad> }
        if let Ok(f) = v.json::<File>().await {
            let ads: Vec<Ad> = f.ads.into_iter()
                .filter(|a| !a.title.trim().is_empty() && (a.url.is_empty() || a.url.starts_with("https://")))
                .map(|mut a| { a.title = util::clip(&a.title, 60); a.text = util::clip(&a.text, 160); a.label = util::clip(&a.label, 20); a.button = util::clip(&a.button, 20); a })
                .take(10).collect();
            *self.ads.lock() = ads;
            self.request_repaint();
        }
    }

    pub async fn refresh_rules(&self) {
        let url = self.settings.lock().rules_url.trim().to_string();
        let msg = if url.is_empty() {
            format!("{} local rule(s)", crate::hosters::rules::reload())
        } else {
            match crate::hosters::rules::update_remote(&self.client, &url).await {
                Ok(n) => format!("{n} rule(s), updated"),
                Err(e) => format!("{} rule(s); update failed: {}", crate::hosters::rules::reload(), short_err(&e)),
            }
        };
        *self.rules_status.lock() = msg;
        self.request_repaint();
    }

    /// Per-site connection cap from settings.
    pub fn host_limit(&self, link: &str) -> Option<usize> {
        let host = crate::hosters::host_of(link);
        let s = self.settings.lock();
        s.host_limits.lines().filter_map(|l| {
            let (d, n) = l.split_once('=')?;
            let d = d.trim().to_ascii_lowercase();
            if crate::hosters::host_is(&host, &d) { n.trim().parse().ok() } else { None }
        }).min()
    }

    /// Replace a folder/list entry with one download per file, grouped as a package.
    pub fn expand(&self, id: u64, folder: Option<String>, items: Vec<crate::hosters::Item>) {
        let Some(job) = self.get(id) else { return };
        let (package, base) = match &job.package {
            Some(p) => (Some(p.clone()), job.dir.parent().map(|d| d.to_path_buf()).unwrap_or(job.dir.clone())),
            None => (folder.or_else(|| Some("folder".into())), job.dir.clone()),
        };
        let links: Vec<String> = items.iter().map(|i| i.link.clone()).collect();
        // Remove the folder entry first so the duplicate check doesn't trip.
        self.jobs.lock().retain(|j| j.id != id);
        let (added, _) = self.add(AddRequest {
            links,
            package,
            dir: Some(base),
            media_format: Some(job.media_format),
            paused: false,
            referer: job.referer.clone(),
            cookies: job.cookies.clone(),
            ..Default::default()
        });
        // Carry over names and headers the folder listing told us about.
        let mut jobs = self.jobs.lock();
        let n = jobs.len();
        for j in jobs[n.saturating_sub(added)..].iter_mut() {
            if let Some(it) = items.iter().find(|i| i.link == j.source) {
                if let Some(name) = &it.name { j.name = name.clone(); }
                j.headers = it.headers.clone();
            }
        }
        drop(jobs);
        self.mark_dirty();
        self.request_repaint();
    }

    /// Save the picked torrent files and start downloading.
    pub fn confirm_files(&self, id: u64, wanted: Vec<bool>) {
        self.update(id, |j| {
            if let Some(files) = j.torrent_files.as_mut() {
                for (f, w) in files.iter_mut().zip(wanted) { f.2 = w; }
            }
            j.files_confirmed = true;
            j.detail.clear();
            j.status = Status::Queued;
        });
    }

    pub fn set_job_limit(&self, id: u64, kbps: u64) {
        self.update(id, |j| j.limit_kbps = kbps);
    }

    /// Queue order: queued jobs start top to bottom.
    pub fn move_job(&self, id: u64, to_top: bool) {
        let mut jobs = self.jobs.lock();
        if let Some(i) = jobs.iter().position(|j| j.id == id) {
            let j = jobs.remove(i);
            if to_top { jobs.insert(0, j); } else { jobs.push(j); }
        }
        drop(jobs);
        self.mark_dirty();
    }

    pub fn apply_settings(&self, s: Settings) {
        {
            let old = self.settings.lock().clone();
            if s.start_with_os != old.start_with_os { crate::tray::set_autostart(s.start_with_os); }
            if s.explorer_menu != old.explorer_menu { crate::win::set_explorer_scan(s.explorer_menu); }
            if s.default_handler != old.default_handler { crate::win::set_default_handler(s.default_handler); }
        }
        *self.settings.lock() = s;
        self.save();
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Folders already claimed by other downloads (used to keep torrents out of package folders).
    pub fn claimed_dirs(&self, except: u64) -> Vec<PathBuf> {
        self.jobs.lock().iter().filter(|j| j.id != except).flat_map(|j| {
            let mut v = Vec::new();
            if j.package.is_some() { v.push(j.dir.clone()); }
            if let Some(f) = &j.file_path { v.push(f.clone()); }
            v
        }).collect()
    }

    pub fn snapshot(&self) -> Vec<Job> {
        self.jobs.lock().clone()
    }

    pub fn get(&self, id: u64) -> Option<Job> {
        self.jobs.lock().iter().find(|j| j.id == id).cloned()
    }

    pub fn update(&self, id: u64, f: impl FnOnce(&mut Job)) {
        if let Some(j) = self.jobs.lock().iter_mut().find(|j| j.id == id) {
            f(j);
        }
        self.mark_dirty();
    }

    /// Adds links; returns (number added, list of rejected inputs).
    pub fn add(&self, req: AddRequest) -> (usize, Vec<String>) {
        let settings = self.settings.lock().clone();
        let base = req.dir.clone().unwrap_or(settings.download_dir.clone());
        let package = req
            .package
            .clone()
            .or_else(|| suggest_package(&req.links))
            .map(|p| util::sanitize_filename(p.trim()))
            .filter(|p| !p.is_empty() && p != "download");
        // A package gets its own folder. Reuse it when adding more links to the same package,
        // but never share it with a different package or a torrent of the same name.
        let dir = match &package {
            Some(p) => {
                let jobs = self.jobs.lock();
                let mut n = 1;
                loop {
                    let name = if n == 1 { p.clone() } else { format!("{p} ({n})") };
                    let cand = base.join(&name);
                    let same_pkg = jobs.iter().any(|j| j.dir == cand && j.package.as_deref() == Some(p.as_str()));
                    let taken = jobs.iter().any(|j| j.dir == cand || j.file_path.as_deref() == Some(cand.as_path()))
                        || std::fs::read_dir(&cand).map(|mut r| r.next().is_some()).unwrap_or(false);
                    if same_pkg || !taken { break cand; }
                    n += 1;
                }
            }
            None => base,
        };
        let fmt = req.media_format.unwrap_or(settings.default_media_format);
        let mut added = 0;
        let mut rejected = Vec::new();
        let mut new_jobs = Vec::new();
        {
            let existing = self.jobs.lock();
            for link in &req.links {
                let link = link.trim().to_string();
                if link.is_empty() { continue; }
                let Some(kind) = classify(&link, req.force_media) else {
                    rejected.push(link);
                    continue;
                };
                // Skip exact duplicates that are still pending in the same folder.
                if existing.iter().any(|j| j.source == link && j.dir == dir && j.status != Status::Done) {
                    rejected.push(format!("{link} (already in list)"));
                    continue;
                }
                // (The list is already locked here, so check it directly rather than through `known`.)
                if req.skip_known && (self.history.lock().iter().any(|h| h.source == link)
                    || existing.iter().any(|j| j.source == link && j.status == Status::Done)) {
                    rejected.push(format!("{link} (downloaded before)"));
                    continue;
                }
                // The same file listed on several hosts: keep one download, the rest are fallbacks.
                if kind == Kind::Http {
                    if let Some(name) = util::filename_from_fragment(&link).or_else(|| util::filename_from_url(&link)).filter(|n| n.contains('.')) {
                        if let Some(first) = new_jobs.iter_mut().find(|j: &&mut Job| j.kind == Kind::Http && j.name.eq_ignore_ascii_case(&name)) {
                            first.mirrors.push(link);
                            continue;
                        }
                    }
                }
                let name = match kind {
                    Kind::Torrent if link.starts_with("magnet:") => magnet_name(&link).unwrap_or_else(|| "Magnet link".into()),
                    Kind::Torrent => Path::new(&link).file_name().map(|s| s.to_string_lossy().to_string())
                        .or_else(|| util::filename_from_url(&link)).unwrap_or_else(|| "Torrent".into()),
                    Kind::Media => link.clone(),
                    _ => req.filename.clone().filter(|_| req.links.len() == 1)
                        .or_else(|| util::filename_from_fragment(&link))
                        .or_else(|| util::filename_from_url(&link))
                        .unwrap_or_else(|| link.clone()),
                };
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                new_jobs.push(Job {
                    id,
                    kind,
                    source: link,
                    name,
                    dir: dir.clone(),
                    package: package.clone(),
                    status: if req.paused { Status::Paused } else { Status::Queued },
                    downloaded: 0,
                    total: None,
                    speed: 0.0,
                    media_format: fmt,
                    referer: req.referer.clone(),
                    cookies: req.cookies.clone(),
                    file_path: None,
                    added: util::now_secs(),
                    detail: String::new(),
                    segs: Vec::new(),
                    hist: Vec::new(),
                    hist_t: None,
                    scan: None,
                    scanning: false,
                    limit_kbps: 0,
                    retries: 0,
                    retry_soon: false,
                    headers: req.user_agent.iter().filter(|_| req.cookies.is_some()).map(|u| ("User-Agent".to_string(), u.clone())).collect(),
                    torrent_files: None,
                    direct: None,
                    mirrors: Vec::new(),
                    started_at: None,
                    files_confirmed: false,
                    torrent_cache: None,
                });
                added += 1;
            }
        }
        // A local .torrent file is copied into the app's data folder so it survives the original being deleted.
        for j in new_jobs.iter_mut() {
            if j.kind == Kind::Torrent && Path::new(&j.source).is_file() {
                let tdir = data_dir().join("torrents");
                let _ = std::fs::create_dir_all(&tdir);
                let dest = tdir.join(format!("{}.torrent", j.id));
                if std::fs::copy(&j.source, &dest).is_ok() {
                    j.source = dest.to_string_lossy().to_string();
                }
            }
        }
        self.jobs.lock().extend(new_jobs);
        self.mark_dirty();
        self.request_repaint();
        (added, rejected)
    }

    fn schedule(self: &Arc<Self>) {
        let max = self.settings.lock().max_active.max(1);
        let to_start: Vec<u64> = {
            let mut jobs = self.jobs.lock();
            let running = self.running.lock();
            let active = jobs.iter().filter(|j| j.status.is_active()).count();
            let mut ids = Vec::new();
            let mut slots = max.saturating_sub(active);
            for j in jobs.iter_mut() {
                if slots == 0 { break; }
                if j.status == Status::Queued && !running.contains_key(&j.id) {
                    j.status = Status::Resolving;
                    if j.started_at.is_none() { j.started_at = Some(util::now_secs()); }
                    ids.push(j.id);
                    slots -= 1;
                }
            }
            ids
        };
        for id in to_start {
            self.spawn_job(id);
        }
    }

    fn spawn_job(self: &Arc<Self>, id: u64) {
        let token = CancellationToken::new();
        self.running.lock().insert(id, token.clone());
        let ctl = Arc::new(JobCtl {
            engine: self.clone(),
            id,
            token: token.clone(),
            meter: Mutex::new(Meter { last_t: Instant::now(), last_b: 0, ema: 0.0 }),
        });
        let me = self.clone();
        self.rt.spawn(async move {
            let kind = ctl.job().map(|j| j.kind);
            let res = match kind {
                Some(Kind::Http) => crate::http::run(&ctl).await,
                Some(Kind::Ftp) => crate::ftp::run(&ctl).await,
                Some(Kind::Torrent) => crate::torrent::run(&ctl).await,
                Some(Kind::Media) => crate::media::run(&ctl).await,
                None => Ok(()),
            };
            me.running.lock().remove(&id);
            if !token.is_cancelled() {
                match res {
                    Ok(()) => {
                        me.update(id, |j| {
                            j.status = Status::Done;
                            j.speed = 0.0;
                            if let Some(t) = j.total { j.downloaded = t; }
                            j.detail.clear();
                            j.segs.clear();
                        });
                        if let Some(j) = me.get(id) {
                            me.ended.store(true, Ordering::Relaxed);
                            let pkg_done = j.package.as_ref().is_some_and(|p| me.jobs.lock().iter().filter(|x| x.package.as_ref() == Some(p)).all(|x| x.status == Status::Done));
                            if j.package.is_none() { crate::tray::notify(&me, "Download finished", &j.name); }
                            else if pkg_done { crate::tray::notify(&me, "Package finished", j.package.as_deref().unwrap_or("")); }
                        }
                        me.update(id, |j| j.retries = 0);
                        if let Some(j) = me.get(id) { me.record_history(&j); }
                        if me.settings.lock().auto_scan { me.after_done(id); }
                    }
                    Err(e) if format!("{e}") == crate::torrent::AWAIT_FILES => {
                        me.update(id, |j| { j.status = Status::Paused; j.speed = 0.0; j.detail = "choose which files to download".into(); });
                        crate::tray::notify(&me, "Torrent ready", "Choose which files to download");
                    }
                    Err(e) => {
                        let msg = short_err(&e);
                        // Temporary problems (dropped connections, busy hosts) get retried automatically.
                        let permanent = ["web page", "404", "not found", "disk space", "removed", "rejected", "not supported", "isn't installed", "certificate", "couldn't find that website", "bought", "purchase", "password", "captcha", "premium", "private", "not shared", "quota", "must wait", "blocked", "blocks download apps"].iter().any(|w| msg.to_lowercase().contains(w));
                        let max = me.settings.lock().auto_retry;
                        let tries = me.get(id).map(|j| j.retries).unwrap_or(0);
                        // Out of luck on this host: try the same file from the next mirror.
                        if (permanent || tries >= max) && me.get(id).is_some_and(|j| !j.mirrors.is_empty()) {
                            me.update(id, |j| {
                                let next = j.mirrors.remove(0);
                                let host = url::Url::parse(&next).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
                                j.source = next;
                                j.direct = None;
                                j.retries = 0;
                                j.downloaded = 0;
                                j.segs.clear();
                                j.status = Status::Queued;
                                j.detail = format!("{} failed ({msg}); trying {host}", j.kind_host());
                            });
                            me.save();
                            me.schedule();
                            me.request_repaint();
                            return;
                        }
                        me.update(id, |j| {
                            j.status = Status::Failed(msg.clone());
                            j.speed = 0.0;
                            j.detail.clear();
                            j.segs.clear();
                        });
                        if !permanent && tries < max {
                            let wait = 10 * (tries as u64 + 1);
                            me.update(id, |j| { j.retries += 1; j.retry_soon = true; j.detail = format!("auto-retry {}/{} in {wait}s", tries + 1, max); });
                            let me2 = me.clone();
                            me.rt.spawn(async move {
                                tokio::time::sleep(Duration::from_secs(wait)).await;
                                if me2.get(id).is_some_and(|j| j.retry_soon) { me2.resume(id); }
                            });
                        } else {
                            me.ended.store(true, Ordering::Relaxed);
                            crate::tray::notify(&me, "Download failed", &me.get(id).map(|j| format!("{} — {msg}", j.name)).unwrap_or(msg));
                        }
                    }
                }
            } else {
                me.update(id, |j| j.speed = 0.0);
            }
            me.save();
            me.request_repaint();
        });
    }

    fn cancel_running(&self, id: u64) {
        if let Some(t) = self.running.lock().get(&id) {
            t.cancel();
        }
    }

    pub fn pause(&self, id: u64) {
        self.update(id, |j| {
            if j.working() { self.ended.store(false, Ordering::Relaxed); }
            if j.working() || j.status == Status::Seeding {
                j.retry_soon = false;
                j.detail.clear();
                j.status = Status::Paused;
                j.speed = 0.0;
            }
        });
        self.cancel_running(id);
    }

    /// A person got past the host's check in the solver window: download the file they unlocked,
    /// in the same row, with the cookies and browser name the host accepted.
    pub fn apply_solved(&self, id: u64, url: String, cookies: String, user_agent: String, referer: String) {
        self.update(id, |j| {
            j.direct = Some(url);
            if !cookies.is_empty() { j.cookies = Some(cookies); }
            if !referer.is_empty() { j.referer = Some(referer); }
            j.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("user-agent"));
            if !user_agent.is_empty() { j.headers.push(("User-Agent".into(), user_agent)); }
            j.retries = 0;
            j.retry_soon = false;
            j.status = Status::Queued;
        });
        self.save();
        self.request_repaint();
    }

    /// Downloads waiting for a person to pass a host's check (captcha, "app blocked", web page).
    pub fn needs_person(&self) -> Vec<crate::solve::Task> {
        self.jobs.lock().iter().filter(|j| needs_person(j)).map(|j| crate::solve::Task {
            id: j.id,
            url: j.source.split("#osmium-").next().unwrap_or(&j.source).to_string(),
            name: j.name.clone(),
        }).collect()
    }

    pub fn resume_manual(&self, id: u64) {
        self.update(id, |j| j.retries = 0);
        self.resume(id);
    }

    pub fn resume(&self, id: u64) {
        self.update(id, |j| {
            if matches!(j.status, Status::Paused | Status::Failed(_)) {
                j.retry_soon = false;
                j.status = Status::Queued;
            }
        });
    }

    /// Restart from scratch (used for "Redownload").
    pub fn restart(&self, id: u64) {
        self.cancel_running(id);
        if let Some(j) = self.get(id) {
            if let Some(p) = &j.file_path {
                let _ = std::fs::remove_file(util::part_path(p));
                let _ = std::fs::remove_file(util::meta_path(p));
            }
        }
        self.update(id, |j| {
            j.status = Status::Queued;
            j.retry_soon = false;
            j.downloaded = 0;
            j.file_path = None;
        });
    }

    pub fn remove(self: &Arc<Self>, id: u64, delete_files: bool) {
        self.cancel_running(id);
        let job = {
            let mut jobs = self.jobs.lock();
            let pos = jobs.iter().position(|j| j.id == id);
            pos.map(|p| jobs.remove(p))
        };
        let Some(job) = job else { return };
        let me = self.clone();
        self.rt.spawn(async move {
            if job.kind == Kind::Torrent {
                crate::torrent::forget(&me, id, delete_files).await;
                if job.source.starts_with(&data_dir().join("torrents").to_string_lossy().to_string()) {
                    let _ = std::fs::remove_file(&job.source);
                }
            }
            if let Some(p) = &job.file_path {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let _ = std::fs::remove_file(util::part_path(p));
                let _ = std::fs::remove_file(util::meta_path(p));
                if delete_files && job.kind != Kind::Torrent && p.exists() {
                    // Recycle Bin first, so a wrong click can be undone.
                    if !util::recycle(p) { let _ = std::fs::remove_file(p); }
                }
            }
            me.save();
        });
        self.mark_dirty();
    }

    /// Remember a finished download (for history, stats and duplicate warnings).
    pub fn record_history(&self, j: &Job) {
        let now = util::now_secs();
        let e = HistoryEntry {
            name: j.name.clone(),
            source: j.source.clone(),
            host: j.kind_host(),
            size: j.total.unwrap_or(j.downloaded),
            path: j.file_path.clone().unwrap_or_else(|| j.dir.clone()),
            finished: now,
            secs: j.started_at.map(|s| now.saturating_sub(s)).unwrap_or(0),
        };
        if let Ok(line) = serde_json::to_string(&e) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("history.jsonl")) {
                let _ = writeln!(f, "{line}");
            }
        }
        self.history.lock().push(e);
    }

    /// Have we downloaded this link before (finished in the list or in history)?
    pub fn known(&self, link: &str) -> bool {
        let l = link.trim();
        self.history.lock().iter().any(|h| h.source == l)
            || self.jobs.lock().iter().any(|j| j.source == l && j.status == Status::Done)
    }

    pub fn clear_history(&self) {
        self.history.lock().clear();
        let _ = std::fs::remove_file(data_dir().join("history.jsonl"));
    }

    /// Anything downloading, waiting or unpacking right now?
    pub fn busy(&self) -> bool {
        self.jobs.lock().iter().any(Job::working)
            || !self.extracting.lock().is_empty()
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = self.jobs.lock().iter().map(|j| j.id).collect();
        for id in ids { self.pause(id); }
    }

    pub fn resume_all(&self) {
        let ids: Vec<u64> = self.jobs.lock().iter().filter(|j| j.status == Status::Paused || matches!(j.status, Status::Failed(_))).map(|j| j.id).collect();
        for id in ids { self.resume(id); }
    }

    pub fn clear_finished(&self) {
        self.jobs.lock().retain(|j| j.status != Status::Done);
        self.mark_dirty();
    }

    /// Auto-scan a finished job; when a whole package is finished, scan its folder too.
    fn after_done(self: &Arc<Self>, id: u64) {
        let Some(job) = self.get(id) else { return };
        match &job.package {
            Some(p) => {
                let all_done = self.jobs.lock().iter().filter(|j| j.package.as_deref() == Some(p) && j.dir == job.dir).all(|j| j.status == Status::Done);
                if all_done {
                    if self.settings.lock().auto_extract && crate::extract::find_archive(&job.dir).is_some() {
                        self.extract_package(job.dir.clone());
                    } else {
                        self.scan_package(job.dir.clone());
                    }
                }
            }
            None => {
                // A single archive: unpack it next to itself.
                let is_archive = job.file_path.as_ref().is_some_and(|p| crate::extract::is_single_archive(p));
                if job.kind == Kind::Http && is_archive && self.settings.lock().auto_extract {
                    self.extract_file(id);
                } else {
                    self.scan_job(id);
                }
            }
        }
    }

    /// Unpack one downloaded archive into a folder named after it.
    pub fn extract_file(self: &Arc<Self>, id: u64) {
        let Some(job) = self.get(id) else { return };
        let Some(path) = job.file_path.clone() else { return };
        let key = path.clone();
        if self.extracting.lock().contains_key(&key) { return; }
        self.extracting.lock().insert(key.clone(), "starting…".into());
        let me = self.clone();
        self.rt.spawn(async move {
            let r = crate::extract::extract_single(&me, &path).await;
            me.extracting.lock().remove(&key);
            match r {
                Ok((out, files)) => { me.extract_errors.lock().remove(&key); me.after_extract(&job.name, out, files); }
                Err(e) => { me.extract_errors.lock().insert(key, short_err(&e)); }
            }
            me.scan_job(id);
            me.request_repaint();
        });
    }

    /// What to do with the archive files once their contents are out.
    fn after_extract(self: &Arc<Self>, title: &str, out: PathBuf, files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files.into_iter().filter(|f| f.exists()).collect();
        if files.is_empty() { return; }
        let bytes = files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
        let mode = self.settings.lock().archive_cleanup.clone();
        match mode.as_str() {
            "keep" => {}
            "delete" => { for f in &files { if !util::recycle(f) { let _ = std::fs::remove_file(f); } } }
            _ => {
                self.cleanup_offers.lock().push(CleanupOffer { title: title.to_string(), files, bytes, out });
                crate::tray::notify(self, "Extracted", &format!("{title} is unpacked. Open Osmium to free up {} by deleting the archive files.", util::fmt_bytes(bytes)));
            }
        }
    }

    pub fn scan_job(self: &Arc<Self>, id: u64) {
        let Some(job) = self.get(id) else { return };
        let path = job.output_path();
        if !path.exists() { return; }
        self.update(id, |j| j.scanning = true);
        let me = self.clone();
        self.rt.spawn(async move {
            let r = crate::scan::scan(me.clone(), path).await;
            if r.verdict == crate::scan::Verdict::Danger { crate::tray::notify(&me, "Safety warning", &r.headline); }
            me.update(id, |j| { j.scan = Some(r); j.scanning = false; });
            me.save();
            me.request_repaint();
        });
    }

    pub fn scan_package(self: &Arc<Self>, dir: PathBuf) {
        if !self.scanning_paths.lock().insert(dir.clone()) { return; }
        let me = self.clone();
        self.rt.spawn(async move {
            let r = crate::scan::scan(me.clone(), dir.clone()).await;
            if r.verdict == crate::scan::Verdict::Danger { crate::tray::notify(&me, "Safety warning", &r.headline); }
            me.pkg_scans.lock().insert(dir.clone(), r);
            me.scanning_paths.lock().remove(&dir);
            me.save();
            me.request_repaint();
        });
    }

    pub fn extract_package(self: &Arc<Self>, dir: PathBuf) {
        if self.extracting.lock().contains_key(&dir) { return; }
        self.extracting.lock().insert(dir.clone(), "starting…".into());
        let me = self.clone();
        self.rt.spawn(async move {
            let r = crate::extract::extract_dir(&me, &dir).await;
            me.extracting.lock().remove(&dir);
            match r {
                Err(e) => { me.extract_errors.lock().insert(dir.clone(), short_err(&e)); }
                Ok(files) => {
                    me.extract_errors.lock().remove(&dir);
                    let title = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    me.after_extract(&title, dir.clone(), files);
                }
            }
            me.scan_package(dir);
            me.request_repaint();
        });
    }

    pub fn scan_any(self: &Arc<Self>, path: PathBuf) {
        *self.manual_scan.lock() = None;
        self.scanning_paths.lock().insert(path.clone());
        let me = self.clone();
        self.rt.spawn(async move {
            let r = crate::scan::scan(me.clone(), path.clone()).await;
            me.scanning_paths.lock().remove(&path);
            *me.manual_scan.lock() = Some(r);
            me.request_repaint();
        });
    }

    pub fn total_speed(&self) -> f64 {
        self.jobs.lock().iter().map(|j| j.speed).sum()
    }
}

pub fn magnet_name(m: &str) -> Option<String> {
    let q = m.split_once('?')?.1;
    for kv in q.split('&') {
        if let Some(v) = kv.strip_prefix("dn=") {
            return Some(util::decode(v));
        }
    }
    None
}

/// Turns library error chains into something a non-technical person can act on.
/// A failed web download that only a person can unlock.
pub fn needs_person(j: &Job) -> bool {
    if !matches!(j.kind, Kind::Http) { return false; }
    let Status::Failed(e) = &j.status else { return false };
    let l = e.to_lowercase();
    l.contains("captcha") || l.contains("browser") || l.contains("web page") || l.contains("blocks download apps")
}

pub fn short_err(e: &anyhow::Error) -> String {
    let raw = format!("{e:#}");
    let l = raw.to_lowercase();
    let friendly = if l.contains("certificate") {
        Some("secure connection failed: the site's certificate isn't trusted (fake site, or antivirus HTTPS scanning)")
    } else if l.contains("dns error") || l.contains("failed to lookup") || l.contains("no such host") {
        Some("couldn't find that website: check the link or your internet")
    } else if l.contains("connection refused") {
        Some("the server refused the connection: it may be down, try later")
    } else if l.contains("deadline has elapsed") || l.contains("tcp connect error") {
        Some("the server isn't answering: it may be down or blocked on your network, try again later")
    } else if l.contains("timed out") || l.contains("operation timed out") {
        Some("the server stopped responding: try again later")
    } else if l.contains("connection reset") || l.contains("broken pipe") {
        Some("connection dropped: will retry")
    } else if l.contains("http 429") || l.contains("429 too many") {
        Some("host says too many requests: wait a minute or use fewer connections")
    } else if l.contains("http 403") || l.contains("403 forbidden") {
        Some("host refused access (403): the link expired, or press “solve it here” to open it")
    } else if l.contains("http 404") || l.contains("404 not found") {
        Some("file not found on the server (404): link is dead")
    } else if l.contains("http 5") {
        Some("the host is having problems (5xx): will retry")
    } else { None };
    let s = match friendly { Some(f) => f.to_string(), None => raw };
    let s = s.lines().next().unwrap_or("").to_string();
    if s.chars().count() > 160 { s.chars().take(160).collect::<String>() + "…" } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn body(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8 + 1).collect()
    }

    /// A small web server with one file. `cut` ends the first answers early.
    async fn serve(data: Vec<u8>, ranges: bool, cut: usize) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        let (data, cuts) = (Arc::new(data), Arc::new(AtomicU64::new(cut as u64)));
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let (data, cuts) = (data.clone(), cuts.clone());
                tokio::spawn(async move {
                    let (mut req, mut b) = (Vec::new(), [0u8; 2048]);
                    while !req.ends_with(b"\r\n\r\n") {
                        match c.read(&mut b).await { Ok(n) if n > 0 => req.extend_from_slice(&b[..n]), _ => return }
                    }
                    let req = String::from_utf8_lossy(&req).to_lowercase();
                    let range = req.lines().find_map(|l| l.strip_prefix("range: bytes=")).filter(|_| ranges).and_then(|r| {
                        let (a, z) = r.trim().split_once('-')?;
                        Some((a.parse::<usize>().ok()?, z.parse().unwrap_or(data.len() - 1).min(data.len() - 1)))
                    });
                    let (a, z) = range.unwrap_or((0, data.len() - 1));
                    let mut head = format!("HTTP/1.1 {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
                        if range.is_some() { "206 Partial Content" } else { "200 OK" }, z + 1 - a);
                    if range.is_some() { head += &format!("Content-Range: bytes {a}-{z}/{}\r\n", data.len()); }
                    let _ = c.write_all((head + "\r\n").as_bytes()).await;
                    let short = z - a > 1000 && (cuts.fetch_sub(1, Ordering::SeqCst) as i64) > 0;
                    let _ = c.write_all(&data[a..if short { a + (z - a) / 2 } else { z + 1 }]).await;
                    let _ = c.shutdown().await;
                });
            }
        });
        format!("http://{at}/file.bin")
    }

    fn quiet_engine(conns: usize) -> Arc<Engine> {
        let e = Engine::new(tokio::runtime::Handle::current());
        let mut s = e.settings.lock();
        (s.connections, s.auto_scan, s.auto_extract, s.notifications, s.host_limits) = (conns, false, false, false, String::new());
        drop(s);
        e
    }

    /// Downloads `url` into `dir`, on top of whatever is there, and returns the finished file.
    async fn fetch(e: &Arc<Engine>, url: &str, dir: &Path) -> Vec<u8> {
        let (added, _) = e.add(AddRequest { links: vec![url.into()], dir: Some(dir.into()), ..Default::default() });
        assert_eq!(added, 1);
        let id = e.jobs.lock().last().unwrap().id;
        e.update(id, |j| j.file_path = Some(dir.join("file.bin")));
        for _ in 0..600 {
            e.schedule();
            tokio::time::sleep(Duration::from_millis(25)).await;
            match e.get(id).unwrap().status {
                Status::Done => return std::fs::read(dir.join("file.bin")).unwrap(),
                Status::Failed(m) => panic!("{m}"),
                _ => {}
            }
        }
        panic!("never finished");
    }

    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("osm-dl-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A half-finished file as several connections leave it: full size, with a gap.
    fn half_done(dir: &Path, data: &[u8]) {
        let (t, h) = (data.len(), data.len() / 2);
        let mut part = vec![0u8; t];
        part[..h / 2].copy_from_slice(&data[..h / 2]);
        std::fs::write(dir.join("file.bin.osmpart"), part).unwrap();
        let meta = format!(r#"{{"total":{t},"segs":[{{"start":0,"end":{h},"pos":{}}},{{"start":{h},"end":{t},"pos":{h}}}]}}"#, h / 2);
        std::fs::write(dir.join("file.bin.osmpart.json"), meta).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn several_connections_give_the_same_file() {
        let (d, data) = (fresh("many"), body(5_000_003));
        let url = serve(data.clone(), true, 2).await;
        assert!(fetch(&quiet_engine(4), &url, &d).await == data);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "leftovers");
        let _ = std::fs::remove_dir_all(d);
    }

    /// Going on with one connection once took the pre-sized file for a finished one.
    #[tokio::test(flavor = "multi_thread")]
    async fn one_connection_fills_the_gaps_too() {
        let (d, data) = (fresh("one"), body(3_000_000));
        half_done(&d, &data);
        let url = serve(data.clone(), true, 0).await;
        assert!(fetch(&quiet_engine(1), &url, &d).await == data);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_that_cannot_resume_starts_over() {
        let (d, data) = (fresh("plain"), body(3_000_000));
        half_done(&d, &data);
        let url = serve(data.clone(), false, 0).await;
        assert!(fetch(&quiet_engine(4), &url, &d).await == data);
        let _ = std::fs::remove_dir_all(d);
    }

    /// Partial files from before 0.7 had no record when only one connection was used.
    #[tokio::test(flavor = "multi_thread")]
    async fn older_partial_files_carry_on() {
        let (d, data) = (fresh("old"), body(3_000_000));
        std::fs::write(d.join("file.bin.osmpart"), &data[..1_000_000]).unwrap();
        let url = serve(data.clone(), true, 0).await;
        assert!(fetch(&quiet_engine(3), &url, &d).await == data);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn waiting_to_retry_is_still_busy_and_pausing_is_not_finishing() {
        let e = quiet_engine(1);
        e.add(AddRequest { links: vec!["https://example.com/a.bin".into()], dir: Some(fresh("busy")), ..Default::default() });
        let id = e.jobs.lock()[0].id;
        e.update(id, |j| { j.status = Status::Failed("x".into()); j.retry_soon = true; });
        e.ended.store(true, Ordering::Relaxed);
        assert!(e.busy());
        e.pause(id);
        assert!(!e.busy() && !e.ended.load(Ordering::Relaxed));
        assert_eq!(e.get(id).unwrap().status, Status::Paused);
        e.resume(id);
        assert!(e.busy());
    }

    #[test]
    fn package_hint_only_for_real_parts() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Same file on two hosts is a mirror, not a package.
        assert_eq!(suggest_package(&v(&["https://a.example/50mb.test", "https://b.example/50mb.test"])), None);
        assert!(suggest_package(&v(&["https://a.example/Game.part1.rar", "https://a.example/Game.part2.rar"])).is_some());
        assert_eq!(suggest_package(&v(&["https://a.example/one.zip", "https://a.example/two.iso"])), None);
    }

    /// Adding links must never lock up (it once waited on its own lock when skipping known links).
    #[test]
    fn add_does_not_freeze() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let engine = Engine::new(rt.handle().clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let e = engine.clone();
        std::thread::spawn(move || {
            let r = e.add(AddRequest {
                links: vec!["https://example.com/a.bin".into(), "https://mirror.example.net/a.bin".into()],
                dir: Some(std::env::temp_dir().join("osmium-test-add")),
                paused: true,
                skip_known: true,
                ..Default::default()
            });
            let _ = tx.send(r);
        });
        let (added, _) = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("add() froze");
        // The same file name on two hosts becomes one download with a mirror.
        assert_eq!(added, 1);
        let j = engine.jobs.lock().iter().find(|j| j.name == "a.bin").cloned().unwrap();
        assert_eq!(j.mirrors.len(), 1);
        engine.jobs.lock().retain(|j| j.name != "a.bin");
    }
}
