//! Turns file-host page links into direct download links.
//!
//! Order of resolution:
//! 1. user/remote rules (`hosts.json`) — can fix a broken host without a new build
//! 2. built-in resolvers for popular hosts (see `sites.rs`, `mega.rs`)
//! 3. generic page handling for anything else (meta refresh, XFileSharing forms, a lone download link)

pub mod mega;
pub mod rules;
mod sites;

use crate::util;
use anyhow::{Context, Result, bail};

/// A direct, downloadable link plus what's needed to fetch it.
#[derive(Default, Clone)]
pub struct Resolved {
    pub url: String,
    pub filename: Option<String>,
    /// Set for known hosts: an HTML response then means "blocked/expired", not "the file".
    pub hoster: Option<String>,
    pub headers: Vec<(String, String)>,
    /// The server needs one plain request (no byte ranges).
    pub no_ranges: bool,
    pub mega: Option<mega::MegaKey>,
    /// Host-imposed connection cap.
    pub max_conns: Option<usize>,
}

/// One entry of a folder/list link; becomes its own download.
#[derive(Clone, Debug)]
pub struct Item {
    pub link: String,
    pub name: Option<String>,
    pub headers: Vec<(String, String)>,
}

pub enum Resolution {
    One(Resolved),
    /// Folder or multi-file page: each item becomes a download in one package.
    Many { folder: Option<String>, items: Vec<Item> },
}

impl Resolution {
    fn one(url: impl Into<String>, filename: Option<String>, hoster: &str) -> Self {
        Resolution::One(Resolved { url: url.into(), filename, hoster: Some(hoster.into()), ..Default::default() })
    }
}

pub(crate) fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase())).unwrap_or_default()
}

pub(crate) fn host_is(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}


pub async fn resolve(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    if let Some(r) = rules::try_rules(client, link).await? {
        return Ok(r);
    }
    let host = host_of(link);
    let hint = util::filename_from_fragment(link).filter(|h| !h.contains("osmium-"));
    let h = |d: &str| host_is(&host, d);
    if h("mega.nz") || h("mega.co.nz") || h("mega.io") { return mega::resolve(client, link).await; }
    if h("fuckingfast.co") { return sites::fuckingfast(client, link, hint).await; }
    if h("pixeldrain.com") || h("pixeldra.in") { return sites::pixeldrain(client, link, hint).await; }
    if h("buzzheavier.com") || h("bzzhr.co") { return sites::buzzheavier(client, link, hint).await; }
    if h("gofile.io") { return sites::gofile(client, link).await; }
    if h("mediafire.com") { return sites::mediafire(client, link).await; }
    if h("drive.google.com") || h("docs.google.com") || h("drive.usercontent.google.com") { return sites::gdrive(client, link).await; }
    if h("dropbox.com") || h("dropboxusercontent.com") { return sites::dropbox(link); }
    if h("1drv.ms") || h("onedrive.live.com") || h("sharepoint.com") { return sites::onedrive(link); }
    if h("krakenfiles.com") { return sites::krakenfiles(client, link).await; }
    if h("1fichier.com") || h("alterupload.com") || h("cjoint.net") || h("desfichiers.com") || h("dfichiers.com") || h("megadl.fr") || h("mesfichiers.org") || h("piecejointe.net") || h("pjointe.com") || h("tenvoi.com") || h("dl4free.com") {
        return sites::onefichier(client, link).await;
    }
    if h("wetransfer.com") || h("we.tl") { return sites::wetransfer(client, link).await; }
    if h("itch.io") && !h("img.itch.io") { return sites::itch(client, link).await; }
    if h("datanodes.to") { return sites::datanodes(client, link, hint).await; }
    if ["send.cm", "send.now", "uploadrar.com", "usersdrive.com", "hexload.com", "ddownload.com", "dropapk.to", "drop.download", "filespayout.com", "uploadhaven.com", "katfile.com", "filekeeper.net"].iter().any(|d| h(d)) {
        return sites::xfs(client, link, hint, &host).await;
    }
    if h("sourceforge.net") { return sites::sourceforge(client, link).await; }
    // Anything else: assume direct; the downloader calls `generic_page` if it gets HTML back.
    Ok(Resolution::One(Resolved { url: link.to_string(), filename: hint, ..Default::default() }))
}

