//! Multi-connection HTTP(S) downloader with dynamic segment splitting and resume.
//!
//! The file is split into N ranges downloaded in parallel. When a connection finishes
//! its range early, it steals half of the largest remaining range (like IDM), so all
//! connections stay busy until the end. Progress is saved next to the file so a
//! download resumes after pause, crash or restart.

use crate::engine::{Engine, Job, JobCtl, Status};
use crate::{hosters, util};
use anyhow::{Context, Result, anyhow, bail};
use futures::StreamExt;
use parking_lot::Mutex;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, RANGE, REFERER};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const MIN_SPLIT: u64 = 2 * 1024 * 1024;
const MAX_TRIES: u32 = 6;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Seg {
    start: u64,
    end: u64,
    pos: u64,
    #[serde(skip)]
    active: bool,
}

#[derive(Serialize, Deserialize)]
struct Meta {
    total: u64,
    segs: Vec<Seg>,
}

impl Meta {
    /// The pieces cover the file exactly once.
    fn fits(&self) -> bool {
        let mut s: Vec<&Seg> = self.segs.iter().collect();
        s.sort_by_key(|s| s.start);
        let mut at = 0;
        s.iter().all(|s| { let ok = s.start == at && s.start <= s.pos && s.pos <= s.end; at = s.end; ok }) && at == self.total
    }
}

pub struct Probe {
    pub size: Option<u64>,
    pub ranges: bool,
    /// The server answered with just the part that was asked for, so several connections work.
    pub partial: bool,
    pub filename: Option<String>,
    pub html: bool,
    pub body: String,
    pub final_url: String,
    /// The server only answered under a browser's name; use it for the download too.
    pub alt_ua: bool,
}

fn headers_for(job: &Job) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(r) = job.referer.as_deref().and_then(|r| HeaderValue::from_str(r).ok()) {
        h.insert(REFERER, r);
    }
    if let Some(c) = job.cookies.as_deref().filter(|c| !c.is_empty()).and_then(|c| HeaderValue::from_str(c).ok()) {
        h.insert(COOKIE, c);
    }
    add_headers(&mut h, &job.headers);
    h
}

fn add_headers(h: &mut HeaderMap, extra: &[(String, String)]) {
    for (k, v) in extra {
        if let (Ok(k), Ok(v)) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
            h.insert(k, v);
        }
    }
}

pub async fn probe(client: &reqwest::Client, url: &str, h: &HeaderMap, use_range: bool) -> Result<Probe> {
    let mut req = client.get(url).headers(h.clone());
    if use_range { req = req.header(RANGE, "bytes=0-0"); }
    let resp = req.send().await.context("connection failed")?;
    let st = resp.status();
    if st.as_u16() == 416 {
        // Zero-byte file or server that dislikes our probe; fall back to a plain request.
        let resp = client.get(url).headers(h.clone()).send().await?;
        if !resp.status().is_success() { bail!("server returned HTTP {}", resp.status()); }
        let final_url = resp.url().to_string();
        return Ok(Probe { size: resp.content_length(), ranges: false, partial: false, filename: None, html: false, body: String::new(), final_url, alt_ua: false });
    }
    if st.as_u16() == 403 && !h.contains_key(reqwest::header::USER_AGENT) {
        // Some servers only talk to browsers; try once more under a browser's name.
        let mut h2 = h.clone();
        h2.insert(reqwest::header::USER_AGENT, HeaderValue::from_static(crate::engine::UA));
        if let Ok(p) = Box::pin(probe(client, url, &h2, use_range)).await {
            return Ok(Probe { alt_ua: true, ..p });
        }
    }
    if !st.is_success() {
        bail!("server returned HTTP {st}");
    }
    let hdr = |k| resp.headers().get(k).and_then(|v: &HeaderValue| v.to_str().ok()).map(|s| s.to_string());
    let html = hdr(CONTENT_TYPE).map(|c| c.to_ascii_lowercase().starts_with("text/html")).unwrap_or(false);
    let filename = hdr(CONTENT_DISPOSITION)
        .and_then(|cd| util::filename_from_content_disposition(&cd))
        .or_else(|| util::filename_from_url(resp.url().as_str()).filter(|n| n.contains('.')));
    let partial = st.as_u16() == 206;
    let (size, ranges) = if partial {
        let size = hdr(CONTENT_RANGE).and_then(|cr| cr.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()));
        (size, size.is_some())
    } else {
        let ar = hdr(reqwest::header::ACCEPT_RANGES).map(|v| v.eq_ignore_ascii_case("bytes")).unwrap_or(false);
        (resp.content_length(), ar && use_range)
    };
    let final_url = resp.url().to_string();
    // Keep the page text so unknown hosts can be handled generically.
    let body = if html { resp.text().await.unwrap_or_default() } else { String::new() };
    Ok(Probe { size, ranges, partial, filename, html, body, final_url, alt_ua: false })
}

