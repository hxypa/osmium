//! Host rules: small recipes in `hosts.json` that turn a page link into a direct link.
//! They're checked before the built-in resolvers, so a site that changed its page
//! can be fixed by editing (or auto-downloading) a text file — no new build needed.
//!
//! ```json
//! { "rules": [ {
//!     "name": "examplehost",
//!     "domains": ["examplehost.com"],
//!     "id_regex": "examplehost\\.com/([A-Za-z0-9]+)",
//!     "steps": [
//!       { "url": "https://examplehost.com/{id}", "regex": "href=\"(https://cdn[^\"]+)\"" },
//!       { "method": "POST", "url": "https://examplehost.com/api/get", "form": { "id": "{id}" }, "json": "data.url" }
//!     ],
//!     "max_connections": 2, "referer": true
//! } ] }
//! ```
//! In `url`, `form` values: `{link}` = the pasted link, `{id}` = id_regex capture, `{prev}` = last step's result.

use super::{Resolution, Resolved, absolutize, host_is, host_of, page_from, unescape};
use anyhow::{Context, Result, bail};
use parking_lot::RwLock;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Step {
    pub url: Option<String>,
    pub method: Option<String>,
    pub form: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub regex: Option<String>,
    pub json: Option<String>,
    /// Take the next link from this response header (e.g. "hx-redirect", "location").
    pub header: Option<String>,
    /// Stop here if the response is already the file (not a page).
    pub accept_file: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub domains: Vec<String>,
    pub id_regex: Option<String>,
    pub steps: Vec<Step>,
    pub max_connections: Option<usize>,
    pub referer: bool,
    pub single_connection: bool,
    pub filename_regex: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File {
    rules: Vec<Rule>,
}

static RULES: OnceLock<RwLock<Vec<Rule>>> = OnceLock::new();

fn store() -> &'static RwLock<Vec<Rule>> {
    RULES.get_or_init(|| RwLock::new(load_from_disk()))
}

fn load_from_disk() -> Vec<Rule> {
    let dd = crate::engine::data_dir();
    let mut out = Vec::new();
    // Local rules win over downloaded ones.
    for f in ["hosts.json", "hosts.remote.json"] {
        if let Ok(b) = std::fs::read(dd.join(f)) {
            if let Ok(file) = serde_json::from_slice::<File>(&b) { out.extend(file.rules); }
        }
    }
    out
}

pub fn reload() -> usize {
    let r = load_from_disk();
    let n = r.len();
    *store().write() = r;
    n
}


/// Downloads the shared rules file (if a URL is set) and reloads.
pub async fn update_remote(client: &reqwest::Client, url: &str) -> Result<usize> {
    let body = client.get(url).send().await?.error_for_status()?.text().await?;
    serde_json::from_str::<File>(&body).context("rules file isn't valid")?;
    std::fs::write(crate::engine::data_dir().join("hosts.remote.json"), body)?;
    Ok(reload())
}

fn fill(t: &str, link: &str, id: &str, prev: &str) -> String {
    t.replace("{link}", link).replace("{id}", id).replace("{prev}", prev)
}

fn json_path<'a>(v: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for part in path.split('.') {
        cur = match part.parse::<usize>() { Ok(i) => cur.get(i)?, Err(_) => cur.get(part)? };
    }
    Some(cur)
}

pub async fn try_rules(client: &reqwest::Client, link: &str) -> Result<Option<Resolution>> {
    let host = host_of(link);
    let rule = store().read().iter().find(|r| r.domains.iter().any(|d| host_is(&host, d))).cloned();
    let Some(rule) = rule else { return Ok(None) };
    let id = rule.id_regex.as_deref()
        .and_then(|re| regex::Regex::new(re).ok()?.captures(link)?.get(1).map(|m| m.as_str().to_string()))
        .unwrap_or_default();
    let mut prev = link.split('#').next().unwrap_or(link).to_string();
    let mut last_page = prev.clone();
    let mut filename = None;
    for (i, st) in rule.steps.iter().enumerate() {
        let url = st.url.as_deref().map(|u| fill(u, link, &id, &prev)).unwrap_or(prev.clone());
        let mut req = if st.method.as_deref().map(|m| m.eq_ignore_ascii_case("post")).unwrap_or(false) {
            let form: Vec<(String, String)> = st.form.iter().map(|(k, v)| (k.clone(), fill(v, link, &id, &prev))).collect();
            client.post(&url).form(&form)
        } else {
            client.get(&url)
        };
        for (k, v) in &st.headers { req = req.header(k, fill(v, link, &id, &prev)); }
        if rule.referer { req = req.header("Referer", &last_page); }
        let resp = req.send().await.with_context(|| format!("{}: step {} failed", rule.name, i + 1))?;
        let from_header = st.header.as_deref().and_then(|h| resp.headers().get(h)).and_then(|v| v.to_str().ok()).map(|s| s.to_string());
        let p = page_from(resp).await?;
        if !p.is_html && (st.accept_file || i == rule.steps.len() - 1) {
            prev = p.url;
            break;
        }
        if let (Some(fr), None) = (&rule.filename_regex, &filename) {
            filename = regex::Regex::new(fr).ok().and_then(|r| r.captures(&p.html)).and_then(|c| c.get(1)).map(|m| unescape(m.as_str()));
        }
        let next = if st.header.is_some() {
            from_header
        } else if let Some(jp) = &st.json {
            let v: serde_json::Value = serde_json::from_str(&p.html).with_context(|| format!("{}: step {} didn't return JSON", rule.name, i + 1))?;
            json_path(&v, jp).and_then(|x| x.as_str()).map(|s| s.to_string())
        } else if let Some(re) = &st.regex {
            regex::Regex::new(re).ok().and_then(|r| r.captures(&p.html)).and_then(|c| c.get(1)).map(|m| unescape(m.as_str()))
        } else {
            Some(p.url.clone())
        };
        let Some(next) = next else { bail!("{}: step {} found nothing (the site may have changed — update the rule)", rule.name, i + 1) };
        last_page = p.url.clone();
        prev = absolutize(&p.url, &next).unwrap_or(next);
    }
    let mut headers = Vec::new();
    if rule.referer { headers.push(("Referer".to_string(), last_page)); }
    Ok(Some(Resolution::One(Resolved {
        url: prev,
        filename: filename.or_else(|| crate::util::filename_from_fragment(link)),
        hoster: Some(rule.name.clone()),
        headers,
        no_ranges: rule.single_connection,
        max_conns: rule.max_connections.or(if rule.single_connection { Some(1) } else { None }),
        ..Default::default()
    })))
}

pub const EXAMPLE: &str = r#"{
  "rules": [
    {
      "name": "examplehost (template — copy and edit)",
      "domains": ["examplehost.invalid"],
      "id_regex": "examplehost\\.invalid/([A-Za-z0-9]+)",
      "steps": [
        { "url": "https://examplehost.invalid/{id}", "regex": "href=\"(https://cdn\\.examplehost\\.invalid/[^\"]+)\"" }
      ],
      "max_connections": 2,
      "referer": true
    }
  ]
}
"#;
