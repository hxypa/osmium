//! "Is this file safe?" — a local inspection plus an optional VirusTotal check,
//! turned into a plain-English verdict that a beginner can act on.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Verdict {
    Safe,
    LooksOk,
    Unknown,
    Caution,
    Danger,
}

impl Verdict {
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Safe => "SAFE",
            Verdict::LooksOk => "LOOKS OK",
            Verdict::Unknown => "UNCHECKED",
            Verdict::Caution => "CAUTION",
            Verdict::Danger => "DANGER",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Level {
    Good,
    Info,
    Warn,
    Bad,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct VtResult {
    pub found: bool,
    pub malicious: u32,
    pub suspicious: u32,
    pub engines: u32,
    pub labels: Vec<String>,
    pub link: String,
    pub crack_only: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct FileFinding {
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub sha256: String,
    pub verdict: Verdict,
    pub notes: Vec<(Level, String)>,
    pub vt: Option<VtResult>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ScanReport {
    pub path: PathBuf,
    pub verdict: Verdict,
    pub headline: String,
    pub notes: Vec<(Level, String)>,
    pub files: Vec<FileFinding>,
    pub vt_used: bool,
    pub at: u64,
}

// ---------------------------------------------------------------- file typing

fn ext_of(name: &str) -> String {
    name.rsplit('.').next().filter(|e| e.len() < name.len()).unwrap_or("").to_ascii_lowercase()
}

const RUNNABLE: &[&str] = &["exe", "msi", "scr", "com", "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "lnk", "pif", "cpl", "jar", "reg", "dll", "sys"];
const SCRIPTS: &[&str] = &["bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "reg"];
const HARMLESS_EXT: &[&str] = &["mp4", "mkv", "webm", "avi", "mov", "mp3", "flac", "m4a", "wav", "ogg", "opus", "jpg", "jpeg", "png", "gif", "webp", "pdf", "txt", "nfo", "srt", "ass", "epub"];

fn sniff(head: &[u8], name: &str) -> &'static str {
    let h = |m: &[u8]| head.starts_with(m);
    if h(b"MZ") { return "Windows program"; }
    if h(b"Rar!\x1a\x07") { return "RAR archive"; }
    if h(b"PK\x03\x04") || h(b"PK\x05\x06") { return "ZIP archive"; }
    if h(b"7z\xbc\xaf\x27\x1c") { return "7-Zip archive"; }
    if h(b"%PDF") { return "PDF document"; }
    if h(b"\x7fELF") { return "Linux program"; }
    if h(b"\x1a\x45\xdf\xa3") { return "video (Matroska/WebM)"; }
    if head.len() > 8 && &head[4..8] == b"ftyp" { return "video/audio (MP4)"; }
    if h(b"ID3") || h(b"\xff\xfb") || h(b"fLaC") || h(b"OggS") { return "audio"; }
    if h(b"\x89PNG") || h(b"\xff\xd8\xff") || h(b"GIF8") { return "image"; }
    if h(b"MSCF") { return "Windows cabinet"; }
    if h(b"\xd0\xcf\x11\xe0") { return "Office/MSI container"; }
    if h(b"L\x00\x00\x00\x01\x14\x02\x00") { return "Windows shortcut"; }
    if h(b"d8:announce") || h(b"d4:info") || h(b"d13:announce") { return "torrent file"; }
    let e = ext_of(name);
    if SCRIPTS.contains(&e.as_str()) { return "script"; }
    if e == "bin" { return "data (.bin)"; }
    if head.iter().take(512).all(|b| b.is_ascii_graphic() || b.is_ascii_whitespace()) { return "text"; }
    "data"
}

fn entropy(b: &[u8]) -> f64 {
    if b.is_empty() { return 0.0; }
    let mut c = [0u64; 256];
    for &x in b { c[x as usize] += 1; }
    let n = b.len() as f64;
    c.iter().filter(|&&v| v > 0).map(|&v| { let p = v as f64 / n; -p * p.log2() }).sum()
}

fn contains(hay: &[u8], needle: &str) -> bool {
    let n = needle.as_bytes();
    if hay.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n)) { return true; }
    // UTF-16LE form, as used inside Windows programs
    let wide: Vec<u8> = n.iter().flat_map(|&c| [c, 0]).collect();
    hay.windows(wide.len()).any(|w| w == wide.as_slice())
}

struct PeInfo {
    signed: bool,
    sections: Vec<(String, f64)>,
    is_dll: bool,
}

fn parse_pe(buf: &[u8]) -> Option<PeInfo> {
    let rd16 = |o: usize| buf.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let rd32 = |o: usize| buf.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let pe = rd32(0x3c)? as usize;
    if buf.get(pe..pe + 4)? != b"PE\0\0" { return None; }
    let nsec = rd16(pe + 6)? as usize;
    let chars = rd16(pe + 22)?;
    let opt_size = rd16(pe + 20)? as usize;
    let opt = pe + 24;
    let magic = rd16(opt)?;
    let dd = if magic == 0x20b { opt + 112 } else { opt + 96 };
    let sec_dir_size = rd32(dd + 4 * 8 + 4).unwrap_or(0);
    let mut sections = Vec::new();
    let st = opt + opt_size;
    for i in 0..nsec.min(40) {
        let s = st + i * 40;
        let name = String::from_utf8_lossy(buf.get(s..s + 8)?).trim_end_matches('\0').to_string();
        let raw_size = rd32(s + 16)? as usize;
        let raw_ptr = rd32(s + 20)? as usize;
        let data = buf.get(raw_ptr..(raw_ptr + raw_size).min(buf.len())).unwrap_or(&[]);
        sections.push((name, entropy(data)));
    }
    Some(PeInfo { signed: sec_dir_size > 0, sections, is_dll: chars & 0x2000 != 0 })
}

/// Text found inside a program that tells us what it is or what it might do.
const INSTALLERS: &[(&str, &str)] = &[
    ("Inno Setup", "Inno Setup installer — the format FitGirl, DODI and most repacks use"),
    ("Nullsoft", "NSIS installer (common for free software and some repacks)"),
    ("7zS.sfx", "7-Zip self-extracting archive"),
    ("WixBundle", "WiX/MSI installer"),
    ("InstallShield", "InstallShield installer"),
];

const RED_FLAGS: &[(&str, &str)] = &[
    ("vssadmin delete shadows", "deletes Windows backup copies (typical of ransomware)"),
    ("stratum+tcp://", "contains a crypto-mining pool address"),
    ("xmrig", "mentions XMRig, a crypto-miner"),
    ("Add-MpPreference -ExclusionPath", "tries to add a Windows Defender exclusion"),
    ("Set-MpPreference -DisableRealtimeMonitoring", "tries to switch off Windows Defender"),
    ("\\Login Data", "reads saved browser passwords (typical of info-stealers)"),
    ("discord.com/api/webhooks", "sends data to a Discord webhook (typical of stealers)"),
    ("api.telegram.org/bot", "talks to a Telegram bot (often used by stealers)"),
    ("FromBase64String", "decodes hidden PowerShell code"),
    ("-EncodedCommand", "runs hidden PowerShell commands"),
];

const SOFT_FLAGS: &[(&str, &str)] = &[
    ("\\CurrentVersion\\Run", "can register itself to start with Windows"),
    ("schtasks /create", "can create scheduled tasks"),
    ("bcdedit", "touches boot settings"),
];

fn read_sample(path: &Path, len: u64) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut head = vec![0u8; size.min(len) as usize];
    f.read_exact(&mut head)?;
    let mut tail = Vec::new();
    if size > len * 2 {
        f.seek(SeekFrom::Start(size - len))?;
        tail = vec![0u8; len as usize];
        f.read_exact(&mut tail)?;
    }
    Ok((head, tail))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn md5_file(path: &Path) -> Result<String> {
    // Tiny MD5 so we can check repackers' .md5 lists without another dependency.
    let mut f = std::fs::File::open(path)?;
    let mut m = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        m.update(&buf[..n]);
    }
    Ok(m.hex())
}

fn inspect(path: &Path) -> Result<FileFinding> {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let size = std::fs::metadata(path)?.len();
    let (head, tail) = read_sample(path, 8 << 20)?;
    let kind = sniff(&head, &name).to_string();
    let e = ext_of(&name);
    let mut notes: Vec<(Level, String)> = Vec::new();

    // Disguises: a program pretending to be a video/document, or "movie.mp4.exe".
    let parts: Vec<String> = name.to_ascii_lowercase().split('.').map(|s| s.to_string()).collect();
    if parts.len() >= 3 {
        let inner = &parts[parts.len() - 2];
        if HARMLESS_EXT.contains(&inner.as_str()) && RUNNABLE.contains(&e.as_str()) {
            notes.push((Level::Bad, format!("double extension “.{inner}.{e}” — a program dressed up as a {inner} file")));
        }
    }
    if kind == "Windows program" && HARMLESS_EXT.contains(&e.as_str()) {
        notes.push((Level::Bad, format!("named .{e} but is actually a Windows program")));
    }
    if matches!(e.as_str(), "scr" | "pif" | "hta" | "vbs" | "vbe" | "jse" | "wsf") {
        notes.push((Level::Warn, format!(".{e} files can run code and are rarely needed in a download")));
    } else if SCRIPTS.contains(&e.as_str()) {
        notes.push((Level::Info, format!("script (.{e}) — open it in Notepad to see what it does before running")));
    }
    if e == "lnk" {
        notes.push((Level::Warn, "shortcut file — downloaded shortcuts are a common malware trick".into()));
    }

    if kind == "Windows program" {
        let blob: Vec<u8> = head.iter().chain(tail.iter()).copied().collect();
        if let Some(pe) = parse_pe(&head) {
            if pe.signed { notes.push((Level::Good, "has a digital signature".into())); }
            else { notes.push((Level::Info, "not digitally signed (normal for repacks and indie tools)".into())); }
            if pe.is_dll { notes.push((Level::Info, "library (.dll) — only runs when a program loads it".into())); }
            if pe.sections.iter().any(|(n, _)| n.starts_with("UPX")) {
                notes.push((Level::Warn, "compressed with UPX (hides its code; used by both cracks and malware)".into()));
            }
            let hot = pe.sections.iter().filter(|(n, en)| *en > 7.4 && (n == ".text" || n == "CODE")).count();
            if hot > 0 { notes.push((Level::Warn, "code section looks encrypted/packed".into())); }
            if pe.sections.iter().any(|(n, _)| n.starts_with(".vmp") || n.starts_with(".themida") || n == ".enigma1") {
                notes.push((Level::Info, "protected with a commercial protector (VMProtect/Themida/Enigma)".into()));
            }
        }
        for (needle, what) in INSTALLERS {
            if contains(&blob, needle) { notes.push((Level::Good, (*what).into())); break; }
        }
        for (needle, what) in RED_FLAGS {
            if contains(&blob, needle) { notes.push((Level::Bad, (*what).into())); }
        }
        for (needle, what) in SOFT_FLAGS {
            if contains(&blob, needle) { notes.push((Level::Info, (*what).into())); }
        }
    }

    if kind == "ZIP archive" {
        if let Ok(f) = std::fs::File::open(path) {
            if let Ok(mut z) = zip::ZipArchive::new(f) {
                let mut progs = 0;
                for i in 0..z.len().min(5000) {
                    if let Ok(entry) = z.by_index_raw(i) {
                        let raw = entry.name().map(|s| s.to_string()).unwrap_or_default();
                        let n = raw.to_ascii_lowercase();
                        let ee = ext_of(&n);
                        if RUNNABLE.contains(&ee.as_str()) { progs += 1; }
                        let ps: Vec<&str> = n.rsplit('/').next().unwrap_or("").split('.').collect();
                        if ps.len() >= 3 && HARMLESS_EXT.contains(&ps[ps.len() - 2]) && RUNNABLE.contains(&ee.as_str()) {
                            notes.push((Level::Bad, format!("archive hides a disguised program: {raw}")));
                        }
                    }
                }
                notes.push((Level::Info, format!("{} files inside, {progs} runnable", z.len())));
                if z.len() == 1 && progs == 1 && size < 5 << 20 {
                    notes.push((Level::Warn, "a small archive holding a single program is a common malware pattern".into()));
                }
            }
        }
    }
    if kind == "RAR archive" && name.to_ascii_lowercase().contains(".part") {
        notes.push((Level::Info, "part of a multi-part RAR; extract part1 once every part is downloaded".into()));
    }

    let verdict = local_verdict(&notes, &kind);
    Ok(FileFinding { name, kind, size, sha256: String::new(), verdict, notes, vt: None })
}

fn local_verdict(notes: &[(Level, String)], kind: &str) -> Verdict {
    if notes.iter().any(|n| n.0 == Level::Bad) { return Verdict::Danger; }
    if notes.iter().any(|n| n.0 == Level::Warn) { return Verdict::Caution; }
    match kind {
        "Windows program" | "script" | "Windows shortcut" | "Office/MSI container" => Verdict::Unknown,
        _ => Verdict::LooksOk,
    }
}

// ---------------------------------------------------------------- repack checksums

/// Looks for *.md5 lists (FitGirl ships them in an MD5 folder) and checks every listed file.
fn verify_md5_lists(root: &Path, report: &mut Vec<(Level, String)>) {
    let mut lists = Vec::new();
    for entry in walk(root, 3) {
        if ext_of(&entry.to_string_lossy()) == "md5" { lists.push(entry); }
    }
    if lists.is_empty() { return; }
    let (mut ok, mut bad, mut missing) = (0, Vec::new(), 0);
    for list in lists {
        let Ok(text) = std::fs::read_to_string(&list) else { continue };
        let base = list.parent().unwrap_or(root);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(';') || line.len() < 34 { continue; }
            let (hash, rest) = line.split_at(32);
            if !hash.chars().all(|c| c.is_ascii_hexdigit()) { continue; }
            let rel = rest.trim().trim_start_matches('*').replace('\\', "/");
            // Lists usually sit one folder below the files (MD5/…), so try both.
            let stripped = rel.trim_start_matches("../").trim_start_matches("./").to_string();
            let candidates = [base.join(&rel), base.parent().unwrap_or(base).join(&rel), root.join(&rel), root.join(&stripped), base.join(&stripped)];
            let Some(f) = candidates.iter().find(|p| p.is_file()) else { missing += 1; continue };
            match md5_file(f) {
                Ok(h) if h.eq_ignore_ascii_case(hash) => ok += 1,
                _ => bad.push(rel.clone()),
            }
        }
    }
    if !bad.is_empty() {
        report.push((Level::Bad, format!("{} file(s) don't match the repacker's checksums ({}) — re-download them", bad.len(), bad.iter().take(3).cloned().collect::<Vec<_>>().join(", "))));
    } else if ok > 0 {
        report.push((Level::Good, format!("all {ok} files match the repacker's MD5 checksums (nothing corrupted or swapped)")));
    }
    if missing > 0 {
        report.push((Level::Info, format!("{missing} listed file(s) not present (optional parts you skipped?)")));
    }
}

fn walk(root: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if root.is_file() { out.push(root.to_path_buf()); return out; }
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 { out.extend(walk(&p, depth - 1)); }
        } else if !p.to_string_lossy().ends_with(".osmpart") && !p.to_string_lossy().ends_with(".osmpart.json") {
            out.push(p);
        }
    }
    out
}