// ---------------------------------------------------------------- shared helpers

pub(crate) struct Page {
    pub url: String,
    pub status: u16,
    pub html: String,
    pub is_html: bool,
}

pub(crate) async fn get_page(client: &reqwest::Client, link: &str, headers: &[(&str, &str)]) -> Result<Page> {
    let page_url = link.split('#').next().unwrap_or(link);
    let mut req = client.get(page_url);
    for (k, v) in headers { req = req.header(*k, *v); }
    let resp = req.send().await.with_context(|| format!("could not open {}", host_of(link)))?;
    let page = page_from(resp).await?;
    if page.status == 403 && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("user-agent")) {
        // Some sites only talk to browsers: try once more under a browser's name.
        let mut req = client.get(page_url).header("User-Agent", crate::engine::UA);
        for (k, v) in headers { req = req.header(*k, *v); }
        if let Ok(r) = req.send().await {
            if let Ok(p2) = page_from(r).await { if p2.status != 403 { return Ok(p2); } }
        }
    }
    Ok(page)
}

pub(crate) async fn page_from(resp: reqwest::Response) -> Result<Page> {
    let status = resp.status().as_u16();
    let url = resp.url().to_string();
    let is_html = resp.headers().get("content-type").and_then(|v| v.to_str().ok())
        .map(|c| c.contains("html") || c.contains("json") || c.contains("text/plain")).unwrap_or(false);
    // Don't pull a whole file into memory if we were redirected straight to it.
    let html = if is_html { resp.text().await.unwrap_or_default() } else { String::new() };
    Ok(Page { url, status, html, is_html })
}

pub(crate) fn check_status(p: &Page, host: &str) -> Result<()> {
    match p.status {
        404 | 410 => bail!("{host}: file not found (removed or wrong link)"),
        403 => bail!("{host}: access denied (link expired, region-blocked or needs a login)"),
        429 => bail!("{host}: too many requests, wait a minute"),
        s if s >= 500 => bail!("{host}: server error {s}, try later"),
        _ => Ok(()),
    }
}

pub(crate) fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&#038;", "&").replace("&#x2F;", "/").replace("\\/", "/").replace("&quot;", "\"").replace("&#39;", "'")
}

pub(crate) fn absolutize(base: &str, href: &str) -> Option<String> {
    let href = unescape(href.trim());
    if href.starts_with("javascript:") || href.starts_with('#') || href.starts_with("mailto:") { return None; }
    url::Url::parse(base).ok()?.join(&href).ok().map(|u| u.to_string())
}

pub(crate) fn capture(re: &str, text: &str) -> Option<String> {
    regex::Regex::new(re).ok()?.captures(text).and_then(|c| c.get(1)).map(|m| unescape(m.as_str()))
}

