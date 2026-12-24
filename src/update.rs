//! Self-update from GitHub releases, and keeping yt-dlp current.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Available {
    pub tag: String,
    pub url: String,
    /// What the file must add up to, when GitHub says.
    pub sha256: Option<String>,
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

/// How this copy of Osmium was installed, which decides how it updates itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Install {
    /// Windows, installed with the setup program: update by running the new setup silently.
    WindowsSetup,
    /// Windows, unzipped by hand: swap Osmium.exe in place.
    WindowsPortable,
    /// Linux AppImage: replace the AppImage file.
    AppImage,
    /// Android: download the new APK and hand it to the system installer (the phone asks to confirm).
    Android,
    /// Anything else (e.g. built from source): updates are shown, not installed.
    Other,
}

pub fn install_kind() -> Install {
    if crate::plat::ANDROID { return Install::Android; }
    if cfg!(windows) {
        let setup = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false);
        return if setup { Install::WindowsSetup } else { Install::WindowsPortable };
    }
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some() { return Install::AppImage; }
    Install::Other
}

/// Which release file this copy needs.
fn wanted_asset(kind: Install) -> Option<&'static str> {
    Some(match kind {
        Install::WindowsSetup => "Osmium-Setup-x64.exe",
        Install::WindowsPortable => "Osmium-windows-x64-portable.zip",
        Install::AppImage => "Osmium-linux-x86_64.AppImage",
        Install::Android => "Osmium-android.apk",
        Install::Other => return None,
    })
}

/// Looks at the latest release of the configured GitHub repo ("owner/name").
pub async fn check(engine: &Arc<Engine>) -> Result<Option<Available>> {
    let repo = engine.settings.lock().update_repo.trim().trim_matches('/').to_string();
    if repo.is_empty() { return Ok(None); }
    let v: serde_json::Value = engine.client.get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json").send().await?.error_for_status()?.json().await?;
    let tag = v["tag_name"].as_str().context("no release found")?.to_string();
    if !newer(&tag, env!("CARGO_PKG_VERSION")) { return Ok(None); }
    let kind = install_kind();
    let asset = wanted_asset(kind).and_then(|want| v["assets"].as_array()?.iter().find(|x| x["name"].as_str() == Some(want)));
    let sha256 = asset.and_then(|x| x["digest"].as_str()?.strip_prefix("sha256:")).map(String::from);
    let url = asset.and_then(|x| x["browser_download_url"].as_str()).map(String::from).unwrap_or_else(|| format!("https://github.com/{repo}/releases/latest"));
    Ok(Some(Available { tag, url, sha256, notes: v["body"].as_str().unwrap_or("").chars().take(600).collect() }))
}

/// Android: the update was handed to the system installer, which is now waiting for the person.
pub static HANDED_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Can this copy install updates by itself?
pub fn can_install() -> bool { install_kind() != Install::Other }

/// Downloads the new version, puts it in place and restarts.
pub async fn install(engine: &Arc<Engine>, a: &Available, by_itself: bool) -> Result<()> {
    let kind = install_kind();
    if kind == Install::Other { bail!("this copy can't update itself: download the new version from the releases page"); }
    let bytes = engine.client.get(&a.url).send().await?.error_for_status()?.bytes().await?;
    if bytes.len() < 1_000_000 { bail!("update looks incomplete"); }
    if let Some(want) = &a.sha256 {
        use sha2::Digest;
        if !hex::encode(sha2::Sha256::digest(&bytes)).eq_ignore_ascii_case(want) { bail!("the update arrived damaged"); }
    }
    // Something may have started while it was arriving.
    while by_itself && engine.busy() { tokio::time::sleep(std::time::Duration::from_secs(30)).await; }
    engine.save();
    match kind {
        Install::WindowsSetup => {
            // The setup closes Osmium, installs over it and starts it again.
            let setup = std::env::temp_dir().join("Osmium-Setup-update.exe");
            std::fs::write(&setup, &bytes).context("couldn't save the update")?;
            std::process::Command::new(&setup)
                .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/RELAUNCH"])
                .spawn().context("couldn't start the update")?;
            std::process::exit(0);
        }
        Install::WindowsPortable => {
            let new_exe = from_zip(&bytes, "Osmium.exe")?;
            swap_exe(&new_exe)?;
            let me = std::env::current_exe()?;
            let _ = std::process::Command::new(&me).arg("--after-update").spawn();
            std::process::exit(0);
        }
        Install::AppImage => {
            let target = std::path::PathBuf::from(std::env::var_os("APPIMAGE").context("no AppImage path")?);
            let tmp = target.with_extension("AppImage.new");
            std::fs::write(&tmp, &bytes).context("couldn't save the update")?;
            #[cfg(unix)]
            { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?; }
            // Renaming over a running file is fine on Linux: this copy keeps running until it exits.
            std::fs::rename(&tmp, &target).context("couldn't replace the AppImage (is its folder read-only?)")?;
            let _ = std::process::Command::new(&target).arg("--after-update").spawn();
            std::process::exit(0);
        }
        Install::Android => {
            let apk = crate::engine::data_dir().join("Osmium-update.apk");
            std::fs::write(&apk, &bytes).context("couldn't save the update")?;
            crate::plat::install_apk(&apk);
            HANDED_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
            engine.request_repaint();
            Ok(())
        }
        Install::Other => unreachable!(),
    }
}

fn from_zip(bytes: &[u8], name: &str) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("update file is damaged")?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let n = f.name()?.replace('\\', "/");
        if n.ends_with(&format!("/{name}")) || n == name {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    bail!("{name} not found in the update")
}

/// Swap the running Osmium.exe for a new one (Windows lets a running program be renamed, not overwritten).
fn swap_exe(new_exe: &[u8]) -> Result<()> {
    if new_exe.len() < 1_000_000 { bail!("update looks incomplete"); }
    let me = std::env::current_exe()?;
    let old = me.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&me, &old).context("couldn't replace Osmium (is the folder read-only?)")?;
    if let Err(e) = std::fs::write(&me, new_exe) {
        let _ = std::fs::rename(&old, &me);
        return Err(e).context("couldn't write the new version");
    }
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&me, std::fs::Permissions::from_mode(0o755)); }
    Ok(())
}

/// Removes the previous version left behind by an update.
pub fn cleanup_old() {
    if let Ok(me) = std::env::current_exe() { let _ = std::fs::remove_file(me.with_extension("old")); }
    let _ = std::fs::remove_file(std::env::temp_dir().join("Osmium-Setup-update.exe"));
    let _ = std::fs::remove_file(crate::engine::data_dir().join("Osmium-update.apk"));
}

/// Checks now and then; installs by itself when nothing is downloading (if allowed in settings).
pub async fn auto_loop(engine: Arc<Engine>) {
    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
    loop {
        if let Ok(Some(a)) = check(&engine).await {
            *engine.update_available.lock() = Some(a.clone());
            engine.request_repaint();
            // Phones always ask before installing, so there the banner waits for a tap instead.
            let auto = engine.settings.lock().auto_install_updates && !crate::plat::ANDROID;
            if auto && can_install() {
                // Wait for a quiet moment: never interrupt running downloads.
                loop {
                    if !engine.busy() { break; }
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
                crate::tray::notify(&engine, "Updating Osmium", &format!("Installing {} — Osmium restarts in a moment.", a.tag));
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if let Err(e) = install(&engine, &a, true).await {
                    *engine.update_error.lock() = Some(format!("{e:#}"));
                    engine.request_repaint();
                }
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)) => {}
            _ = engine.update_wake.notified() => {}
        }
    }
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