pub async fn run(ctl: &JobCtl) -> Result<()> {
    let engine = ctl.engine.clone();
    let client = engine.client.clone();
    let job = ctl.job().context("job removed")?;
    ctl.set_detail("resolving link…");
    let resolution = if let Some(d) = job.direct.clone() {
        // Unlocked by a person in the solver window: go straight to the file.
        hosters::Resolution::One(hosters::Resolved { url: d, hoster: None, ..Default::default() })
    } else {
        tokio::select! {
            r = hosters::resolve(&client, &job.source) => r?,
            _ = ctl.token.cancelled() => bail!("cancelled"),
        }
    };
    let mut resolved = match resolution {
        hosters::Resolution::One(r) => r,
        hosters::Resolution::Many { folder, items } => {
            // A folder/list: replace this entry with one download per file.
            engine.expand(job.id, folder, items);
            return Ok(());
        }
    };
    let mut headers = headers_for(&job);
    add_headers(&mut headers, &resolved.headers);
    ctl.set_detail("connecting…");
    let mut p = tokio::select! {
        r = probe(&client, &resolved.url, &headers, !resolved.no_ranges) => r?,
        _ = ctl.token.cancelled() => bail!("cancelled"),
    };
    let looks_html_file = |p: &Probe, r: &hosters::Resolved| r.filename.as_deref().or(p.filename.as_deref())
        .map(|n| { let n = n.to_ascii_lowercase(); n.ends_with(".html") || n.ends_with(".htm") })
        .unwrap_or(false);
    if p.html && !looks_html_file(&p, &resolved) && resolved.hoster.is_none() {
        // Unknown host gave us a page: look for a refresh, a free-download form, or a lone download link.
        ctl.set_detail("looking for the download on the page…");
        if let Some(r) = hosters::generic_page(&client, &p.final_url, &p.body, 0).await? {
            add_headers(&mut headers, &r.headers);
            resolved = hosters::Resolved { filename: resolved.filename.clone().or(r.filename.clone()), ..r };
            p = probe(&client, &resolved.url, &headers, !resolved.no_ranges).await?;
        }
    }
    if p.alt_ua { headers.insert(reqwest::header::USER_AGENT, HeaderValue::from_static(crate::engine::UA)); }
    if p.html && !looks_html_file(&p, &resolved) {
        if let Some(h) = &resolved.hoster {
            bail!("{h} returned a web page instead of the file (link expired or limit reached)");
        }
        bail!("link opens a web page, not a file — press “solve it here” to open it and press download");
    }

    let path = match job.file_path.clone() {
        Some(fp) => fp,
        None => {
            std::fs::create_dir_all(&job.dir).with_context(|| format!("can't create folder {}", job.dir.display()))?;
            let name = p.filename.clone()
                .or(resolved.filename.clone())
                .or_else(|| util::filename_from_url(&resolved.url))
                .unwrap_or_else(|| job.name.clone());
            let name = util::sanitize_filename(&name);
            let taken: Vec<PathBuf> = engine.snapshot().into_iter().filter(|j| j.id != job.id).filter_map(|j| j.file_path).collect();
            let fp = util::unique_path(&job.dir, &name, &taken);
            let shown = fp.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(name);
            ctl.update(|j| { j.file_path = Some(fp.clone()); j.name = shown; });
            engine.save(); // remember the file name right away so a crash can resume it
            fp
        }
    };
    ctl.update(|j| j.total = p.size);
    if let Some(size) = p.size {
        let have = std::fs::metadata(util::part_path(&path)).map(|m| m.len()).unwrap_or(0);
        if let Ok(free) = fs2::available_space(&job.dir) {
            if size.saturating_sub(have) > free {
                bail!("not enough disk space: needs {}, {} free", util::fmt_bytes(size - have), util::fmt_bytes(free));
            }
        }
    }
    ctl.set_status(Status::Downloading);

    let mut conns = engine.settings.lock().connections.clamp(1, 32);
    if let Some(m) = resolved.max_conns { conns = conns.min(m.max(1)); }
    if let Some(m) = engine.host_limit(&resolved.url).or_else(|| engine.host_limit(&job.source)) { conns = conns.min(m.max(1)); }
    let mega = resolved.mega.clone();
    match p.size {
        // Also with one connection: its record of what has arrived is what makes resuming safe.
        Some(total) if p.partial && p.ranges && total > 0 => {
            segmented(ctl, &engine, &resolved.url, &headers, &path, total, if total > MIN_SPLIT { conns } else { 1 }, mega).await?
        }
        _ => single(ctl, &engine, &resolved.url, &headers, &path, p.ranges, p.size, mega).await?,
    }
    finish(&path)?;
    ctl.set_detail("");
    Ok(())
}

