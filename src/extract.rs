//! Unpacks finished repacks (multi-part RAR, .7z.001, zip) with 7-Zip.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

fn exe(n: &str) -> String { if cfg!(windows) { format!("{n}.exe") } else { n.to_string() } }

pub fn find_7z(engine: &Engine) -> Option<PathBuf> {
    if let Some(p) = engine.settings.lock().sevenzip_path.clone().filter(|p| p.is_file()) { return Some(p); }
    let mut c: Vec<PathBuf> = Vec::new();
    let names: &[&str] = if cfg!(windows) { &["7z"] } else { &["7zz", "7z", "7za"] };
    if let Ok(me) = std::env::current_exe() { if let Some(d) = me.parent() { for n in names { c.push(d.join(exe(n))); } } }
    for n in names { c.push(crate::media::bin_dir().join(exe(n))); }
    if cfg!(windows) {
        c.push(PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"));
        c.push(PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) { for n in names { c.push(d.join(exe(n))); } }
    }
    c.into_iter().find(|p| p.is_file())
}

/// The archive to open: part 1 of a multi-part set, or a single archive.
pub fn find_archive(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    let name = |p: &PathBuf| p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let first_part = regex::Regex::new(r"\.part0*1\.rar$").unwrap();
    let other_part = regex::Regex::new(r"\.part\d+\.rar$").unwrap();
    if let Some(p) = files.iter().find(|p| first_part.is_match(&name(p))) { return Some(p.clone()); }
    if let Some(p) = files.iter().find(|p| { let n = name(p); n.ends_with(".rar") && !other_part.is_match(&n) }) { return Some(p.clone()); }
    if let Some(p) = files.iter().find(|p| { let n = name(p); n.ends_with(".7z.001") || n.ends_with(".zip.001") || n.ends_with(".rar.001") }) { return Some(p.clone()); }
    files.iter().find(|p| { let n = name(p); n.ends_with(".7z") || n.ends_with(".zip") }).cloned()
}

fn all_parts(dir: &Path, first: &Path) -> Vec<PathBuf> {
    let n = first.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
    let stem = regex::Regex::new(r"(\.part\d+\.rar|\.rar|\.7z\.\d{3}|\.zip\.\d{3}|\.rar\.\d{3}|\.7z|\.zip)$").unwrap().replace(&n, "").to_string();
    std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| {
        let pn = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
        pn.starts_with(&stem) && (pn.contains(".rar") || pn.contains(".7z") || pn.contains(".zip"))
    }).collect()).unwrap_or_default()
}

/// Every separate archive in the folder (part 1 of each multi-part set, plus standalone archives).
pub fn find_archives(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    let name = |p: &PathBuf| p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let part = regex::Regex::new(r"\.part(\d+)\.rar$").unwrap();
    let vol = regex::Regex::new(r"\.(7z|zip|rar)\.(\d{3})$").unwrap();
    files.into_iter().filter(|p| {
        let n = name(p);
        if let Some(c) = part.captures(&n) { return c[1].trim_start_matches('0') == "1"; }
        if let Some(c) = vol.captures(&n) { return &c[2] == "001"; }
        n.ends_with(".rar") || n.ends_with(".7z") || n.ends_with(".zip")
    }).collect()
}

/// A plain single-file archive (not one part of a set).
pub fn is_single_archive(p: &Path) -> bool {
    let n = p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let multi = regex::Regex::new(r"(\.part\d+\.rar|\.\d{3})$").unwrap();
    (n.ends_with(".zip") || n.ends_with(".7z") || n.ends_with(".rar")) && !multi.is_match(&n)
}

/// Unpack one archive into a folder named after it. Returns that folder and the archive files used.
pub async fn extract_single(engine: &Arc<Engine>, archive: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let dir = archive.parent().context("no folder")?.to_path_buf();
    let stem = archive.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "extracted".into());
    let out = dir.join(stem);
    extract_one(engine, archive, archive, &out, String::new()).await?;
    Ok((out, vec![archive.to_path_buf()]))
}

/// Unpack every archive in a folder. Returns the archive files that were used.
pub async fn extract_dir(engine: &Arc<Engine>, dir: &Path) -> Result<Vec<PathBuf>> {
    let archives = find_archives(dir);
    if archives.is_empty() { bail!("no archive to extract"); }
    let many = archives.len() > 1;
    let mut used = Vec::new();
    for (i, a) in archives.iter().enumerate() {
        // Several separate archives (e.g. a game zip per platform) each get their own folder.
        let out = if many {
            let stem = a.file_name().unwrap().to_string_lossy().to_string();
            let stem = regex::Regex::new(r"(?i)(\.part0*1)?\.(rar|7z|zip)(\.001)?$").unwrap().replace(&stem, "").to_string();
            dir.join(stem)
        } else { dir.to_path_buf() };
        extract_one(engine, dir, a, &out, if many { format!(" ({}/{})", i + 1, archives.len()) } else { String::new() }).await?;
        used.extend(all_parts(dir, a));
    }
    used.sort();
    used.dedup();
    Ok(used)
}

async fn extract_one(engine: &Arc<Engine>, key: &Path, archive: &Path, out: &Path, label: String) -> Result<()> {
    let archive = archive.to_path_buf();
    let Some(sz) = find_7z(engine) else { bail!("7-Zip not found — install it from 7-zip.org or put 7z.exe next to Osmium.exe") };
    let set = |s: String| { engine.extracting.lock().insert(key.to_path_buf(), format!("{s}{label}")); engine.request_repaint(); };
    set("extracting 0%".into());
    let mut cmd = tokio::process::Command::new(&sz);
    cmd.args(["x", "-y", "-bsp1", "-bso0", "-bse2", "-aoa"]).arg(format!("-o{}", out.display())).arg(&archive)
        .stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.spawn().context("couldn't start 7-Zip")?;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move { let mut s = String::new(); let _ = err.read_to_string(&mut s).await; s });
    let re = regex::Regex::new(r"(\d{1,3})%").unwrap();
    let mut buf = [0u8; 4096];
    loop {
        let n = out.read(&mut buf).await?;
        if n == 0 { break; }
        let chunk = String::from_utf8_lossy(&buf[..n]);
        if let Some(m) = re.captures_iter(&chunk).last() { set(format!("extracting {}%", &m[1])); }
    }
    let status = child.wait().await?;
    let errs = err_task.await.unwrap_or_default();
    if !status.success() {
        let line = errs.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("7-Zip failed").to_string();
        let hint = if errs.contains("Missing volume") || errs.contains("Unexpected end") { " (a part is missing — check every part downloaded)" }
            else if errs.contains("Wrong password") { " (archive is password protected)" } else { "" };
        bail!("{line}{hint}");
    }
    Ok(())
}