// ---------------------------------------------------------------- VirusTotal

static VT_GATE: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);

/// Free VirusTotal keys allow 4 requests a minute.
async fn vt_wait() {
    let mut g = VT_GATE.lock().await;
    if let Some(t) = *g {
        let gap = Duration::from_millis(15_500);
        if t.elapsed() < gap { tokio::time::sleep(gap - t.elapsed()).await; }
    }
    *g = Some(Instant::now());
}

const CRACK_WORDS: &[&str] = &["hacktool", "crack", "keygen", "patcher", "patch", "riskware", "pua", "unwanted", "kms", "activator", "gametool", "tool.", "not-a-virus", "grayware", "potentially"];
const MALWARE_WORDS: &[&str] = &["trojan", "ransom", "stealer", "backdoor", "miner", "coinminer", "spy", "rat", "worm", "redline", "lumma", "vidar", "raccoon", "agenttesla", "dropper", "downloader", "banker", "injector"];

fn vt_parse(v: &serde_json::Value, sha: &str) -> VtResult {
    let a = &v["data"]["attributes"];
    let st = &a["last_analysis_stats"];
    let g = |k: &str| st[k].as_u64().unwrap_or(0) as u32;
    let mut labels: Vec<String> = Vec::new();
    if let Some(res) = a["last_analysis_results"].as_object() {
        for r in res.values() {
            if r["category"] == "malicious" || r["category"] == "suspicious" {
                if let Some(l) = r["result"].as_str() {
                    if !labels.iter().any(|x| x == l) { labels.push(l.to_string()); }
                }
            }
        }
    }
    let lower: Vec<String> = labels.iter().map(|l| l.to_ascii_lowercase()).collect();
    let real = lower.iter().filter(|l| MALWARE_WORDS.iter().any(|w| l.contains(w)) && !CRACK_WORDS.iter().any(|w| l.contains(w))).count();
    let crackish = lower.iter().filter(|l| CRACK_WORDS.iter().any(|w| l.contains(w))).count();
    labels.truncate(6);
    VtResult {
        found: true,
        malicious: g("malicious"),
        suspicious: g("suspicious"),
        engines: g("malicious") + g("suspicious") + g("undetected") + g("harmless"),
        crack_only: real == 0 && crackish > 0,
        labels,
        link: format!("https://www.virustotal.com/gui/file/{sha}"),
    }
}

