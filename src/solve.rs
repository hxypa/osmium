//! The solver window: a small built-in browser for the one step a host keeps for people
//! (a captcha or an "are you human" check). It walks through every waiting download in turn,
//! blocks ad pop-ups, and hands each file back to Osmium together with the cookies and
//! browser name the host just accepted, so the download carries on in the same row.
//!
//! It runs as its own process (`Osmium.exe --solve <id> <url> <name> ...`) so the main window
//! never stalls on a web page.

/// One download waiting for a person.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub url: String,
    pub name: String,
}

/// `--solve` arguments come in threes: id, url, name.
pub fn parse_args(args: &[String]) -> Vec<Task> {
    args.chunks(3)
        .filter_map(|c| {
            let id = c.first()?.parse().ok()?;
            let url = c.get(1)?.clone();
            if !url.starts_with("http") { return None; }
            Some(Task { id, url, name: c.get(2).cloned().unwrap_or_default() })
        })
        .collect()
}

pub fn to_args(tasks: &[Task]) -> Vec<String> {
    tasks.iter().flat_map(|t| [t.id.to_string(), t.url.clone(), t.name.clone()]).collect()
}

/// Same site = same last two labels of the host (good enough to tell a host's own
/// pages from the ad networks that pop up over it).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn same_site(a: &str, b: &str) -> bool {
    let base = |u: &str| -> Option<String> {
        let h = url::Url::parse(u).ok()?.host_str()?.to_ascii_lowercase();
        let parts: Vec<&str> = h.trim_start_matches("www.").split('.').collect();
        Some(parts[parts.len().saturating_sub(2)..].join("."))
    };
    matches!((base(a), base(b)), (Some(x), Some(y)) if x == y)
}

/// The person's normal browser.
pub fn open_browser(url: &str) {
    crate::plat::open_url(url);
}

/// Start the solver window for these downloads (its own process, so the main window stays smooth).
pub fn launch(tasks: &[Task]) {
    if tasks.is_empty() { return; }
    // Phones have no separate solver window: the page opens in the browser instead.
    if crate::plat::ANDROID {
        for t in tasks { open_browser(&t.url); }
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--solve").args(to_args(tasks)).spawn();
    }
}

/// Body sent back to the main window for each file the person unlocked.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn solved_body(id: u64, url: &str, cookies: &str, user_agent: &str, referer: &str) -> String {
    serde_json::json!({ "id": id, "url": url, "cookies": cookies, "user_agent": user_agent, "referer": referer }).to_string()
}

#[cfg(not(windows))]
pub fn run(tasks: Vec<Task>, _port: u16) {
    // Without a built-in web view: use the system browser.
    for t in tasks { let _ = open_browser(&t.url); }
}

#[cfg(windows)]
pub use win::run;

#[cfg(windows)]
mod win {
    use super::*;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
    use winit::window::{Window, WindowId};
    use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

    enum Ev {
        /// The page started a download: this is the file.
        Download(String),
        /// The page tried to open a new window (usually an ad).
        Popup(String),
        /// A message from the little osmium bar inside the page.
        Ipc(String),
    }

