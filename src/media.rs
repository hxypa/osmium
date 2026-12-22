//! Video/audio from YouTube and 1000+ other sites through yt-dlp.

use crate::engine::{Engine, JobCtl, MediaFormat, Status, data_dir};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};

const MEDIA_SITES: &[&str] = &[
    "youtube.com", "youtu.be", "youtube-nocookie.com", "vimeo.com", "dailymotion.com", "twitch.tv",
    "twitter.com", "x.com", "tiktok.com", "instagram.com", "facebook.com", "fb.watch", "reddit.com",
    "v.redd.it", "soundcloud.com", "bandcamp.com", "bilibili.com", "nicovideo.jp", "rumble.com",
    "streamable.com", "kick.com", "odysee.com", "bitchute.com", "mixcloud.com", "vk.com", "ok.ru",
    "imgur.com", "9gag.com", "ted.com", "archive.org/details", "music.youtube.com", "threads.net",
    "pinterest.com", "tumblr.com", "loom.com",
];

pub fn is_media_site(link: &str) -> bool {
    let Ok(u) = url::Url::parse(link) else { return false };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let host_path = format!("{host}{}", u.path());
    MEDIA_SITES.iter().any(|s| {
        if s.contains('/') {
            host_path.starts_with(s) || host_path.contains(&format!(".{s}"))
        } else {
            host == *s || host.ends_with(&format!(".{s}"))
        }
    })
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

pub fn bin_dir() -> PathBuf {
    let d = data_dir().join("bin");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Looks for a tool next to Osmium.exe, in Osmium's data folder, then on PATH.
fn find_tool(name: &str, configured: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = configured.filter(|p| p.is_file()) { return Some(p); }
    if let Ok(me) = std::env::current_exe() {
        if let Some(d) = me.parent() {
            let p = d.join(exe(name));
            if p.is_file() { return Some(p); }
        }
    }
    let p = bin_dir().join(exe(name));
    if p.is_file() { return Some(p); }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe(name))).find(|p| p.is_file())
}

pub fn ytdlp(engine: &Engine) -> Option<PathBuf> {
    find_tool("yt-dlp", engine.settings.lock().ytdlp_path.clone())
}

pub fn ffmpeg() -> Option<PathBuf> {
    find_tool("ffmpeg", None)
}

fn command(p: &PathBuf) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(p);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

pub async fn status_line(engine: &Arc<Engine>) -> String {
    let Some(p) = ytdlp(engine) else { return "yt-dlp not installed".into() };
    let v = command(&p).arg("--version").output().await.ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let ff = if ffmpeg().is_some() { "ffmpeg found" } else { "no ffmpeg (max quality limited)" };
    format!("yt-dlp {v} · {ff}")
}

/// Downloads the latest yt-dlp release into Osmium's data folder.
pub async fn install_ytdlp(engine: &Arc<Engine>) -> Result<()> {
    let asset = if cfg!(windows) { "yt-dlp.exe" } else if cfg!(target_os = "macos") { "yt-dlp_macos" } else { "yt-dlp" };
    let url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
    let bytes = engine.client.get(&url).send().await?.error_for_status()?.bytes().await?;
    if bytes.len() < 100_000 { bail!("download looked wrong ({} bytes)", bytes.len()); }
    let dest = bin_dir().join(exe("yt-dlp"));
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, &dest)?;
    Ok(())
}

fn format_args(f: MediaFormat, has_ffmpeg: bool) -> Vec<String> {
    let h = |n: u32| if has_ffmpeg {
        format!("bv*[height<={n}]+ba/b[height<={n}]/b")
    } else {
        format!("b[height<={n}]/b")
    };
    let mut a = vec!["-f".to_string()];
    match f {
        MediaFormat::Best => a.push(if has_ffmpeg { "bv*+ba/b".into() } else { "b".into() }),
        MediaFormat::P2160 => a.push(h(2160)),
        MediaFormat::P1080 => a.push(h(1080)),
        MediaFormat::P720 => a.push(h(720)),
        MediaFormat::P480 => a.push(h(480)),
        MediaFormat::AudioBest => a.push("ba/b".into()),
        MediaFormat::AudioMp3 => {
            if has_ffmpeg {
                a.extend(["ba/b".into(), "-x".into(), "--audio-format".into(), "mp3".into(), "--audio-quality".into(), "0".into()]);
            } else {
                a.push("ba[ext=m4a]/ba/b".into());
            }
        }
    }
    if has_ffmpeg && !matches!(f, MediaFormat::AudioMp3 | MediaFormat::AudioBest) {
        a.extend(["--merge-output-format".into(), "mp4/mkv".into()]);
    }
    a
}

