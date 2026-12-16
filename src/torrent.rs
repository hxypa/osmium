//! Torrents and magnet links via librqbit (a full BitTorrent engine with DHT, uTP and trackers).

use crate::engine::{Engine, JobCtl, Status};
use anyhow::{Context, Result, bail};
use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions};
type ManagedTorrentHandle = Arc<ManagedTorrent>;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

pub const AWAIT_FILES: &str = "__await_files";

#[derive(Default)]
pub struct TorrentState {
    session: tokio::sync::OnceCell<Arc<Session>>,
    handles: Mutex<HashMap<u64, ManagedTorrentHandle>>,
}

async fn session(engine: &Arc<Engine>) -> Result<Arc<Session>> {
    let s = engine
        .torrent
        .session
        .get_or_try_init(|| async {
            let settings = engine.settings.lock().clone();
            std::fs::create_dir_all(&settings.download_dir)?;
            let dir = settings.download_dir.clone();
            let listen = |port: u16, upnp: bool, v4: bool| SessionOptions {
                listen: Some(ListenerOptions {
                    mode: ListenerMode::TcpAndUtp,
                    listen_addr: if v4 {
                        SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))
                    } else {
                        SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port))
                    },
                    enable_upnp_port_forwarding: upnp,
                    ipv4_only: v4,
                    ..Default::default()
                }),
                ipv4_only: v4,
                ..Default::default()
            };
            // IPv4+IPv6 on the chosen port, then IPv4 only, then any port, then outgoing-only.
            let mut last = None;
            let p = settings.torrent_listen_port;
            for opts in [listen(p, true, false), listen(p, true, true), listen(0, false, true), SessionOptions { ipv4_only: true, ..Default::default() }] {
                match Session::new_with_opts(dir.clone(), opts).await {
                    Ok(s) => return Ok::<_, anyhow::Error>(s),
                    Err(e) => last = Some(e),
                }
            }
            Err(last.unwrap())
        })
        .await?;
    Ok(s.clone())
}