fn finish(path: &Path) -> Result<()> {
    let part = util::part_path(path);
    if path.exists() { let _ = std::fs::remove_file(path); }
    std::fs::rename(&part, path).with_context(|| format!("couldn't rename {}", part.display()))?;
    let _ = std::fs::remove_file(util::meta_path(path));
    Ok(())
}

fn pick(segs: &mut Vec<Seg>) -> Option<usize> {
    if let Some(i) = segs.iter().position(|s| !s.active && s.pos < s.end) {
        segs[i].active = true;
        return Some(i);
    }
    let (i, rem) = segs.iter().enumerate()
        .filter(|(_, s)| s.active && s.pos < s.end)
        .map(|(i, s)| (i, s.end - s.pos))
        .max_by_key(|x| x.1)?;
    if rem < MIN_SPLIT { return None; }
    let mid = segs[i].pos + rem / 2;
    let end = segs[i].end;
    segs[i].end = mid;
    segs.push(Seg { start: mid, end, pos: mid, active: true });
    Some(segs.len() - 1)
}

struct LiveGuard(Arc<AtomicUsize>);
impl Drop for LiveGuard {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::Relaxed); }
}

struct Shared {
    segs: Mutex<Vec<Seg>>,
    file: std::fs::File,
    done: AtomicU64,
    live: Arc<AtomicUsize>,
    last_err: Mutex<Option<String>>,
    client: reqwest::Client,
    url: String,
    headers: HeaderMap,
    token: CancellationToken,
    engine: Arc<Engine>,
    job_limit: crate::engine::RateLimiter,
    mega: Option<hosters::mega::MegaKey>,
}

#[allow(clippy::too_many_arguments)]
async fn segmented(ctl: &JobCtl, engine: &Arc<Engine>, url: &str, headers: &HeaderMap, path: &Path, total: u64, conns: usize, mega: Option<hosters::mega::MegaKey>) -> Result<()> {
    let part = util::part_path(path);
    let metap = util::meta_path(path);
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let saved: Option<Meta> = std::fs::read(&metap).ok()
        .and_then(|b| serde_json::from_slice::<Meta>(&b).ok())
        .filter(|m| m.total == total && have == total && m.fits());
    let segs = match saved {
        Some(m) => m.segs,
        None => {
            // A shorter file with no record next to it came in front to back: carry on from its end.
            let keep = if metap.exists() || have >= total { 0 } else { have };
            let segs: Vec<Seg> = if keep > 0 {
                vec![Seg { start: 0, end: total, pos: keep, active: false }]
            } else {
                let n = conns as u64;
                let step = total / n;
                (0..n).map(|i| {
                    let start = i * step;
                    let end = if i == n - 1 { total } else { (i + 1) * step };
                    Seg { start, end, pos: start, active: false }
                }).collect()
            };
            // The record comes first: a full-size file without one would look finished.
            util::replace_file(&metap, &serde_json::to_vec(&Meta { total, segs: segs.clone() })?)
                .with_context(|| format!("can't write to {}", metap.display()))?;
            let f = std::fs::OpenOptions::new().write(true).create(true).truncate(keep == 0).open(&part)
                .with_context(|| format!("can't create {}", part.display()))?;
            f.set_len(total).context("not enough disk space?")?;
            segs
        }
    };
    let done0: u64 = segs.iter().map(|s| s.pos - s.start).sum();
    let file = std::fs::OpenOptions::new().write(true).open(&part)?;
    let sh = Arc::new(Shared {
        segs: Mutex::new(segs),
        file,
        done: AtomicU64::new(done0),
        live: Arc::new(AtomicUsize::new(0)),
        last_err: Mutex::new(None),
        client: engine.client.clone(),
        url: url.to_string(),
        headers: headers.clone(),
        token: ctl.token.clone(),
        engine: engine.clone(),
        job_limit: crate::engine::RateLimiter::new(ctl.job().map(|j| j.limit_kbps * 1024).unwrap_or(0)),
        mega,
    });
    // The record must never be ahead of the file, or a power cut leaves holes that look downloaded:
    // note the positions, make sure those bytes are on the disk, then write the record.
    let save_meta = |sh: &Arc<Shared>| {
        let (sh, metap) = (sh.clone(), metap.clone());
        tokio::task::spawn_blocking(move || {
            let m = Meta { total, segs: sh.segs.lock().clone() };
            if sh.file.sync_data().is_err() { return; }
            if let Ok(b) = serde_json::to_vec(&m) { let _ = util::replace_file(&metap, &b); }
        })
    };
    let mut saving = save_meta(&sh);

    let mut set = tokio::task::JoinSet::new();
    for w in 0..conns {
        let sh = sh.clone();
        set.spawn(async move {
            // Stagger connection start so hosts don't see a burst.
            tokio::time::sleep(Duration::from_millis(120 * w as u64)).await;
            worker(sh).await
        });
    }
    let mut last_save = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    while !set.is_empty() {
        tokio::select! {
            _ = set.join_next() => {}
            _ = tick.tick() => {
                if let Some(j) = ctl.job() { sh.job_limit.bytes_per_sec.store(j.limit_kbps * 1024, Ordering::Relaxed); }
                ctl.progress(sh.done.load(Ordering::Relaxed), Some(total));
                let t = total as f32;
                let map: Vec<(f32, f32, f32, bool)> = sh.segs.lock().iter()
                    .map(|s| (s.start as f32 / t, s.pos as f32 / t, s.end as f32 / t, s.active)).collect();
                ctl.update(|j| j.segs = map);
                let live = sh.live.load(Ordering::Relaxed);
                if live == 0 && sh.last_err.lock().is_some() {
                    ctl.set_detail("reconnecting… (server not answering)".to_string());
                } else {
                    ctl.set_detail(format!("{live} connection{}", if live == 1 { "" } else { "s" }));
                }
                if last_save.elapsed() > Duration::from_secs(4) && saving.is_finished() {
                    saving = save_meta(&sh);
                    last_save = Instant::now();
                }
            }
        }
    }
    let _ = saving.await;
    let _ = save_meta(&sh).await;
    ctl.progress(sh.done.load(Ordering::Relaxed), Some(total));
    if ctl.token.is_cancelled() {
        bail!("cancelled");
    }
    let complete = sh.segs.lock().iter().all(|s| s.pos >= s.end);
    if !complete {
        let e = sh.last_err.lock().clone().unwrap_or_else(|| "download incomplete".into());
        bail!("{e}");
    }
    Ok(())
}

