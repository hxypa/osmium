//! Self-update from GitHub releases, and keeping yt-dlp current.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Available {
    pub tag: String,
    pub url: String,
    pub notes: String,
}

fn parse_ver(s: &str) -> Vec<u64> {
    s.trim_start_matches(['v', 'V']).split(['.', '-']).map(|p| p.parse::<u64>().unwrap_or(0)).collect()
}

pub fn newer(remote: &str, local: &str) -> bool {
    let (r, l) = (parse_ver(remote), parse_ver(local));
    for i in 0..r.len().max(l.len()) {
        let (a, b) = (r.get(i).copied().unwrap_or(0), l.get(i).copied().unwrap_or(0));
        if a != b { return a > b; }
    }
    false
}

/// Looks at the latest release of the configured GitHub repo ("owner/name").
pub async fn check(engine: &Arc<Engine>) -> Result<Option<Available>> {
    let repo = engine.settings.lock().update_repo.trim().trim_matches('/').to_string();
    if repo.is_empty() { return Ok(None); }
    let v: serde_json::Value = engine.client.get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json").send().await?.error_for_status()?.json().await?;
    let tag = v["tag_name"].as_str().context("no release found")?.to_string();
    if !newer(&tag, env!("CARGO_PKG_VERSION")) { return Ok(None); }
    let asset = v["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"].as_str().map(|n| n.ends_with(".zip") && n.contains("windows")).unwrap_or(false)).cloned());
    let url = asset.and_then(|a| a["browser_download_url"].as_str().map(|s| s.to_string())).context("release has no Windows zip")?;
    Ok(Some(Available { tag, url, notes: v["body"].as_str().unwrap_or("").chars().take(600).collect() }))
}

/// Downloads the release zip, swaps Osmium.exe in place and restarts.
pub async fn install(engine: &Arc<Engine>, a: &Available) -> Result<()> {
    let bytes = engine.client.get(&a.url).send().await?.error_for_status()?.bytes().await?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("update file is damaged")?;
    let exe_name = if cfg!(windows) { "Osmium.exe" } else { "Osmium" };
    let mut found = None;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let n = f.name()?.replace('\\', "/");
        if n.ends_with(&format!("/{exe_name}")) || n == exe_name {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            found = Some(buf);
            break;
        }
    }
    let new_exe = found.context("Osmium.exe not found in the update")?;
    if new_exe.len() < 1_000_000 { bail!("update looks incomplete"); }
    let me = std::env::current_exe()?;
    let old = me.with_extension("old");
    let _ = std::fs::remove_file(&old);
    // Windows lets a running program be renamed, not overwritten.
    std::fs::rename(&me, &old).context("couldn't replace Osmium (is the folder read-only?)")?;
    if let Err(e) = std::fs::write(&me, &new_exe) {
        let _ = std::fs::rename(&old, &me);
        return Err(e).context("couldn't write the new version");
    }
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&me, std::fs::Permissions::from_mode(0o755)); }
    engine.save();
    let _ = std::process::Command::new(&me).arg("--after-update").spawn();
    std::process::exit(0);
}

/// Removes the previous version left behind by an update.
pub fn cleanup_old() {
    if let Ok(me) = std::env::current_exe() { let _ = std::fs::remove_file(me.with_extension("old")); }
}

/// Weekly `yt-dlp -U` so video sites keep working.
pub async fn refresh_tools(engine: &Arc<Engine>) {
    let (on, last) = { let s = engine.settings.lock(); (s.auto_update_tools, s.tools_checked) };
    let now = crate::util::now_secs();
    if !on || now.saturating_sub(last) < 7 * 86400 { return; }
    if let Some(y) = crate::media::ytdlp(engine) {
        #[allow(unused_mut)]
        let mut c = tokio::process::Command::new(y);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000);
        let _ = c.arg("-U").output().await;
    }
    let mut s = engine.settings.lock().clone();
    s.tools_checked = now;
    engine.apply_settings(s);
    *engine.ytdlp_status.lock() = crate::media::status_line(engine).await;
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::newer("v0.3.0", "0.2.9"));
        assert!(!super::newer("v0.2.0", "0.2.0"));
        assert!(super::newer("1.0", "0.9.9"));
        assert!(!super::newer("0.1.5", "0.2.0"));
    }
}
