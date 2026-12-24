//! FTP downloads with resume (REST), run on a blocking thread.

use crate::engine::{JobCtl, Status};
use crate::util;
use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::time::Instant;

pub async fn run(ctl: &JobCtl) -> Result<()> {
    let job = ctl.job().context("job removed")?;
    let u = url::Url::parse(&job.source)?;
    let host = u.host_str().context("no host")?.to_string();
    let port = u.port().unwrap_or(21);
    let user = if u.username().is_empty() { "anonymous".to_string() } else { util::decode(u.username()) };
    let pass = u.password().map(util::decode).unwrap_or_else(|| "osmium@example.com".into());
    let remote = util::decode(u.path());
    let name = util::sanitize_filename(&util::filename_from_url(&job.source).unwrap_or_else(|| "download".into()));
    let path = match job.file_path.clone() {
        Some(p) => p,
        None => {
            std::fs::create_dir_all(&job.dir)?;
            let p = util::unique_path(&job.dir, &name, &[]);
            let shown = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(name.clone());
            ctl.update(|j| { j.file_path = Some(p.clone()); j.name = shown; });
            ctl.engine.save();
            p
        }
    };
    let part = util::part_path(&path);
    ctl.set_detail("connecting…");

    // The blocking thread reports through a channel so progress/speed go through JobCtl here.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, Option<u64>)>();
    let token = ctl.token.clone();
    let part2 = part.clone();
    let handle = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut ftp = suppaftp::FtpStream::connect((host.as_str(), port)).context("FTP connect failed")?;
        ftp.login(user.as_str(), pass.as_str()).context("FTP login failed")?;
        ftp.transfer_type(suppaftp::types::FileType::Binary)?;
        let total = ftp.size(&remote).ok().map(|s| s as u64);
        let mut start = std::fs::metadata(&part2).map(|m| m.len()).unwrap_or(0);
        if total.is_some_and(|t| start > t) { start = 0; }
        if start > 0 && total == Some(start) { return Ok(()); }
        if start > 0 && ftp.resume_transfer(start as usize).is_err() { start = 0; }
        let mut file = if start > 0 {
            std::fs::OpenOptions::new().append(true).open(&part2)?
        } else {
            std::fs::File::create(&part2)?
        };
        let mut stream = ftp.retr_as_stream(&remote).context("FTP RETR failed")?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut got = start;
        let mut last = Instant::now();
        let _ = tx.send((got, total));
        loop {
            if token.is_cancelled() { bail!("cancelled"); }
            let n = stream.read(&mut buf)?;
            if n == 0 { break; }
            file.write_all(&buf[..n])?;
            got += n as u64;
            if last.elapsed().as_millis() > 400 {
                let _ = tx.send((got, total));
                last = Instant::now();
            }
        }
        let _ = tx.send((got, total));
        if total.is_some_and(|t| got < t) { bail!("connection dropped"); }
        stream.finish()?;
        let _ = ftp.quit();
        Ok(())
    });
    ctl.set_status(Status::Downloading);
    ctl.set_detail("1 connection");
    let ctl_ref: &JobCtl = ctl;
    let pump = async {
        while let Some((d, t)) = rx.recv().await {
            ctl_ref.progress(d, t);
        }
    };
    let (res, _) = tokio::join!(handle, pump);
    res??;
    if path.exists() { std::fs::remove_file(&path)?; }
    std::fs::rename(&part, &path)?;
    Ok(())
}