pub async fn run(ctl: &JobCtl) -> Result<()> {
    let engine = ctl.engine.clone();
    let job = ctl.job().context("job removed")?;
    let sess = session(&engine).await.context("couldn't start torrent engine")?;

    let existing = engine.torrent.handles.lock().get(&job.id).cloned();
    let handle = match existing {
        Some(h) => {
            ctl.set_detail("resuming…");
            let _ = sess.unpause(&h).await;
            h
        }
        None => {
            ctl.set_detail(if job.source.starts_with("magnet:") { "fetching metadata from peers…" } else { "loading torrent…" });
            let cached = job.torrent_cache.as_ref().filter(|p| p.is_file()).and_then(|p| std::fs::read(p).ok());
            let add = if let Some(bytes) = cached {
                AddTorrent::from_bytes(bytes)
            } else if job.source.starts_with("magnet:") {
                AddTorrent::from_url(job.source.clone())
            } else if job.source.starts_with("http://") || job.source.starts_with("https://") {
                let bytes = engine.client.get(&job.source).send().await?.error_for_status()?.bytes().await?;
                AddTorrent::from_bytes(bytes)
            } else {
                AddTorrent::from_bytes(std::fs::read(&job.source).context("torrent file missing")?)
            };
            std::fs::create_dir_all(&job.dir)?;
            // First read the metadata (for magnets this fetches it from peers), so a
            // multi-file torrent can get its own folder, like qBittorrent does.
            let listed = tokio::select! {
                r = sess.add_torrent(add, Some(AddTorrentOptions { list_only: true, ..Default::default() })) => r.context("couldn't read torrent")?,
                _ = ctl.token.cancelled() => bail!("cancelled"),
            };
            let librqbit::AddTorrentResponse::ListOnly(info) = listed else { bail!("couldn't read torrent metadata") };
            let name = info.info.name().map(|n| crate::util::sanitize_filename(&n));
            // Padding files (BEP 47) are filler, never shown or chosen.
            let multi = info.info.iter_file_details().filter(|f| !f.attrs().padding).count() > 1;
            // Remember the metadata (magnets would otherwise need peers again after a restart).
            if job.torrent_cache.is_none() {
                let dir = crate::engine::data_dir().join("torrents");
                let _ = std::fs::create_dir_all(&dir);
                let p = dir.join(format!("{}-meta.torrent", job.id));
                if std::fs::write(&p, &info.torrent_bytes).is_ok() { ctl.update(|j| j.torrent_cache = Some(p)); }
            }
            // File picker: list the files and wait for the user's choice.
            let files: Vec<(String, u64, bool)> = info.info.iter_file_details()
                .map(|f| {
                    let pad = f.attrs().padding;
                    let name = f.filename.iter_components().collect::<Vec<_>>().join("/");
                    (if pad { format!(".pad/{name}") } else { name }, f.len, !pad)
                }).collect();
            if multi && engine.settings.lock().torrent_pick_files && !job.files_confirmed {
                let n = name.clone();
                ctl.update(|j| { j.torrent_files = Some(files); if let Some(n) = n { j.name = n; } j.total = Some(info.info.iter_file_details().map(|f| f.len).sum()); });
                engine.save();
                bail!(AWAIT_FILES);
            }
            if job.torrent_files.is_none() { ctl.update(|j| j.torrent_files = Some(files)); }
            let only: Option<Vec<usize>> = ctl.job().and_then(|j| j.torrent_files).map(|fs| fs.iter().enumerate().filter(|(_, f)| f.2).map(|(i, _)| i).collect())
                .filter(|v: &Vec<usize>| !v.is_empty() && multi);
            // Reuse the folder chosen before (resume); otherwise never mix into a folder that
            // already has other files in it (e.g. a package with the same name).
            let out = match (&job.file_path, &name, multi) {
                (Some(fp), _, true) if fp != &job.dir => fp.clone(),
                (_, Some(n), true) => {
                    let mut cand = job.dir.join(n);
                    let mut i = 2;
                    let claimed = engine.claimed_dirs(job.id);
                    while claimed.contains(&cand) || (cand.exists() && std::fs::read_dir(&cand).map(|mut r| r.next().is_some()).unwrap_or(false)) {
                        cand = job.dir.join(format!("{n} ({i})"));
                        i += 1;
                    }
                    cand
                }
                _ => job.dir.clone(),
            };
            if multi {
                let o = out.clone();
                ctl.update(|j| j.file_path = Some(o));
                engine.save();
            }
            ctl.set_detail("connecting to peers…");
            let opts = AddTorrentOptions {
                output_folder: Some(out.to_string_lossy().to_string()),
                only_files: only,
                overwrite: true,
                ..Default::default()
            };
            let resp = tokio::select! {
                r = sess.add_torrent(AddTorrent::from_bytes(info.torrent_bytes), Some(opts)) => r.context("couldn't add torrent")?,
                _ = ctl.token.cancelled() => bail!("cancelled"),
            };
            let h = resp.into_handle().context("torrent not added")?;
            if h.is_paused() {
                let _ = sess.unpause(&h).await;
            }
            engine.torrent.handles.lock().insert(job.id, h.clone());
            h
        }
    };
    if let Some(name) = handle.name() {
        ctl.update(|j| {
            j.name = name.clone();
            if j.file_path.is_none() {
                let p = j.dir.join(crate::util::sanitize_filename(&name));
                j.file_path = Some(if p.exists() { p } else { j.dir.clone() });
            }
        });
    }
    ctl.set_status(Status::Downloading);

    let (seed, ratio) = { let s = engine.settings.lock(); (s.seed_after_download, s.seed_ratio) };
    let mut tick = tokio::time::interval(Duration::from_millis(700));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = ctl.token.cancelled() => {
                let _ = sess.pause(&handle).await;
                bail!("cancelled");
            }
        }
        let st = handle.stats();
        if let Some(e) = &st.error {
            bail!("{e}");
        }
        let (speed, peers, up) = st.live.as_ref().map(|l| {
            (l.download_speed.as_bytes() as f64, l.snapshot.peer_stats.live, l.upload_speed.as_bytes())
        }).unwrap_or((0.0, 0, 0));
        ctl.progress_with_speed(st.progress_bytes, Some(st.total_bytes), if st.finished { 0.0 } else { speed });
        if st.finished {
            let shared = if st.total_bytes > 0 { st.uploaded_bytes as f32 / st.total_bytes as f32 } else { 0.0 };
            if seed && (ratio <= 0.0 || shared < ratio) {
                ctl.set_status(Status::Seeding);
                let goal = if ratio > 0.0 { format!(" / {ratio:.1}") } else { String::new() };
                ctl.set_detail(format!("{peers} peers · ↑ {} · ratio {shared:.2}{goal}", crate::util::fmt_speed(up as f64)));
                continue;
            }
            let _ = sess.pause(&handle).await;
            // Remove empty placeholders for files the user chose to skip.
            if let Some(j) = ctl.job() {
                if let (Some(files), Some(root)) = (&j.torrent_files, &j.file_path) {
                    for (name, _, wanted) in files {
                        if *wanted || name.starts_with(".pad/") { continue; }
                        let p = root.join(name);
                        if std::fs::metadata(&p).map(|m| m.len() == 0).unwrap_or(false) { let _ = std::fs::remove_file(&p); }
                    }
                }
            }
            ctl.set_detail("");
            return Ok(());
        }
        let init = matches!(st.state, librqbit::TorrentStatsState::Initializing { .. });
        ctl.set_detail(if init { "checking files…".to_string() } else { format!("{peers} peers") });
    }
}

/// Remove a torrent from the session (optionally deleting its files).
pub async fn forget(engine: &Arc<Engine>, id: u64, delete_files: bool) {
    let h = engine.torrent.handles.lock().remove(&id);
    if let (Some(h), Some(sess)) = (h, engine.torrent.session.get()) {
        let _ = sess.delete(TorrentIdOrHash::Id(h.id()), delete_files).await;
    }
}