pub async fn run(ctl: &JobCtl) -> Result<()> {
    let engine = ctl.engine.clone();
    let job = ctl.job().context("job removed")?;
    if crate::plat::ANDROID {
        anyhow::bail!("video sites need Osmium on a computer for now (yt-dlp doesn't run on phones)");
    }
    let mut bin = ytdlp(&engine);
    if bin.is_none() {
        ctl.set_detail("installing yt-dlp…");
        install_ytdlp(&engine).await.context("yt-dlp isn't installed and auto-install failed")?;
        *engine.ytdlp_status.lock() = status_line(&engine).await;
        bin = ytdlp(&engine);
    }
    let bin = bin.context("yt-dlp not found")?;
    let ff = ffmpeg();
    std::fs::create_dir_all(&job.dir)?;

    let mut cmd = command(&bin);
    cmd.args(["--newline", "--no-colors", "--progress", "--continue", "--no-mtime", "--windows-filenames"])
        .args(["--progress-template", "download:OSMP %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(progress.speed)s %(info.playlist_index)s %(info.n_entries)s %(info.title)s"])
        .args(["--print", "before_dl:OSMT %(title)s"])
        .args(["--print", "after_move:OSMF %(filepath)s"])
        .arg("--no-simulate")
        .args(format_args(job.media_format, ff.is_some()))
        .arg("-P").arg(&job.dir)
        .args(["-o", "%(title).180B [%(id)s].%(ext)s"]);
    if let Some(f) = &ff {
        cmd.arg("--ffmpeg-location").arg(f);
    }
    if let Some(r) = &job.referer {
        cmd.args(["--referer", r]);
    }
    let global = engine.limiter.bytes_per_sec.load(std::sync::atomic::Ordering::Relaxed);
    let own = job.limit_kbps * 1024;
    let rate = match (global, own) { (0, x) | (x, 0) => x, (a, b) => a.min(b) };
    if rate > 0 {
        cmd.args(["-r", &rate.to_string()]);
    }
    cmd.arg("--").arg(&job.source);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null()).kill_on_drop(true);

    ctl.set_detail("reading video info…");
    let mut child = cmd.spawn().context("couldn't start yt-dlp")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_lines = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let el = err_lines.clone();
    let err_task = tokio::spawn(async move {
        let mut r = BufReader::new(stderr).lines();
        while let Ok(Some(l)) = r.next_line().await {
            let mut v = el.lock();
            v.push(l);
            if v.len() > 30 { v.remove(0); }
        }
    });
    let mut lines = BufReader::new(stdout).lines();
    let mut started = false;
    loop {
        let line = tokio::select! {
            l = lines.next_line() => l?,
            _ = ctl.token.cancelled() => {
                let _ = child.kill().await;
                bail!("cancelled");
            }
        };
        let Some(line) = line else { break };
        if let Some(rest) = line.strip_prefix("OSMP ") {
            let mut it = rest.splitn(7, ' ');
            let num = |s: Option<&str>| s.and_then(|x| x.parse::<f64>().ok());
            let d = num(it.next()).unwrap_or(0.0) as u64;
            let t = num(it.next());
            let te = num(it.next());
            let sp = num(it.next()).unwrap_or(0.0);
            let idx = it.next().and_then(|s| s.parse::<u32>().ok());
            let n = it.next().and_then(|s| s.parse::<u32>().ok());
            let title = it.next().unwrap_or("").to_string();
            if !started {
                started = true;
                ctl.set_status(Status::Downloading);
            }
            ctl.progress_with_speed(d, t.or(te).map(|x| x as u64), sp);
            let detail = match (idx, n) {
                (Some(i), Some(n)) if n > 1 => format!("item {i} of {n}"),
                _ => String::new(),
            };
            ctl.update(|j| {
                if !title.is_empty() && title != "NA" { j.name = title; }
                j.detail = detail;
            });
        } else if let Some(t) = line.strip_prefix("OSMT ") {
            let t = t.trim().to_string();
            if !t.is_empty() && t != "NA" { ctl.update(|j| j.name = t); }
        } else if let Some(p) = line.strip_prefix("OSMF ") {
            let p = PathBuf::from(p.trim());
            ctl.update(|j| j.file_path = Some(p));
        } else if line.contains("[Merger]") || line.contains("[ExtractAudio]") {
            ctl.set_detail("merging/converting…");
        }
    }
    let status = child.wait().await?;
    let _ = err_task.await;
    if !status.success() {
        let errs = err_lines.lock();
        let msg = errs.iter().rev().find(|l| l.starts_with("ERROR")).cloned()
            .or_else(|| errs.last().cloned())
            .unwrap_or_else(|| format!("yt-dlp exited with {status}"));
        bail!("{}", msg.trim_start_matches("ERROR: "));
    }
    ctl.set_detail("");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn sites() {
        assert!(super::is_media_site("https://www.youtube.com/watch?v=abc"));
        assert!(super::is_media_site("https://youtu.be/abc"));
        assert!(!super::is_media_site("https://fuckingfast.co/abc"));
        assert!(!super::is_media_site("https://notyoutube.com/x"));
    }
}