async fn vt_lookup(client: &reqwest::Client, key: &str, sha: &str) -> Result<Option<VtResult>> {
    vt_wait().await;
    let r = client.get(format!("https://www.virustotal.com/api/v3/files/{sha}")).header("x-apikey", key).send().await?;
    match r.status().as_u16() {
        404 => Ok(None),
        401 | 403 => bail!("VirusTotal rejected the API key"),
        429 => bail!("VirusTotal limit reached, try again in a minute"),
        s if s >= 400 => bail!("VirusTotal error {s}"),
        _ => Ok(Some(vt_parse(&r.json().await?, sha))),
    }
}

async fn vt_upload(client: &reqwest::Client, key: &str, path: &Path, sha: &str) -> Result<Option<VtResult>> {
    let size = std::fs::metadata(path)?.len();
    if size > 650 << 20 { return Ok(None); }
    let url = if size > 32 << 20 {
        vt_wait().await;
        let v: serde_json::Value = client.get("https://www.virustotal.com/api/v3/files/upload_url").header("x-apikey", key).send().await?.json().await?;
        v["data"].as_str().context("no upload url")?.to_string()
    } else {
        "https://www.virustotal.com/api/v3/files".to_string()
    };
    let bytes = tokio::fs::read(path).await?;
    let part = reqwest::multipart::Part::bytes(bytes).file_name(path.file_name().unwrap().to_string_lossy().to_string());
    vt_wait().await;
    let r = client.post(url).header("x-apikey", key).multipart(reqwest::multipart::Form::new().part("file", part)).send().await?;
    if !r.status().is_success() { bail!("upload failed ({})", r.status()); }
    // Analysis takes a minute or two; poll the file report.
    for _ in 0..12 {
        tokio::time::sleep(Duration::from_secs(20)).await;
        if let Some(v) = vt_lookup(client, key, sha).await? {
            if v.engines > 0 { return Ok(Some(v)); }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- putting it together

pub async fn scan(engine: Arc<Engine>, path: PathBuf) -> ScanReport {
    let settings = engine.settings.lock().clone();
    let key = settings.vt_api_key.trim().to_string();
    let p2 = path.clone();
    // Local inspection is disk-heavy, run it off the async threads.
    let (mut files, mut notes) = tokio::task::spawn_blocking(move || {
        let mut files = Vec::new();
        let mut notes = Vec::new();
        let all = walk(&p2, 4);
        if all.is_empty() { notes.push((Level::Info, "nothing to scan here yet".to_string())); }
        for f in all.iter().take(400) {
            if let Ok(mut ff) = inspect(f) {
                if ff.kind == "Windows program" || ff.kind == "script" || ff.kind == "Office/MSI container" || ff.kind.contains("archive") || ff.size < 64 << 20 || all.len() == 1 {
                    ff.sha256 = sha256_file(f).unwrap_or_default();
                }
                files.push(ff);
            }
        }
        if p2.is_dir() { verify_md5_lists(&p2, &mut notes); }
        (files, notes)
    })
    .await
    .unwrap_or_default();

    // VirusTotal: hash lookups for anything that can run (plus single files), upload only if allowed.
    let mut vt_used = false;
    if !key.is_empty() {
        let single = files.len() == 1;
        let targets: Vec<usize> = files.iter().enumerate()
            .filter(|(_, f)| !f.sha256.is_empty() && (single || matches!(f.kind.as_str(), "Windows program" | "script" | "Office/MSI container" | "ZIP archive")))
            .map(|(i, _)| i).take(8).collect();
        for i in targets {
            vt_used = true;
            let sha = files[i].sha256.clone();
            match vt_lookup(&engine.client, &key, &sha).await {
                Ok(Some(v)) => files[i].vt = Some(v),
                Ok(None) => {
                    if settings.vt_upload {
                        let fp = if path.is_file() { path.clone() } else { find_named(&path, &files[i].name).unwrap_or_default() };
                        match vt_upload(&engine.client, &key, &fp, &sha).await {
                            Ok(Some(v)) => files[i].vt = Some(v),
                            Ok(None) => files[i].notes.push((Level::Info, "uploaded to VirusTotal; results not ready yet — scan again later".into())),
                            Err(e) => files[i].notes.push((Level::Info, format!("VirusTotal upload: {e}"))),
                        }
                    } else {
                        files[i].vt = Some(VtResult { found: false, ..Default::default() });
                    }
                }
                Err(e) => { notes.push((Level::Info, format!("{e}"))); break; }
            }
        }
    }

    for f in files.iter_mut() {
        if let Some(v) = &f.vt {
            if !v.found {
                f.notes.push((Level::Info, "VirusTotal has never seen this file (new or unique)".into()));
            } else if v.malicious + v.suspicious == 0 {
                f.notes.push((Level::Good, format!("0 of {} antivirus engines flag it", v.engines)));
                if f.verdict != Verdict::Danger && f.verdict != Verdict::Caution { f.verdict = Verdict::Safe; }
            } else if v.crack_only {
                f.notes.push((Level::Warn, format!("{} of {} engines flag it as a crack/hack tool — expected for cracked games, not a virus label", v.malicious + v.suspicious, v.engines)));
                f.verdict = f.verdict.max(Verdict::Caution);
            } else if v.malicious >= 5 {
                f.notes.push((Level::Bad, format!("{} of {} engines detect malware ({})", v.malicious, v.engines, v.labels.iter().take(3).cloned().collect::<Vec<_>>().join(", "))));
                f.verdict = Verdict::Danger;
            } else {
                f.notes.push((Level::Warn, format!("{} of {} engines flag it ({}) — likely a false positive, but be careful", v.malicious + v.suspicious, v.engines, v.labels.iter().take(2).cloned().collect::<Vec<_>>().join(", "))));
                f.verdict = f.verdict.max(Verdict::Caution);
            }
        }
    }

    let mut verdict = files.iter().map(|f| f.verdict).max().unwrap_or(Verdict::Unknown);
    if notes.iter().any(|n| n.0 == Level::Bad) { verdict = Verdict::Danger; }
    let md5_ok = notes.iter().any(|n| n.0 == Level::Good);
    if verdict == Verdict::Unknown && md5_ok { verdict = Verdict::LooksOk; }
    if !vt_used && key.is_empty() && files.iter().any(|f| f.kind == "Windows program") {
        notes.push((Level::Info, "local check only — add a free VirusTotal key in Settings for a 70-engine scan".into()));
    }
    files.sort_by(|a, b| b.verdict.cmp(&a.verdict).then(b.size.cmp(&a.size)));
    let headline = headline(verdict, &files, md5_ok);
    ScanReport { path, verdict, headline, notes, files, vt_used, at: crate::util::now_secs() }
}

fn find_named(root: &Path, name: &str) -> Option<PathBuf> {
    walk(root, 4).into_iter().find(|p| p.file_name().map(|n| n.to_string_lossy() == name).unwrap_or(false))
}

fn headline(v: Verdict, files: &[FileFinding], md5_ok: bool) -> String {
    let worst = files.first();
    let installer = files.iter().flat_map(|f| f.notes.iter()).find(|n| n.1.contains("installer")).map(|n| n.1.split(" — ").next().unwrap_or("").to_string());
    match v {
        Verdict::Safe => format!("Looks safe.{}{}", installer.map(|i| format!(" {i}.")).unwrap_or_default(), if md5_ok { " Checksums match." } else { "" }),
        Verdict::LooksOk => format!("Nothing suspicious found.{}{}", installer.map(|i| format!(" {i}.")).unwrap_or_default(), if md5_ok { " Checksums match the repacker's list." } else { "" }),
        Verdict::Unknown => "Contains programs that couldn't be checked online. Only run them if you trust the source.".into(),
        Verdict::Caution => match worst {
            Some(f) if f.vt.as_ref().is_some_and(|v| v.crack_only) => format!("{}: flagged as a crack tool. Normal for repacks from the official source; risky from anywhere else.", f.name),
            Some(f) => format!("{}: {}", f.name, f.notes.iter().find(|n| n.0 == Level::Warn).map(|n| n.1.clone()).unwrap_or_else(|| "needs a closer look".into())),
            None => "Needs a closer look.".into(),
        },
        Verdict::Danger => match worst {
            Some(f) if f.verdict == Verdict::Danger => format!("Don't run {}: {}", f.name, f.notes.iter().find(|n| n.0 == Level::Bad).map(|n| n.1.clone()).unwrap_or_default()),
            _ => "Files don't match the repacker's checksums — something is corrupted or was swapped. Re-download before installing.".into(),
        },
    }
}

// ---------------------------------------------------------------- MD5 (RFC 1321)

struct Md5 { s: [u32; 4], buf: Vec<u8>, len: u64 }
impl Md5 {
    fn new() -> Self { Md5 { s: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], buf: Vec::with_capacity(64), len: 0 } }
    fn update(&mut self, mut d: &[u8]) {
        self.len += d.len() as u64;
        if !self.buf.is_empty() {
            let take = (64 - self.buf.len()).min(d.len());
            self.buf.extend_from_slice(&d[..take]);
            d = &d[take..];
            if self.buf.len() == 64 { let b = std::mem::take(&mut self.buf); self.block(&b); }
        }
        while d.len() >= 64 { self.block(&d[..64]); d = &d[64..]; }
        self.buf.extend_from_slice(d);
    }
    fn block(&mut self, b: &[u8]) {
        const S: [u32; 64] = [7,12,17,22,7,12,17,22,7,12,17,22,7,12,17,22,5,9,14,20,5,9,14,20,5,9,14,20,5,9,14,20,4,11,16,23,4,11,16,23,4,11,16,23,4,11,16,23,6,10,15,21,6,10,15,21,6,10,15,21,6,10,15,21];
        static K: std::sync::OnceLock<[u32; 64]> = std::sync::OnceLock::new();
        let k = K.get_or_init(|| std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32));
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes([b[i*4], b[i*4+1], b[i*4+2], b[i*4+3]]));
        let [mut a, mut bb, mut c, mut d] = self.s;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((bb & c) | (!bb & d), i),
                1 => ((d & bb) | (!d & c), (5 * i + 1) % 16),
                2 => (bb ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (bb | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = bb;
            bb = bb.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = t;
        }
        self.s[0] = self.s[0].wrapping_add(a);
        self.s[1] = self.s[1].wrapping_add(bb);
        self.s[2] = self.s[2].wrapping_add(c);
        self.s[3] = self.s[3].wrapping_add(d);
    }
    fn hex(mut self) -> String {
        let bits = self.len.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        while (self.buf.len() + pad.len()) % 64 != 56 { pad.push(0); }
        pad.extend_from_slice(&bits.to_le_bytes());
        let len = self.len;
        self.update(&pad);
        self.len = len;
        self.s.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn md5_known() {
        let mut m = Md5::new(); m.update(b""); assert_eq!(m.hex(), "d41d8cd98f00b204e9800998ecf8427e");
        let mut m = Md5::new(); m.update(b"The quick brown fox jumps over the lazy dog"); assert_eq!(m.hex(), "9e107d9d372bb6826bd81d3542a419d6");
        let mut m = Md5::new(); for _ in 0..1000 { m.update(b"abcdefghij"); }
        assert_eq!(m.hex().len(), 32);
    }
    #[test]
    fn vt_labels() {
        let crack = serde_json::json!({"data":{"attributes":{"last_analysis_stats":{"malicious":3,"suspicious":0,"undetected":60,"harmless":0},
            "last_analysis_results":{"A":{"category":"malicious","result":"HackTool:Win32/Crack"},"B":{"category":"malicious","result":"Riskware.Keygen"},"C":{"category":"malicious","result":"Win32.PUA.Patcher"}}}}});
        let v = vt_parse(&crack, "x");
        assert!(v.crack_only);
        assert_eq!(v.engines, 63);
        let bad = serde_json::json!({"data":{"attributes":{"last_analysis_stats":{"malicious":30,"suspicious":0,"undetected":40,"harmless":0},
            "last_analysis_results":{"A":{"category":"malicious","result":"Trojan.RedLine.Stealer"}}}}});
        assert!(!vt_parse(&bad, "x").crack_only);
    }
    #[test]
    fn disguise() {
        let d = std::env::temp_dir().join("hx_scan_test");
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("movie.mp4.exe");
        std::fs::write(&p, b"MZ\x90\0rest").unwrap();
        let f = inspect(&p).unwrap();
        assert_eq!(f.verdict, Verdict::Danger);
    }
}