    /// A small bar pinned to the corner of every page: where we are, and skip / stop.
    /// It lives in a shadow root so the site's styles can't touch it.
    const BAR: &str = r#"
(() => {
  if (window.top !== window) return;
  const send = (m) => { try { window.ipc.postMessage(m); } catch (e) {} };
  send('ua:' + navigator.userAgent);
  const make = () => {
    if (document.getElementById('osmium-bar')) return;
    const host = document.createElement('div');
    host.id = 'osmium-bar';
    host.style.cssText = 'position:fixed;right:14px;bottom:14px;z-index:2147483647;';
    const root = host.attachShadow({ mode: 'closed' });
    root.innerHTML = `<style>
      .b{font:12px Consolas,monospace;color:#e8e8e8;background:rgba(18,18,20,.92);border:1px solid #3a3a3f;
         border-radius:10px;padding:9px 12px;display:flex;gap:10px;align-items:center;box-shadow:0 6px 24px rgba(0,0,0,.35);
         backdrop-filter:blur(8px);max-width:520px}
      .t{opacity:.9;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
      .h{opacity:.55}
      button{font:12px Consolas,monospace;color:#e8e8e8;background:transparent;border:1px solid #4a4a50;border-radius:6px;
         padding:3px 9px;cursor:pointer} button:hover{background:#2c2c31;border-color:#7a7a80}
    </style><div class="b"><span class="t"><b>osmium</b> <span class="h">by hxypa</span> · <span id="s"></span><br><span class="h">do the check, then press the site's download button</span></span>
      <button id="k" title="skip this file">skip</button><button id="x" title="close this window">stop</button></div>`;
    root.getElementById('k').onclick = () => send('skip');
    root.getElementById('x').onclick = () => send('stop');
    window.__osmiumStatus = (s) => { root.getElementById('s').textContent = s; };
    (document.body || document.documentElement).appendChild(host);
    send('ready');
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', make); else make();
})();
"#;

    struct App {
        tasks: Vec<Task>,
        idx: usize,
        done: usize,
        port: u16,
        proxy: EventLoopProxy<Ev>,
        ctx: WebContext,
        window: Option<Window>,
        webview: Option<WebView>,
        ua: String,
    }

    impl App {
        fn status(&self) -> String {
            let t = &self.tasks[self.idx];
            if self.tasks.len() > 1 { format!("{} of {} · {}", self.idx + 1, self.tasks.len(), t.name) } else { t.name.clone() }
        }
        fn show_status(&self) {
            if let (Some(w), Some(v)) = (&self.window, &self.webview) {
                w.set_title(&format!("osmium · solve · {}", self.status()));
                let s = serde_json::to_string(&self.status()).unwrap_or_default();
                let _ = v.evaluate_script(&format!("window.__osmiumStatus && window.__osmiumStatus({s})"));
            }
        }
        fn next(&mut self, el: &ActiveEventLoop) {
            self.idx += 1;
            if self.idx >= self.tasks.len() { el.exit(); return; }
            if let Some(v) = &self.webview { let _ = v.load_url(&self.tasks[self.idx].url); }
            self.show_status();
        }
    }

    impl ApplicationHandler<Ev> for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() { return; }
            let attrs = Window::default_attributes()
                .with_title("osmium · solve")
                .with_inner_size(LogicalSize::new(1060.0, 780.0));
            let window = match el.create_window(attrs) { Ok(w) => w, Err(_) => { el.exit(); return; } };
            let (p1, p2, p3) = (self.proxy.clone(), self.proxy.clone(), self.proxy.clone());
            let built = WebViewBuilder::new_with_web_context(&mut self.ctx)
                .with_url(&self.tasks[0].url)
                .with_initialization_script(BAR)
                .with_ipc_handler(move |r| { let _ = p1.send_event(Ev::Ipc(r.body().clone())); })
                .with_download_started_handler(move |url, _path| {
                    // Pages that build the file in memory (blob:/data:) can't be handed over:
                    // let the window save those itself.
                    if url.starts_with("blob:") || url.starts_with("data:") { return true; }
                    let _ = p2.send_event(Ev::Download(url));
                    false
                })
                .with_new_window_req_handler(move |url, _features| {
                    let _ = p3.send_event(Ev::Popup(url));
                    NewWindowResponse::Deny
                })
                .build(&window);
            match built {
                Ok(v) => { self.webview = Some(v); self.window = Some(window); self.show_status(); }
                Err(e) => {
                    // No WebView2 runtime (rare on Windows 10/11): use the normal browser instead.
                    eprintln!("solver window unavailable: {e}");
                    for t in &self.tasks { let _ = open_browser(&t.url); }
                    el.exit();
                }
            }
        }

        fn user_event(&mut self, el: &ActiveEventLoop, ev: Ev) {
            match ev {
                Ev::Ipc(m) => {
                    if let Some(ua) = m.strip_prefix("ua:") { self.ua = ua.to_string(); }
                    else if m == "ready" { self.show_status(); }
                    else if m == "skip" { self.next(el); }
                    else if m == "stop" { el.exit(); }
                }
                Ev::Popup(url) => {
                    // Ads open in new windows; a host's own next step sometimes does too. Follow only the latter.
                    let here = self.webview.as_ref().and_then(|v| v.url().ok()).unwrap_or_default();
                    if same_site(&url, &here) || same_site(&url, &self.tasks[self.idx].url) {
                        if let Some(v) = &self.webview { let _ = v.load_url(&url); }
                    }
                }
                Ev::Download(url) => {
                    let Some(v) = &self.webview else { return };
                    let cookies = v.cookies_for_url(&url).unwrap_or_default().iter()
                        .map(|c| format!("{}={}", c.name(), c.value())).collect::<Vec<_>>().join("; ");
                    let referer = v.url().unwrap_or_default();
                    let t = &self.tasks[self.idx];
                    let body = solved_body(t.id, &url, &cookies, &self.ua, &referer);
                    if crate::server::post_local(&self.port, "/solved", &body) {
                        self.done += 1;
                        self.next(el);
                    } else {
                        // Osmium isn't running any more: let the window download it rather than lose it.
                        let _ = v.load_url(&url);
                    }
                }
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::Resized(size) => {
                    if let Some(v) = &self.webview {
                        let _ = v.set_bounds(wry::Rect {
                            position: winit::dpi::PhysicalPosition::new(0, 0).into(),
                            size: size.into(),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    pub fn run(tasks: Vec<Task>, port: u16) {
        if tasks.is_empty() { return; }
        let Ok(el) = EventLoop::<Ev>::with_user_event().build() else { return };
        // Cookies and "you're human" passes are kept between runs, so hosts ask less often.
        let ctx = WebContext::new(Some(crate::engine::data_dir().join("solver")));
        let mut app = App { tasks, idx: 0, done: 0, port, proxy: el.create_proxy(), ctx, window: None, webview: None, ua: String::new() };
        let _ = el.run_app(&mut app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn args_round_trip() {
        let t = vec![Task { id: 7, url: "https://a.example/x".into(), name: "a b.rar".into() }, Task { id: 9, url: "https://b.example/y".into(), name: String::new() }];
        assert_eq!(parse_args(&to_args(&t)), t);
        assert!(parse_args(&["x".into(), "y".into(), "z".into()]).is_empty());
    }
    #[test]
    fn sites() {
        assert!(same_site("https://datanodes.to/abc", "https://www.datanodes.to/download"));
        assert!(same_site("https://cdn1.host.com/f", "https://host.com/"));
        assert!(!same_site("https://ads.example.net/x", "https://datanodes.to/abc"));
    }
}
