//! Built-in resolvers for popular hosts.

use super::*;
use anyhow::{Context, Result, bail};
use base64::Engine as _;

const UA_JSON: (&str, &str) = ("Accept", "application/json, text/plain, */*");

// ---------------------------------------------------------------- fuckingfast

pub async fn fuckingfast(client: &reqwest::Client, link: &str, hint: Option<String>) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    if u.path().starts_with("/dl/") {
        return Ok(Resolution::one(link, hint, "fuckingfast"));
    }
    let page = format!("https://fuckingfast.co{}", u.path());
    let p = get_page(client, &page, &[]).await?;
    check_status(&p, "fuckingfast")?;
    let lower = p.html.to_ascii_lowercase();
    if lower.contains("file not found") || lower.contains("file has been deleted") { bail!("fuckingfast: file removed"); }
    let name = hint.or_else(|| capture(r#"(?is)<span[^>]*class="[^"]*text-xl[^"]*"[^>]*>\s*([^<]+?)\s*</span>"#, &p.html))
        .or_else(|| capture(r"(?is)<title>\s*([^<]+?)\s*</title>", &p.html).filter(|s| s.contains('.')));
    // Current site: the button posts to /f/<id>/go (htmx) and the answer's HX-Redirect header is the file.
    let go = capture(r#"hx-post="([^"]+)""#, &p.html)
        .and_then(|h| absolutize(&page, &h))
        .unwrap_or_else(|| format!("https://fuckingfast.co/f{}/go", u.path()));
    let r = client.post(&go)
        .header("HX-Request", "true").header("HX-Current-URL", &page)
        .header("Origin", "https://fuckingfast.co").header("Referer", &page)
        .header("Content-Type", "application/x-www-form-urlencoded").header("Accept", "*/*")
        .body("").send().await?;
    let status = r.status().as_u16();
    let hdr = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).map(|s| s.to_string());
    let direct = hdr("hx-redirect").or_else(|| hdr("location")).filter(|s| !s.is_empty());
    let body = r.text().await.unwrap_or_default();
    let direct = direct
        .or_else(|| capture(r#"(https://fuckingfast\.co/dl/[^"'\s<>)]+)"#, &body))
        // Older pages: window.open("https://fuckingfast.co/dl/…") right in the page.
        .or_else(|| capture(r#"(https://fuckingfast\.co/dl/[^"'\s<>)]+)"#, &p.html));
    let Some(mut direct) = direct else {
        if status == 429 || body.to_ascii_lowercase().contains("rate limit") || lower.contains("rate limit") { bail!("fuckingfast: rate limited, retrying shortly"); }
        bail!("fuckingfast: couldn't get the download link (site changed, or the file was removed)");
    };
    if direct.starts_with('/') { direct = format!("https://fuckingfast.co{direct}"); }
    Ok(Resolution::One(Resolved { url: direct, filename: name, hoster: Some("fuckingfast".into()), headers: vec![("Referer".into(), page)], ..Default::default() }))
}

// ---------------------------------------------------------------- pixeldrain

pub async fn pixeldrain(client: &reqwest::Client, link: &str, hint: Option<String>) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    let segs: Vec<&str> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    match segs.as_slice() {
        ["u", id, ..] => Ok(Resolution::one(format!("https://pixeldrain.com/api/file/{id}?download"), hint, "pixeldrain")),
        ["api", "file", ..] => Ok(Resolution::one(link, hint, "pixeldrain")),
        ["l", id, ..] => {
            let v: serde_json::Value = client.get(format!("https://pixeldrain.com/api/list/{id}")).send().await?.error_for_status()?.json().await?;
            let files = v["files"].as_array().context("pixeldrain: empty list")?;
            let items = files.iter().filter_map(|f| Some(Item {
                link: format!("https://pixeldrain.com/u/{}", f["id"].as_str()?),
                name: f["name"].as_str().map(|s| s.to_string()),
                headers: vec![],
            })).collect();
            Ok(Resolution::Many { folder: v["title"].as_str().map(|s| s.to_string()), items })
        }
        _ => bail!("unrecognised pixeldrain link"),
    }
}

// ---------------------------------------------------------------- buzzheavier

pub async fn buzzheavier(client: &reqwest::Client, link: &str, hint: Option<String>) -> Result<Resolution> {
    let page = link.split('#').next().unwrap_or(link).trim_end_matches('/');
    let resp = client.get(format!("{page}/download")).header("hx-request", "true").header("referer", page).send().await?;
    let direct = resp.headers().get("hx-redirect").and_then(|v| v.to_str().ok()).map(|s| s.to_string());
    let Some(mut direct) = direct else { bail!("buzzheavier: no download link returned (file removed?)") };
    if direct.starts_with('/') { direct = format!("https://buzzheavier.com{direct}"); }
    Ok(Resolution::one(direct, hint, "buzzheavier"))
}

// ---------------------------------------------------------------- gofile

pub async fn gofile(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    let code = u.path_segments().and_then(|mut s| { let a = s.next()?; if a == "d" { s.next() } else { Some(a) } })
        .filter(|c| !c.is_empty()).context("gofile: link has no folder code")?.to_string();
    let want = u.fragment().and_then(|f| f.strip_prefix("osmium-file=")).map(|s| s.to_string());
    // Guest account token + the site's current "website token".
    let acc: serde_json::Value = client.post("https://api.gofile.io/accounts").header(UA_JSON.0, UA_JSON.1).send().await?.json().await?;
    let token = acc["data"]["token"].as_str().context("gofile: couldn't get a guest token")?.to_string();
    let wt = gofile_wt(client).await;
    let mut items = Vec::new();
    let mut stack = vec![(code.clone(), 0u8)];
    let mut folder_name = None;
    while let Some((c, depth)) = stack.pop() {
        let v: serde_json::Value = client
            .get(format!("https://api.gofile.io/contents/{c}?wt={wt}&cache=true&sortField=name&sortDirection=1"))
            .bearer_auth(&token).header("X-Website-Token", &wt).header(UA_JSON.0, UA_JSON.1)
            .send().await?.json().await?;
        match v["status"].as_str() {
            Some("ok") => {}
            Some("error-passwordRequired") => bail!("gofile: this folder is password protected"),
            Some("error-notFound") => bail!("gofile: folder not found (removed)"),
            Some("error-notPremium") | Some("error-wrongToken") | Some("error-rateLimit") =>
                bail!("gofile: Gofile blocks download apps — open the link in your browser and press download; the Osmium extension takes it from there"),
            Some(s) => bail!("gofile: {s} — try opening the link in your browser (the extension will catch the download)"),
            None => bail!("gofile: unexpected reply"),
        }
        let d = &v["data"];
        if depth == 0 { folder_name = d["name"].as_str().map(|s| s.to_string()); }
        if d["type"] == "file" {
            items.push((d["id"].as_str().unwrap_or("").to_string(), d["name"].as_str().map(|s| s.to_string()), d["link"].as_str().unwrap_or("").to_string()));
            continue;
        }
        if let Some(ch) = d["children"].as_object() {
            for f in ch.values() {
                if f["type"] == "folder" {
                    if depth < 3 { if let Some(cc) = f["code"].as_str().or(f["id"].as_str()) { stack.push((cc.to_string(), depth + 1)); } }
                } else if let Some(l) = f["link"].as_str() {
                    items.push((f["id"].as_str().unwrap_or("").to_string(), f["name"].as_str().map(|s| s.to_string()), l.to_string()));
                }
            }
        }
    }
    let cookie = vec![("Cookie".to_string(), format!("accountToken={token}"))];
    if let Some(w) = want {
        let (_, name, l) = items.into_iter().find(|(id, _, _)| *id == w).context("gofile: that file is no longer in the folder")?;
        return Ok(Resolution::One(Resolved { url: l, filename: name, hoster: Some("gofile".into()), headers: cookie, max_conns: Some(4), ..Default::default() }));
    }
    match items.len() {
        0 => bail!("gofile: folder is empty"),
        1 => {
            let (_, name, l) = items.remove(0);
            Ok(Resolution::One(Resolved { url: l, filename: name, hoster: Some("gofile".into()), headers: cookie, max_conns: Some(4), ..Default::default() }))
        }
        _ => Ok(Resolution::Many {
            folder: folder_name,
            // Each item re-resolves on its own, so expired guest tokens are never a problem on resume.
            items: items.into_iter().map(|(id, name, _)| Item { link: format!("https://gofile.io/d/{code}#osmium-file={id}"), name, headers: vec![] }).collect(),
        }),
    }
}

async fn gofile_wt(client: &reqwest::Client) -> String {
    for js in ["https://gofile.io/dist/js/config.js", "https://gofile.io/dist/js/global.js", "https://gofile.io/dist/js/alljs.js"] {
        if let Ok(r) = client.get(js).send().await {
            if let Ok(t) = r.text().await {
                if let Some(w) = capture(r#"(?:wt|websiteToken)\s*[:=]\s*["']([A-Za-z0-9]+)["']"#, &t) { return w; }
            }
        }
    }
    "4fd6sg89d7s6".into()
}

// ---------------------------------------------------------------- mediafire

pub async fn mediafire(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    if u.path().starts_with("/folder/") {
        let key = u.path_segments().and_then(|mut s| s.nth(1)).context("mediafire: no folder key")?;
        let v: serde_json::Value = client
            .get(format!("https://www.mediafire.com/api/1.5/folder/get_content.php?folder_key={key}&content_type=files&response_format=json&chunk_size=1000"))
            .send().await?.json().await?;
        let files = v["response"]["folder_content"]["files"].as_array().context("mediafire: folder is empty or private")?;
        let items: Vec<Item> = files.iter().filter_map(|f| Some(Item {
            link: f["links"]["normal_download"].as_str().map(|s| s.to_string()).or_else(|| f["quickkey"].as_str().map(|q| format!("https://www.mediafire.com/file/{q}/file")))?,
            name: f["filename"].as_str().map(|s| s.to_string()),
            headers: vec![],
        })).collect();
        if items.is_empty() { bail!("mediafire: folder has no files"); }
        let name = client.get(format!("https://www.mediafire.com/api/1.5/folder/get_info.php?folder_key={key}&response_format=json")).send().await.ok();
        let name = match name { Some(r) => r.json::<serde_json::Value>().await.ok().and_then(|v| v["response"]["folder_info"]["name"].as_str().map(|s| s.to_string())), None => None };
        return Ok(Resolution::Many { folder: name, items });
    }
    let p = get_page(client, link, &[]).await?;
    check_status(&p, "mediafire")?;
    if !p.is_html { return Ok(Resolution::one(p.url, None, "mediafire")); }
    mediafire_from_html(&p.html)
}

pub fn mediafire_from_html(html: &str) -> Result<Resolution> {
    let lower = html.to_ascii_lowercase();
    if lower.contains("file removed") || lower.contains("invalid or deleted file") || lower.contains("error.php?errno") {
        bail!("mediafire: file removed or link invalid");
    }
    let direct = capture(r#"(?is)id="downloadButton"[^>]*href="(https?://[^"]+)""#, html)
        .or_else(|| capture(r#"href="(https?://download\d*\.mediafire\.com/[^"]+)""#, html))
        .or_else(|| {
            let s = capture(r#"data-scrambled-url="([^"]+)""#, html)?;
            base64::engine::general_purpose::STANDARD.decode(s).ok().and_then(|b| String::from_utf8(b).ok())
        });
    let Some(direct) = direct else { bail!("mediafire: download button not found (page changed or needs a captcha)") };
    let name = capture(r#"(?is)<div class="filename">\s*([^<]+?)\s*</div>"#, html);
    Ok(Resolution::one(direct, name, "mediafire"))
}

// ---------------------------------------------------------------- google drive

fn gdrive_id(link: &str) -> Option<(String, bool)> {
    let u = url::Url::parse(link).ok()?;
    let segs: Vec<&str> = u.path_segments()?.collect();
    if let Some(i) = segs.iter().position(|s| *s == "folders") { return segs.get(i + 1).map(|s| (s.to_string(), true)); }
    if let Some(i) = segs.iter().position(|s| *s == "d") { return segs.get(i + 1).map(|s| (s.to_string(), false)); }
    u.query_pairs().find(|(k, _)| k == "id").map(|(_, v)| (v.to_string(), false))
}

pub async fn gdrive(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    if let Ok(u) = url::Url::parse(link) {
        if u.host_str() == Some("docs.google.com") {
            let segs: Vec<&str> = u.path_segments().map(|s| s.collect()).unwrap_or_default();
            let kind = segs.first().copied().unwrap_or("");
            let id = segs.iter().position(|s| *s == "d").and_then(|i| segs.get(i + 1)).copied();
            if let (Some(id), true) = (id, ["document", "spreadsheets", "presentation", "drawings"].contains(&kind)) {
                // An export link already: download it as is. A Docs/Sheets/Slides page: ask for its export.
                if segs.contains(&"export") { return Ok(Resolution::one(link, None, "google drive")); }
                let mime = match kind { "document" => "document", "spreadsheets" => "spreadsheet", "presentation" => "presentation", _ => "drawing" };
                let (url, _) = gdocs_export(&format!("application/vnd.google-apps.{mime}"), id).context("google docs: unsupported file")?;
                return Ok(Resolution::one(url, None, "google drive"));
            }
        }
    }
    let (id, folder) = gdrive_id(link).context("google drive: couldn't find the file id in the link")?;
    if folder {
        let p = get_page(client, &format!("https://drive.google.com/drive/folders/{id}"), &[]).await?;
        check_status(&p, "google drive")?;
        let items = gdrive_folder_items(&p.html, &id);
        if items.is_empty() { bail!("google drive: couldn't list this folder (private, or too big — open it in the browser and download files from there)"); }
        let title = capture(r"(?is)<title>\s*([^<]+?)\s*(?:-\s*Google Drive)?\s*</title>", &p.html);
        return Ok(Resolution::Many { folder: title, items });
    }
    let base = format!("https://drive.usercontent.google.com/download?id={id}&export=download&authuser=0");
    let p = get_page(client, &base, &[]).await?;
    if p.status == 404 { bail!("google drive: file not found or not shared publicly"); }
    if !p.is_html { return Ok(Resolution::one(base, None, "google drive")); }
    gdrive_confirm(&p.html, &id)
}

/// Big files show a "can't scan for viruses" page; its form holds the real download link.
pub fn gdrive_confirm(html: &str, id: &str) -> Result<Resolution> {
    let lower = html.to_ascii_lowercase();
    if lower.contains("quota exceeded") || lower.contains("too many users have viewed or downloaded") {
        bail!("google drive: download limit reached for today — try tomorrow, or 'make a copy' to your own Drive");
    }
    if lower.contains("you need access") || lower.contains("request access") { bail!("google drive: this file isn't shared publicly"); }
    let Some((action, fields)) = form_fields(html, "download") else { bail!("google drive: unexpected page (needs sign-in?)") };
    let action = action.unwrap_or_else(|| "https://drive.usercontent.google.com/download".into());
    let mut u = url::Url::parse(&absolutize("https://drive.usercontent.google.com/", &action).unwrap_or(action))?;
    {
        let mut q = u.query_pairs_mut();
        for (k, v) in &fields { q.append_pair(k, v); }
        if !fields.iter().any(|(k, _)| k == "id") { q.append_pair("id", id); }
    }
    let name = capture(r#"(?is)<span class="uc-name-size"><a[^>]*>([^<]+)</a>"#, html);
    Ok(Resolution::one(u.to_string(), name, "google drive"))
}

/// Export address for a Google Docs/Sheets/Slides/Drawings file, by its type, with the file extension.
fn gdocs_export(mime: &str, id: &str) -> Option<(String, &'static str)> {
    let kind = mime.strip_prefix("application/vnd.google-apps.")?;
    Some(match kind {
        "document" => (format!("https://docs.google.com/document/d/{id}/export?format=docx"), "docx"),
        "spreadsheet" => (format!("https://docs.google.com/spreadsheets/d/{id}/export?format=xlsx"), "xlsx"),
        "presentation" => (format!("https://docs.google.com/presentation/d/{id}/export?format=pptx"), "pptx"),
        "drawing" => (format!("https://docs.google.com/drawings/d/{id}/export/png"), "png"),
        _ => return None,
    })
}

pub fn gdrive_folder_items(html: &str, folder: &str) -> Vec<Item> {
    let s = html.replace("\\x22", "\"").replace("\\x5b", "[").replace("\\x5d", "]").replace("\\/", "/");
    let re = regex::Regex::new(&format!(r#"\["([A-Za-z0-9_-]{{20,}})",\["{}"\],"([^"]+)","([^"]+)""#, regex::escape(folder))).unwrap();
    let mut out: Vec<Item> = Vec::new();
    for c in re.captures_iter(&s) {
        if c[3].contains("folder") { continue; }
        let (link, name) = match gdocs_export(&c[3], &c[1]) {
            // Google Docs/Sheets/Slides have no file to download; Drive converts them on request.
            Some((url, ext)) => {
                let n = c[2].to_string();
                let n = if n.to_ascii_lowercase().ends_with(&format!(".{ext}")) { n } else { format!("{n}.{ext}") };
                (url, n)
            }
            None => (format!("https://drive.google.com/file/d/{}/view", &c[1]), c[2].to_string()),
        };
        if out.iter().any(|i| i.link == link) { continue; }
        out.push(Item { link, name: Some(name), headers: vec![] });
    }
    out
}

// ---------------------------------------------------------------- dropbox / onedrive

pub fn dropbox(link: &str) -> Result<Resolution> {
    let mut u = url::Url::parse(link)?;
    let pairs: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "dl" && k != "raw").map(|(k, v)| (k.into(), v.into())).collect();
    u.query_pairs_mut().clear().extend_pairs(pairs).append_pair("dl", "1");
    Ok(Resolution::one(u.to_string(), None, "dropbox"))
}

pub fn onedrive(link: &str) -> Result<Resolution> {
    let host = host_of(link);
    if host.ends_with("sharepoint.com") {
        let mut u = url::Url::parse(link)?;
        let pairs: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "download" && k != "e").map(|(k, v)| (k.into(), v.into())).collect();
        u.query_pairs_mut().clear().extend_pairs(pairs).append_pair("download", "1");
        return Ok(Resolution::one(u.to_string(), None, "sharepoint"));
    }
    // Personal OneDrive share links work through the shares API.
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(link.split('#').next().unwrap_or(link));
    Ok(Resolution::one(format!("https://api.onedrive.com/v1.0/shares/u!{enc}/root/content"), None, "onedrive"))
}

// ---------------------------------------------------------------- krakenfiles

pub async fn krakenfiles(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let p = get_page(client, link, &[]).await?;
    check_status(&p, "krakenfiles")?;
    let (action, fields) = form_fields(&p.html, "token").context("krakenfiles: download form not found (file removed?)")?;
    let action = absolutize(&p.url, &action.unwrap_or_default()).context("krakenfiles: bad form")?;
    let v: serde_json::Value = client.post(action).header("hash", fields.iter().find(|(k, _)| k == "hash").map(|(_, v)| v.as_str()).unwrap_or(""))
        .form(&fields).send().await?.json().await.context("krakenfiles: unexpected reply")?;
    let url = v["url"].as_str().context("krakenfiles: no link in reply")?;
    let name = capture(r#"(?is)<span class="coin-name">\s*<h5>\s*([^<]+?)\s*</h5>"#, &p.html);
    Ok(Resolution::one(url, name, "krakenfiles"))
}

// ---------------------------------------------------------------- 1fichier

pub async fn onefichier(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let page = link.split('#').next().unwrap_or(link).to_string();
    let p = get_page(client, &page, &[]).await?;
    check_status(&p, "1fichier")?;
    onefichier_check(&p.html)?;
    let (_, mut fields) = form_fields(&p.html, "adz").context("1fichier: download form not found")?;
    fields.retain(|(k, _)| k != "did");
    fields.push(("dl_no_ssl".into(), "on".into()));
    fields.push(("dlinline".into(), "on".into()));
    let r = client.post(&page).header("Referer", &page).form(&fields).send().await?;
    let p2 = page_from(r).await?;
    if !p2.is_html { return Ok(Resolution::One(Resolved { url: p2.url, hoster: Some("1fichier".into()), max_conns: Some(1), ..Default::default() })); }
    onefichier_check(&p2.html)?;
    let url = capture(r#"(?is)<a\s+href="(https?://[a-z0-9-]+\.1fichier\.com/[^"]+)"[^>]*class="ok btn-general"#, &p2.html)
        .or_else(|| capture(r#"href="(https?://a-\d+\.1fichier\.com/[^"]+)""#, &p2.html))
        .context("1fichier: download link not found")?;
    Ok(Resolution::One(Resolved { url, hoster: Some("1fichier".into()), max_conns: Some(1), ..Default::default() }))
}

fn onefichier_check(html: &str) -> Result<()> {
    let l = html.to_ascii_lowercase();
    if let Some(m) = capture(r"(?i)you must wait (\d+) minutes", html) { bail!("1fichier: free users must wait {m} minutes between downloads"); }
    if l.contains("file not found") || l.contains("the requested file has been deleted") { bail!("1fichier: file removed"); }
    if l.contains("password") && l.contains("protected") { bail!("1fichier: file is password protected"); }
    Ok(())
}

// ---------------------------------------------------------------- wetransfer

pub async fn wetransfer(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    // we.tl short links redirect to the full /downloads/<id>/<hash> form.
    let full = if host_of(link).ends_with("we.tl") { client.get(link).send().await?.url().to_string() } else { link.to_string() };
    let u = url::Url::parse(&full)?;
    let segs: Vec<&str> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    let i = segs.iter().position(|s| *s == "downloads").context("wetransfer: unexpected link")?;
    let rest = &segs[i + 1..];
    let (id, recipient, hash) = match rest.len() { 2 => (rest[0], None, rest[1]), 3 => (rest[0], Some(rest[1]), rest[2]), _ => bail!("wetransfer: unexpected link") };
    let mut body = serde_json::json!({"security_hash": hash, "intent": "entire_transfer"});
    if let Some(r) = recipient { body["recipient_id"] = serde_json::json!(r); }
    let v: serde_json::Value = client.post(format!("https://wetransfer.com/api/v4/transfers/{id}/download"))
        .header("x-requested-with", "XMLHttpRequest").header(UA_JSON.0, UA_JSON.1).json(&body).send().await?.json().await?;
    if let Some(e) = v["message"].as_str() { bail!("wetransfer: {e}"); }
    let url = v["direct_link"].as_str().context("wetransfer: transfer expired or removed")?;
    Ok(Resolution::one(url, None, "wetransfer"))
}

// ---------------------------------------------------------------- sourceforge

pub async fn sourceforge(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let mut l = link.to_string();
    if l.contains("/files/") && !l.trim_end_matches('/').ends_with("/download") { l = format!("{}/download", l.trim_end_matches('/')); }
    // SourceForge refuses a browser name from a non-browser, so speak as the app throughout.
    let ua = [("User-Agent", crate::engine::PLAIN_UA)];
    let p = get_page(client, &l, &ua).await?;
    check_status(&p, "sourceforge")?;
    let headers = vec![("User-Agent".to_string(), crate::engine::PLAIN_UA.to_string())];
    let done = |url: String| Ok(Resolution::One(Resolved { url, hoster: Some("sourceforge".into()), headers: headers.clone(), ..Default::default() }));
    if !p.is_html { return done(p.url); }
    let direct = capture(r#"(?i)<meta[^>]+http-equiv=["']?refresh["']?[^>]+url=([^"'>]+)"#, &p.html)
        .or_else(|| capture(r#"(?i)href="(https://downloads\.sourceforge\.net/[^"]+)""#, &p.html))
        .context("sourceforge: no mirror link found")?;
    done(unescape(&direct))
}

// ---------------------------------------------------------------- datanodes + XFileSharing family

pub async fn datanodes(client: &reqwest::Client, link: &str, hint: Option<String>) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    let id = u.path_segments().and_then(|mut s| s.next()).filter(|s| !s.is_empty()).context("datanodes: no file id")?.to_string();
    let fname = u.path_segments().and_then(|s| s.last()).map(util::decode).filter(|s| s.contains('.')).or(hint);
    let fields = [("op", "download2"), ("id", id.as_str()), ("rand", ""), ("referer", "https://datanodes.to/download"), ("method_free", "Free Download >>"), ("method_premium", ""), ("dl", "1")];
    let r = client.post("https://datanodes.to/download").header("Referer", "https://datanodes.to/download").form(&fields).send().await?;
    let p = page_from(r).await?;
    if !p.is_html { return Ok(Resolution::One(Resolved { url: p.url, filename: fname, hoster: Some("datanodes".into()), max_conns: Some(2), ..Default::default() })); }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&p.html) {
        if let Some(u) = v["url"].as_str() {
            return Ok(Resolution::One(Resolved { url: util::decode(u), filename: fname, hoster: Some("datanodes".into()), max_conns: Some(2), ..Default::default() }));
        }
    }
    // Fall back to the classic two-step form.
    xfs(client, link, fname, "datanodes.to").await
}

pub async fn xfs(client: &reqwest::Client, link: &str, hint: Option<String>, host: &str) -> Result<Resolution> {
    let p = get_page(client, link, &[]).await?;
    check_status(&p, host)?;
    if !p.is_html { return Ok(Resolution::one(p.url, hint, host)); }
    xfs_from_html(client, &p.url, &p.html, hint, host).await
}

/// XFileSharing sites: submit the "free download" form (op=download1 → download2), wait out any countdown,
/// and take the link (or redirect) at the end.
pub async fn xfs_from_html(client: &reqwest::Client, page: &str, html: &str, hint: Option<String>, host: &str) -> Result<Resolution> {
    let mut html = html.to_string();
    let mut page = page.to_string();
    for _ in 0..4 {
        if let Some(d) = xfs_direct(&html) {
            return Ok(Resolution::One(Resolved { url: d, filename: hint, hoster: Some(host.into()), headers: vec![("Referer".into(), page.clone())], max_conns: Some(2), ..Default::default() }));
        }
        let l = html.to_ascii_lowercase();
        if l.contains("g-recaptcha") || l.contains("h-captcha") || l.contains("cf-turnstile") {
            bail!("{host}: needs a captcha — open the link in your browser; the osmium extension will catch the download");
        }
        if l.contains("file not found") || l.contains("file was deleted") || l.contains("no such file") { bail!("{host}: file removed"); }
        let Some((action, mut fields)) = form_fields(&html, "name=\"op\"").or_else(|| form_fields(&html, "name='op'")) else {
            bail!("{host}: download form not found (page changed?)");
        };
        if !fields.iter().any(|(k, _)| k == "method_free") { fields.push(("method_free".into(), "Free Download".into())); }
        fields.retain(|(k, _)| k != "method_premium");
        if let Some(secs) = capture(r#"(?is)id=["']countdown["'][^>]*>\s*(?:<[^>]+>\s*)*(\d{1,3})"#, &html).and_then(|s| s.parse::<u64>().ok()) {
            tokio::time::sleep(std::time::Duration::from_secs(secs.min(90) + 1)).await;
        }
        let target = action.and_then(|a| absolutize(&page, &a)).filter(|a| !a.is_empty()).unwrap_or(page.clone());
        let r = client.post(&target).header("Referer", &page).form(&fields).send().await?;
        let p = page_from(r).await?;
        if !p.is_html {
            return Ok(Resolution::One(Resolved { url: p.url, filename: hint, hoster: Some(host.into()), max_conns: Some(2), ..Default::default() }));
        }
        page = p.url;
        html = p.html;
    }
    bail!("{host}: couldn't reach the download link")
}

fn xfs_direct(html: &str) -> Option<String> {
    capture(r#"(?is)<a[^>]+href=["'](https?://[^"']+)["'][^>]*>\s*(?:<[^>]+>\s*)*(?:click here to download|download file|direct download link|download now)"#, html)
        .or_else(|| capture(r#"(?is)id=["']direct_link["'][^>]*>\s*<a[^>]+href=["'](https?://[^"']+)"#, html))
        .or_else(|| capture(r#"(?i)href=["'](https?://[^"']+/d/[A-Za-z0-9]{20,}/[^"']+)["']"#, html))
}

// ---------------------------------------------------------------- itch.io

#[derive(Debug, Clone)]
pub struct ItchUpload {
    pub id: String,
    pub name: String,
    pub platforms: Vec<String>,
}

pub fn itch_uploads(html: &str) -> Vec<ItchUpload> {
    let mut out = Vec::new();
    // Each upload row: <div class="upload"> … data-upload_id="123" … <strong class="name" title="Game.zip">
    for block in html.split("class=\"upload\"").skip(1) {
        let block = &block[..block.len().min(4000)];
        let Some(id) = capture(r#"data-upload_id="(\d+)""#, block) else { continue };
        let name = capture(r#"(?is)class="name"[^>]*title="([^"]+)""#, block)
            .or_else(|| capture(r#"(?is)class="name"[^>]*>\s*([^<]+?)\s*<"#, block))
            .unwrap_or_else(|| format!("upload {id}"));
        let platforms = regex::Regex::new(r#"title="Download for ([A-Za-z]+)""#).unwrap()
            .captures_iter(block).map(|c| c[1].to_ascii_lowercase()).collect();
        if !out.iter().any(|u: &ItchUpload| u.id == id) { out.push(ItchUpload { id, name, platforms }); }
    }
    out
}

pub async fn itch(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    let u = url::Url::parse(link)?;
    let host = u.host_str().unwrap_or("").to_string();
    let mut segs: Vec<String> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).map(|x| x.to_string()).collect()).unwrap_or_default();
    if host == "itch.io" || segs.is_empty() { bail!("itch.io: paste the game's page link (like https://creator.itch.io/game)"); }
    let game = segs.remove(0);
    let page = format!("https://{host}/{game}");
    let want = u.fragment().and_then(|f| f.strip_prefix("osmium-upload=")).map(|s| s.to_string());
    let mut key: Option<String> = if segs.first().map(|s| s == "download").unwrap_or(false) { segs.get(1).cloned() } else { None };

    let p = get_page(client, &page, &[]).await?;
    check_status(&p, "itch.io")?;
    let mut csrf = capture(r#"<meta name="csrf_token" value="([^"]+)""#, &p.html).unwrap_or_default();
    let mut referer = page.clone();
    let title = capture(r#"(?is)<h1 class="game_title">\s*([^<]+?)\s*</h1>"#, &p.html)
        .or_else(|| capture(r#"<meta property="og:title" content="([^"]+)""#, &p.html));
    let mut uploads = if key.is_none() { itch_uploads(&p.html) } else { vec![] };
    let mut source = "view_game";

    if uploads.is_empty() {
        // Name-your-price / donation games: ask for the free download page ("No thanks, just take me to the downloads").
        let dl_page = match &key {
            Some(k) => format!("{page}/download/{k}"),
            None => {
                let v: serde_json::Value = client.post(format!("{page}/download_url")).header("Referer", &page)
                    .header("X-Requested-With", "XMLHttpRequest").form(&[("csrf_token", csrf.as_str())]).send().await?.json().await
                    .context("itch.io: unexpected reply")?;
                if let Some(errs) = v["errors"].as_array() {
                    let e = errs.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join(", ");
                    bail!("itch.io: this game has to be bought first ({e}). After buying, open your download page in the browser — the osmium extension will catch it");
                }
                v["url"].as_str().context("itch.io: this game isn't downloadable for free")?.to_string()
            }
        };
        key = url::Url::parse(&dl_page).ok().and_then(|x| x.path_segments().and_then(|s| s.last().map(|s| s.to_string())));
        let p2 = get_page(client, &dl_page, &[("Referer", page.as_str())]).await?;
        check_status(&p2, "itch.io")?;
        uploads = itch_uploads(&p2.html);
        source = "game_download";
        // The download page has its own token, and the site expects it (and that page as referer).
        if let Some(c) = capture(r#"<meta name="csrf_token" value="([^"]+)""#, &p2.html) { csrf = c; }
        referer = dl_page.clone();
    }
    if uploads.is_empty() { bail!("itch.io: no downloadable files (browser-only game, or paid)"); }

    // Same request itch.io's own Download button makes (checked against the live site).
    let file_url = |id: &str| format!("{page}/file/{id}?source={source}&after_download_lightbox=1&as_props=1");
    let fetch_cdn = |id: String| {
        let csrf = csrf.clone();
        let url = file_url(&id);
        let page = referer.clone();
        async move {
            let v: serde_json::Value = client.post(url).header("Referer", page).header("X-Requested-With", "XMLHttpRequest")
                .form(&[("csrf_token", csrf.as_str())]).send().await?.json().await.context("itch.io: unexpected reply")?;
            v["url"].as_str().map(|s| s.to_string()).context("itch.io: no download link (file may need a purchase)")
        }
    };

    if let Some(w) = want {
        let up = uploads.iter().find(|x| x.id == w).cloned().context("itch.io: that file was removed by the creator")?;
        let cdn = fetch_cdn(up.id.clone()).await?;
        return Ok(Resolution::One(Resolved { url: cdn, filename: Some(up.name), hoster: Some("itch.io".into()), ..Default::default() }));
    }
    // Prefer this computer's platform when the creator labelled their uploads.
    let os = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" };
    let mine: Vec<ItchUpload> = uploads.iter().filter(|x| x.platforms.iter().any(|p| p == os)).cloned().collect();
    let chosen = if !mine.is_empty() { mine } else { uploads };
    if chosen.len() == 1 {
        let up = chosen.into_iter().next().unwrap();
        let cdn = fetch_cdn(up.id.clone()).await?;
        return Ok(Resolution::One(Resolved { url: cdn, filename: Some(up.name), hoster: Some("itch.io".into()), ..Default::default() }));
    }
    let base = match &key { Some(k) => format!("{page}/download/{k}"), None => page.clone() };
    Ok(Resolution::Many {
        folder: title,
        items: chosen.into_iter().map(|up| Item { link: format!("{base}#osmium-upload={}", up.id), name: Some(up.name), headers: vec![] }).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mediafire_page() {
        let html = r#"<div class="filename">Cool Mod.zip</div><a class="input popsok" aria-label="Download file" href="https://download1234.mediafire.com/abc/xyz/Cool+Mod.zip" id="downloadButton">Download (5MB)</a>"#;
        match mediafire_from_html(html).unwrap() { Resolution::One(r) => { assert!(r.url.starts_with("https://download1234")); assert_eq!(r.filename.as_deref(), Some("Cool Mod.zip")); } _ => panic!() }
        let scrambled = format!(r#"<a id="downloadButton" href="javascript:void(0)" data-scrambled-url="{}">"#, base64::engine::general_purpose::STANDARD.encode("https://download9.mediafire.com/q/f.zip"));
        match mediafire_from_html(&scrambled).unwrap() { Resolution::One(r) => assert_eq!(r.url, "https://download9.mediafire.com/q/f.zip"), _ => panic!() }
    }
    #[test]
    fn gdrive_warning_page() {
        let html = r#"<form id="download-form" action="https://drive.usercontent.google.com/download" method="get"><input type="submit" id="uc-download-link" value="Download anyway"/><input type="hidden" name="id" value="1AbC"><input type="hidden" name="export" value="download"><input type="hidden" name="confirm" value="t"><input type="hidden" name="uuid" value="u-1"></form><span class="uc-name-size"><a href="/open?id=1AbC">big.iso</a> (4.2G)</span>"#;
        match gdrive_confirm(html, "1AbC").unwrap() { Resolution::One(r) => { assert!(r.url.contains("confirm=t") && r.url.contains("uuid=u-1")); assert_eq!(r.filename.as_deref(), Some("big.iso")); } _ => panic!() }
        assert_eq!(gdrive_id("https://drive.google.com/file/d/1AbCdEf/view?usp=sharing"), Some(("1AbCdEf".into(), false)));
        assert_eq!(gdrive_id("https://drive.google.com/drive/folders/1Fold?usp=x"), Some(("1Fold".into(), true)));
        assert_eq!(gdrive_id("https://drive.google.com/uc?id=1Q&export=download"), Some(("1Q".into(), false)));
    }
    #[test]
    fn gdrive_folder() {
        let html = r#"window['_DRIVE_ivd'] = '\x5b\x5b\x22FILEID0000000000000000001\x22,\x5b\x22FOLD\x22\x5d,\x22a.zip\x22,\x22application\/zip\x22'"#;
        let items = gdrive_folder_items(html, "FOLD");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name.as_deref(), Some("a.zip"));
        let doc = r#"\x5b\x22DOCID00000000000000000001\x22,\x5b\x22FOLD\x22\x5d,\x22notes\x22,\x22application\/vnd.google-apps.document\x22"#;
        let items = gdrive_folder_items(doc, "FOLD");
        assert_eq!(items[0].name.as_deref(), Some("notes.docx"));
        assert!(items[0].link.contains("/document/d/DOCID00000000000000000001/export?format=docx"));
    }
    #[test]
    fn itch_rows() {
        let html = r#"<div class="upload"><div class="upload_name"><strong class="name" title="Game-win.zip">Game-win.zip</strong></div><span class="download_platforms"><span title="Download for Windows" class="icon icon-windows8"></span></span><a data-upload_id="111" class="button download_btn">Download</a></div><div class="upload"><strong class="name" title="Game-linux.tar.gz">x</strong><span title="Download for Linux"></span><a data-upload_id="222" class="button">Download</a></div>"#;
        let u = itch_uploads(html);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].id, "111");
        assert_eq!(u[0].platforms, vec!["windows"]);
        assert_eq!(u[1].name, "Game-linux.tar.gz");
    }
    #[test]
    fn dropbox_and_onedrive() {
        match dropbox("https://www.dropbox.com/scl/fi/abc/file.zip?rlkey=k&dl=0").unwrap() { Resolution::One(r) => assert_eq!(r.url, "https://www.dropbox.com/scl/fi/abc/file.zip?rlkey=k&dl=1"), _ => panic!() }
        match onedrive("https://1drv.ms/u/s!AbC").unwrap() { Resolution::One(r) => assert!(r.url.starts_with("https://api.onedrive.com/v1.0/shares/u!aHR0cHM6Ly8xZHJ2Lm1zL3Uvcy")), _ => panic!() }
    }
    #[test]
    fn xfs_links() {
        assert_eq!(xfs_direct(r#"<a href="https://s1.host.com/d/abcdefghijklmnopqrstuvwxyz/file.rar">Click here to download</a>"#).as_deref(), Some("https://s1.host.com/d/abcdefghijklmnopqrstuvwxyz/file.rar"));
    }
}
