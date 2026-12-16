//! Local bridge on 127.0.0.1 for the browser extension and for a second Osmium launch
//! (e.g. double-clicking a magnet link) to hand links to the running app.

use crate::engine::{AddRequest, Engine};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Default)]
#[serde(default)]
struct AddBody {
    urls: Vec<String>,
    referrer: Option<String>,
    cookies: Option<String>,
    filename: Option<String>,
    package: Option<String>,
    media: bool,
    format: Option<crate::engine::MediaFormat>,
}

#[derive(Deserialize)]
struct ScanBody { path: String }

#[derive(Deserialize, Default)]
#[serde(default)]
struct SolvedBody { id: u64, url: String, cookies: String, user_agent: String, referer: String }

/// Web pages always send an Origin header on cross-site POSTs; only accept browser
/// extensions or local programs (no Origin) so random sites can't queue downloads.
fn origin_ok(h: &HeaderMap) -> bool {
    match h.get("origin").and_then(|v| v.to_str().ok()) {
        None => true,
        Some(o) => o.starts_with("chrome-extension://") || o.starts_with("moz-extension://") || o.starts_with("extension://"),
    }
}

pub async fn run(engine: Arc<Engine>) {
    let port = engine.settings.lock().bridge_port;
    let app = axum::Router::new()
        .route("/ping", get(|| async { Json(serde_json::json!({"app": "osmium", "version": env!("CARGO_PKG_VERSION")})) }))
        .route("/add", post(add))
        .route("/focus", post(focus))
        .route("/scan", post(scan))
        .route("/solved", post(solved))
        .with_state(engine.clone());
    // After an update the old copy may still be closing: retry the port for a few seconds.
    let mut bound = tokio::net::TcpListener::bind(("127.0.0.1", port)).await;
    for _ in 0..20 {
        if bound.is_ok() { break; }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        bound = tokio::net::TcpListener::bind(("127.0.0.1", port)).await;
    }
    match bound {
        Ok(l) => {
            *engine.bridge_status.lock() = format!("browser bridge on port {port}");
            let _ = axum::serve(l, app).await;
        }
        Err(e) => {
            *engine.bridge_status.lock() = format!("browser bridge off ({e})");
        }
    }
}

async fn add(State(engine): State<Arc<Engine>>, headers: HeaderMap, Json(body): Json<AddBody>) -> (StatusCode, Json<serde_json::Value>) {
    if !origin_ok(&headers) {
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({"error": "origin not allowed"})));
    }
    let from_extension = headers.get("origin").is_some();
    // Local file paths are only accepted from local programs, not from the browser.
    let links: Vec<String> = body.urls.into_iter()
        .filter(|u| !from_extension || u.contains("://") || u.starts_with("magnet:"))
        .collect();
    let (added, rejected) = engine.add(AddRequest {
        links,
        package: body.package,
        referer: body.referrer,
        cookies: body.cookies,
        filename: body.filename,
        force_media: body.media,
        media_format: body.format,
        user_agent: if from_extension { headers.get("user-agent").and_then(|v| v.to_str().ok()).map(String::from) } else { None },
        ..Default::default()
    });
    *engine.pending_focus.lock() = true;
    engine.request_repaint();
    (StatusCode::OK, Json(serde_json::json!({"added": added, "rejected": rejected})))
}

/// From the solver window (a local program, never a web page).
async fn solved(State(engine): State<Arc<Engine>>, headers: HeaderMap, Json(b): Json<SolvedBody>) -> StatusCode {
    if headers.get("origin").is_some() || !b.url.starts_with("http") { return StatusCode::FORBIDDEN; }
    if engine.get(b.id).is_none() { return StatusCode::NOT_FOUND; }
    engine.apply_solved(b.id, b.url, b.cookies, b.user_agent, b.referer);
    StatusCode::OK
}

async fn focus(State(engine): State<Arc<Engine>>, headers: HeaderMap) -> StatusCode {
    if headers.get("origin").is_some() { return StatusCode::FORBIDDEN; }
    // Launching Osmium again (or clicking its shortcut) brings it back from the tray.
    if crate::tray::HIDDEN.load(std::sync::atomic::Ordering::Relaxed) { crate::tray::show(); }
    *engine.pending_focus.lock() = true;
    engine.request_repaint();
    StatusCode::OK
}

/// Local programs (e.g. "Scan with Osmium" from Explorer) can ask for a safety check.
async fn scan(State(engine): State<Arc<Engine>>, headers: HeaderMap, Json(b): Json<ScanBody>) -> StatusCode {
    if headers.get("origin").is_some() { return StatusCode::FORBIDDEN; }
    engine.scan_any(std::path::PathBuf::from(b.path));
    engine.open_report.store(true, std::sync::atomic::Ordering::Relaxed);
    *engine.pending_focus.lock() = true;
    if crate::tray::HIDDEN.load(std::sync::atomic::Ordering::Relaxed) { crate::tray::show(); }
    engine.request_repaint();
    StatusCode::OK
}

pub fn post_local(port: &u16, path: &str, body: &str) -> bool {
    use std::io::{Read, Write};
    use std::time::Duration;
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], *port).into(), Duration::from_millis(400)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let req = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    if s.write_all(req.as_bytes()).is_err() { return false; }
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    resp.starts_with("HTTP/1.1 200")
}

/// Called at startup: if Osmium is already running, pass our arguments to it and return true.
pub fn forward_to_running(args: &[String], port: u16) -> bool {
    use std::io::{Read, Write};
    use std::time::Duration;
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(400)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let (path, body) = if args.is_empty() {
        ("/focus", String::new())
    } else {
        ("/add", serde_json::json!({ "urls": args }).to_string())
    };
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if s.write_all(req.as_bytes()).is_err() { return false; }
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    resp.starts_with("HTTP/1.1 200")
}