async fn worker(sh: Arc<Shared>) {
    loop {
        let Some(idx) = pick(&mut sh.segs.lock()) else { return };
        let mut tries = 0;
        loop {
            if sh.token.is_cancelled() {
                sh.segs.lock()[idx].active = false;
                return;
            }
            let before = sh.segs.lock()[idx].pos;
            match fetch_range(&sh, idx).await {
                Ok(()) => break,
                Err(e) => {
                    if sh.token.is_cancelled() {
                        sh.segs.lock()[idx].active = false;
                        return;
                    }
                    // A connection that made progress before dropping gets a fresh set of retries.
                    let progressed = sh.segs.lock()[idx].pos > before + 256 * 1024;
                    tries = if progressed { 1 } else { tries + 1 };
                    *sh.last_err.lock() = Some(format!("{e:#}"));
                    if tries >= MAX_TRIES {
                        // Give the range back; another connection may pick it up.
                        sh.segs.lock()[idx].active = false;
                        return;
                    }
                    let backoff = if progressed { Duration::from_millis(300) } else { Duration::from_millis(800 * 2u64.pow(tries.min(5))) };
                    tokio::select! {
                        _ = tokio::time::sleep(backoff) => {}
                        _ = sh.token.cancelled() => {}
                    }
                }
            }
        }
        sh.segs.lock()[idx].active = false;
    }
}

