use std::path::{Path, PathBuf};

pub fn fmt_bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{b} B") } else { format!("{v:.2} {}", U[i]) }
}

pub fn fmt_speed(bps: f64) -> String {
    if bps < 1.0 { return String::new(); }
    format!("{}/s", fmt_bytes(bps as u64))
}

pub fn fmt_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 { return String::new(); }
    let s = secs as u64;
    if s >= 86400 { return format!("{}d {}h", s / 86400, (s % 86400) / 3600); }
    if s >= 3600 { return format!("{}h {}m", s / 3600, (s % 3600) / 60); }
    if s >= 60 { return format!("{}m {}s", s / 60, s % 60); }
    format!("{s}s")
}

pub fn sanitize_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_string();
    // Windows reserved names
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if reserved.contains(&stem.as_str()) { out = format!("_{out}"); }
    if out.chars().count() > 200 { out = out.chars().take(200).collect(); }
    if out.is_empty() { "download".into() } else { out }
}

pub fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().replace('+', " ")
}

/// Last path segment of a URL, decoded.
pub fn filename_from_url(u: &str) -> Option<String> {
    let parsed = url::Url::parse(u).ok()?;
    let seg = parsed.path_segments()?.filter(|s| !s.is_empty()).last()?.to_string();
    let d = percent_encoding::percent_decode_str(&seg).decode_utf8_lossy().to_string();
    if d.is_empty() { None } else { Some(d) }
}

/// URL fragment used by file hosts as a filename hint (e.g. `...#Game.part01.rar`).
pub fn filename_from_fragment(u: &str) -> Option<String> {
    let parsed = url::Url::parse(u).ok()?;
    let f = parsed.fragment()?;
    let d = percent_encoding::percent_decode_str(f).decode_utf8_lossy().to_string();
    if d.contains('.') && d.len() > 2 { Some(d) } else { None }
}

pub fn filename_from_content_disposition(h: &str) -> Option<String> {
    // RFC 5987: filename*=UTF-8''name
    for part in h.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("filename*=").or_else(|| p.strip_prefix("FILENAME*=")) {
            let v = v.trim_matches('"');
            let v = v.splitn(3, '\'').last().unwrap_or(v);
            let d = percent_encoding::percent_decode_str(v).decode_utf8_lossy().to_string();
            if !d.is_empty() { return Some(d); }
        }
    }
    for part in h.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("FILENAME=")) {
            let v = v.trim().trim_matches('"').to_string();
            if !v.is_empty() { return Some(v); }
        }
    }
    None
}

/// Returns `dir/name`, adding " (1)", " (2)"... if a file with that name (or its partial) exists.
pub fn unique_path(dir: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    let p = dir.join(name);
    let free = |p: &Path| !p.exists() && !part_path(p).exists() && !taken.iter().any(|t| t == p);
    if free(&p) { return p; }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1.. {
        let c = dir.join(format!("{stem} ({n}){ext}"));
        if free(&c) { return c; }
    }
    unreachable!()
}

pub fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".osmpart");
    PathBuf::from(s)
}

pub fn meta_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".osmpart.json");
    PathBuf::from(s)
}

/// Opens a folder (or selects a file) in the system file manager.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if path.is_file() {
            let _ = std::process::Command::new("explorer")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn();
        } else {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "android")]
    if path.is_file() { crate::plat::open_file(path); }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let target = if path.is_file() { path.parent().unwrap_or(path) } else { path };
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

/// Guess a package (folder) name from a multi-part filename like
/// `Name_--_example.site_--_.part01.rar` → `Name`.
pub fn package_name_from_file(name: &str) -> String {
    let mut n = name.to_string();
    let re = regex::Regex::new(r"(?i)(\.part\d+)?\.(rar|zip|7z|bin|iso|exe)(\.\d{3})?$|\.\d{3}$").unwrap();
    n = re.replace(&n, "").to_string();
    // Uploaders often tag names like "Name_--_example.site_--_.part01.rar": drop the tag.
    let re2 = regex::Regex::new(r"(?i)_?-{2,}_?[a-z0-9-]+\.(?:site|com|net|org|to|cc|io|ru)_?-{2,}_?").unwrap();
    n = re2.replace_all(&n, "").to_string();
    let n = n.replace('_', " ").trim_matches([' ', '-', '.']).to_string();
    sanitize_filename(&n)
}

fn beside(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// Writes a small file so that a crash or power cut leaves either the old one or the new one,
/// never half of one.
pub fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = beside(path, ".tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// Reads a saved JSON file. A damaged one is kept aside as `.broken` and the last good copy is used.
pub fn read_saved<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let (bak, bytes) = (beside(path, ".bak"), std::fs::read(path).ok());
    if let Some(b) = &bytes {
        if let Ok(v) = serde_json::from_slice(b) {
            let _ = replace_file(&bak, b);
            return Some(v);
        }
        let _ = std::fs::copy(path, beside(path, ".broken"));
    }
    serde_json::from_slice(&std::fs::read(bak).ok()?).ok()
}

/// The first `n` characters.
pub fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Positional write that doesn't move a shared cursor.
pub fn write_all_at(f: &std::fs::File, mut buf: &[u8], mut off: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(f, buf, off)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(f, buf, off)?;
        if n == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "write returned 0"));
        }
        buf = &buf[n..];
        off += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_settings_file_falls_back_to_the_last_good_one() {
        let d = std::env::temp_dir().join(format!("osm-saved-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("x.json");
        assert_eq!(read_saved::<Vec<u32>>(&p), None);
        replace_file(&p, b"[1,2]").unwrap();
        assert_eq!(read_saved::<Vec<u32>>(&p), Some(vec![1, 2]));
        // What a power cut leaves behind.
        std::fs::write(&p, [0u8; 5]).unwrap();
        assert_eq!(read_saved::<Vec<u32>>(&p), Some(vec![1, 2]));
        assert!(d.join("x.json.broken").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clip_counts_letters_not_bytes() {
        assert_eq!(clip("né漢字", 3), "né漢");
    }

    #[test]
    fn names() {
        assert_eq!(package_name_from_file("Some_Project_--_example.site_--_.part01.rar"), "Some Project");
        assert_eq!(package_name_from_file("setup-selective-english.bin"), "setup-selective-english");
        assert_eq!(filename_from_content_disposition("attachment; filename=\"a b.zip\""), Some("a b.zip".into()));
        assert_eq!(filename_from_content_disposition("attachment; filename*=UTF-8''%E2%82%AC.txt"), Some("€.txt".into()));
        assert_eq!(sanitize_filename("a:b?.txt"), "a_b_.txt");
        assert_eq!(filename_from_fragment("https://fuckingfast.co/abc#Game.part01.rar").as_deref(), Some("Game.part01.rar"));
    }
}

/// Move a file or folder to the Recycle Bin. False if that isn't possible here.
pub fn recycle(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::{SHFileOperationW, SHFILEOPSTRUCTW, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT};
        let Ok(abs) = std::fs::canonicalize(path) else { return false };
        let s = abs.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        // The list of paths ends with two NULs.
        let mut from: Vec<u16> = std::ffi::OsStr::new(s).encode_wide().collect();
        from.extend([0, 0]);
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
        unsafe { SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0 }
    }
    #[cfg(not(windows))]
    { let _ = path; false }
}