/// Hidden inputs (and the submit button) of the HTML form that contains `marker`.
pub(crate) fn form_fields(html: &str, marker: &str) -> Option<(Option<String>, Vec<(String, String)>)> {
    let form_re = regex::Regex::new(r"(?is)<form\b([^>]*)>(.*?)</form>").unwrap();
    let input_re = regex::Regex::new(r#"(?is)<(?:input|button)\b[^>]*>"#).unwrap();
    let attr = |tag: &str, a: &str| -> Option<String> {
        let r = regex::Regex::new(&format!(r#"(?i)\b{a}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)).ok()?;
        r.captures(tag).and_then(|c| c.get(1).or(c.get(2)).or(c.get(3))).map(|m| unescape(m.as_str()))
    };
    for f in form_re.captures_iter(html) {
        let body = &f[2];
        if !body.contains(marker) && !f[1].contains(marker) { continue; }
        let action = attr(&f[1], "action");
        let mut fields = Vec::new();
        for t in input_re.find_iter(body) {
            let tag = t.as_str();
            let ty = attr(tag, "type").unwrap_or_default().to_ascii_lowercase();
            if ty == "checkbox" || ty == "radio" || ty == "file" { continue; }
            if let Some(name) = attr(tag, "name") {
                fields.push((name, attr(tag, "value").unwrap_or_default()));
            }
        }
        return Some((action, fields));
    }
    None
}

const FILE_EXT: &str = r"(?i)\.(zip|rar|7z|exe|msi|iso|bin|img|dmg|apk|pkg|deb|rpm|appimage|tar|gz|tgz|xz|bz2|zst|mp4|mkv|avi|mov|mp3|flac|wav|pdf|epub|torrent|jar|nsp|xci|cia|part\d+\.rar|\d{3})$";

/// Last resort for an unknown host that answered with a web page.
pub async fn generic_page(client: &reqwest::Client, link: &str, html: &str, depth: u8) -> Result<Option<Resolved>> {
    if depth > 2 { return Ok(None); }
    // 1. <meta http-equiv="refresh" content="5; url=...">
    if let Some(u) = capture(r#"(?i)<meta[^>]+http-equiv=["']?refresh["']?[^>]+content=["']?\s*\d+\s*;\s*url=([^"'>]+)"#, html) {
        if let Some(abs) = absolutize(link, &u) {
            return Ok(Some(Resolved { url: abs, headers: vec![("Referer".into(), link.into())], ..Default::default() }));
        }
    }
    // 2. XFileSharing-style "free download" forms.
    if html.contains("name=\"op\"") || html.contains("name='op'") {
        if let Ok(Resolution::One(r)) = sites::xfs_from_html(client, link, html, None, &host_of(link)).await {
            return Ok(Some(r));
        }
    }
    // 3. Exactly one link that looks like a file, or one clearly labelled "download".
    let a_re = regex::Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a>"#).unwrap();
    let ext = regex::Regex::new(FILE_EXT).unwrap();
    let mut files: Vec<String> = Vec::new();
    let mut labelled: Vec<String> = Vec::new();
    for c in a_re.captures_iter(html) {
        let Some(abs) = absolutize(link, &c[1]) else { continue };
        let path = url::Url::parse(&abs).map(|u| u.path().to_string()).unwrap_or_default();
        let text = c[2].to_ascii_lowercase();
        if ext.is_match(&path) && !files.contains(&abs) { files.push(abs.clone()); }
        if (text.contains("download") || text.contains("direct link")) && !text.contains("app") && !labelled.contains(&abs) && abs != link { labelled.push(abs); }
    }
    let pick = if files.len() == 1 { files.pop() } else if labelled.len() == 1 { labelled.pop() } else { None };
    if let Some(u) = pick {
        return Ok(Some(Resolved { url: u, headers: vec![("Referer".into(), link.into())], ..Default::default() }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forms() {
        let html = r#"<form method="POST" action="/dl"><input type="hidden" name="op" value="download2"><input type="hidden" name="id" value="abc"><input type="submit" name="method_free" value="Free Download"></form>"#;
        let (action, f) = form_fields(html, "name=\"op\"").unwrap();
        assert_eq!(action.as_deref(), Some("/dl"));
        assert_eq!(f, vec![("op".into(), "download2".into()), ("id".into(), "abc".into()), ("method_free".into(), "Free Download".into())]);
    }
    #[test]
    fn abs() {
        assert_eq!(absolutize("https://a.com/x/y", "../z.zip?a=1&amp;b=2").unwrap(), "https://a.com/z.zip?a=1&b=2");
    }
}