async fn fetch_range(sh: &Shared, idx: usize) -> Result<()> {
    let (pos, end) = { let s = sh.segs.lock(); (s[idx].pos, s[idx].end) };
    if pos >= end { return Ok(()); }
    let req = sh.client.get(&sh.url).headers(sh.headers.clone()).header(RANGE, format!("bytes={pos}-{}", end - 1));
    let resp = tokio::select! {
        r = req.send() => r?,
        _ = sh.token.cancelled() => bail!("cancelled"),
    };
    if resp.status().as_u16() != 206 {
        bail!("HTTP {} on range request", resp.status());
    }
    sh.live.fetch_add(1, Ordering::Relaxed);
    let _g = LiveGuard(sh.live.clone());
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            c = stream.next() => c,
            _ = sh.token.cancelled() => bail!("cancelled"),
        };
        match next {
            None => break,
            Some(Err(e)) => return Err(anyhow!(e).context("connection dropped")),
            Some(Ok(b)) => {
                sh.engine.limiter.acquire(b.len()).await;
                sh.job_limit.acquire(b.len()).await;
                let finished = {
                    let mut s = sh.segs.lock();
                    let seg = &mut s[idx];
                    let n = (seg.end.saturating_sub(seg.pos) as usize).min(b.len());
                    if n > 0 {
                        if let Some(mk) = &sh.mega {
                            let mut plain = b[..n].to_vec();
                            mk.apply(&mut plain, seg.pos);
                            util::write_all_at(&sh.file, &plain, seg.pos).context("disk write failed")?;
                        } else {
                            util::write_all_at(&sh.file, &b[..n], seg.pos).context("disk write failed")?;
                        }
                        seg.pos += n as u64;
                        sh.done.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    seg.pos >= seg.end
                };
                if finished { return Ok(()); }
            }
        }
    }
    let s = sh.segs.lock();
    if s[idx].pos >= s[idx].end { Ok(()) } else { bail!("server closed the connection early") }
}

#[allow(clippy::too_many_arguments)]
async fn single(ctl: &JobCtl, engine: &Arc<Engine>, url: &str, headers: &HeaderMap, path: &Path, ranges: bool, size: Option<u64>, mega: Option<hosters::mega::MegaKey>) -> Result<()> {
    let part = util::part_path(path);
    // Left by several connections: full size already, but with gaps this way can't fill.
    if std::fs::remove_file(util::meta_path(path)).is_ok() { let _ = std::fs::remove_file(&part); }
    let job_limit = crate::engine::RateLimiter::new(0);
    ctl.set_detail(if ranges { "1 connection" } else { "1 connection (server doesn't allow resume)" });
    let mut last_err = None;
    for attempt in 0..MAX_TRIES {
        if ctl.token.is_cancelled() { bail!("cancelled"); }
        let mut start = if ranges { std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) } else { 0 };
        if let Some(s) = size {
            if start == s && s > 0 { return Ok(()); }
            if start > s { start = 0; }
        }
        let mut req = engine.client.get(url).headers(headers.clone());
        if start > 0 { req = req.header(RANGE, format!("bytes={start}-")); }
        let res: Result<bool> = async {
            let resp = tokio::select! {
                r = req.send() => r?,
                _ = ctl.token.cancelled() => bail!("cancelled"),
            };
            if !resp.status().is_success() { bail!("server returned HTTP {}", resp.status()); }
            if start > 0 && resp.status().as_u16() != 206 { start = 0; }
            let total = size.or_else(|| resp.content_length().map(|l| l + start));
            let mut f = if start > 0 {
                tokio::fs::OpenOptions::new().append(true).open(&part).await?
            } else {
                tokio::fs::File::create(&part).await?
            };
            let mut got = start;
            let mut stream = resp.bytes_stream();
            let mut last = Instant::now();
            loop {
                let next = tokio::select! {
                    c = stream.next() => c,
                    _ = ctl.token.cancelled() => { f.flush().await?; bail!("cancelled") },
                };
                match next {
                    None => break,
                    Some(Err(e)) => { f.flush().await?; return Err(anyhow!(e).context("connection dropped")); }
                    Some(Ok(b)) => {
                        engine.limiter.acquire(b.len()).await;
                        job_limit.acquire(b.len()).await;
                        if let Some(mk) = &mega {
                            let mut plain = b.to_vec();
                            mk.apply(&mut plain, got);
                            f.write_all(&plain).await?;
                        } else {
                            f.write_all(&b).await?;
                        }
                        got += b.len() as u64;
                        if last.elapsed() > Duration::from_millis(400) {
                            if let Some(j) = ctl.job() { job_limit.bytes_per_sec.store(j.limit_kbps * 1024, Ordering::Relaxed); }
                            ctl.progress(got, total);
                            last = Instant::now();
                        }
                    }
                }
            }
            f.flush().await?;
            ctl.progress(got, total);
            Ok(total.map(|t| got >= t).unwrap_or(true))
        }.await;
        match res {
            Ok(true) => return Ok(()),
            Ok(false) => last_err = Some(anyhow!("download ended early")),
            Err(e) => {
                if ctl.token.is_cancelled() { return Err(e); }
                last_err = Some(e);
            }
        }
        if !ranges { break; }
        tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
    }
    Err(last_err.unwrap_or_else(|| anyhow!("download failed")))
}
