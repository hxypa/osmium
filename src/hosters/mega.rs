//! MEGA: links carry the decryption key in the URL fragment; files are AES-128-CTR encrypted.

use super::{Item, Resolution, Resolved};
use aes::Aes128;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail};
use base64::Engine as _;

#[derive(Clone, Debug, PartialEq)]
pub struct MegaKey {
    pub key: [u8; 16],
    pub nonce: [u8; 8],
}

impl MegaKey {
    /// XOR the keystream for `buf`, which starts at byte `offset` of the file.
    pub fn apply(&self, buf: &mut [u8], offset: u64) {
        let cipher = Aes128::new(GenericArray::from_slice(&self.key));
        let mut pos = 0usize;
        let mut off = offset;
        while pos < buf.len() {
            let block_idx = off / 16;
            let in_block = (off % 16) as usize;
            let mut ctr = [0u8; 16];
            ctr[..8].copy_from_slice(&self.nonce);
            ctr[8..].copy_from_slice(&block_idx.to_be_bytes());
            let mut ks = GenericArray::clone_from_slice(&ctr);
            cipher.encrypt_block(&mut ks);
            let n = (16 - in_block).min(buf.len() - pos);
            for i in 0..n {
                buf[pos + i] ^= ks[in_block + i];
            }
            pos += n;
            off += n as u64;
        }
    }
}

pub fn b64(s: &str) -> Result<Vec<u8>> {
    let clean: String = s.trim().replace(',', "").chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(clean.trim_end_matches('='))
        .context("bad MEGA key")
}

fn words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// 32-byte file key → AES key + CTR nonce.
pub fn derive(raw: &[u8]) -> Result<MegaKey> {
    if raw.len() < 32 { bail!("MEGA key is incomplete — copy the whole link including the part after #"); }
    let a = words(&raw[..32]);
    let k = [a[0] ^ a[4], a[1] ^ a[5], a[2] ^ a[6], a[3] ^ a[7]];
    let mut key = [0u8; 16];
    for (i, w) in k.iter().enumerate() { key[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes()); }
    let mut nonce = [0u8; 8];
    nonce[..4].copy_from_slice(&a[4].to_be_bytes());
    nonce[4..].copy_from_slice(&a[5].to_be_bytes());
    Ok(MegaKey { key, nonce })
}

fn aes_ecb_decrypt(key: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let c = Aes128::new(GenericArray::from_slice(key));
    let mut out = data.to_vec();
    for chunk in out.chunks_mut(16) {
        if chunk.len() == 16 {
            let b = GenericArray::from_mut_slice(chunk);
            c.decrypt_block(b);
        }
    }
    out
}

/// File attributes are AES-CBC (zero IV) encrypted JSON: `MEGA{"n":"name.ext"}`.
pub fn decrypt_name(key: &[u8; 16], at: &str) -> Option<String> {
    let data = b64(at).ok()?;
    let c = Aes128::new(GenericArray::from_slice(key));
    let mut prev = [0u8; 16];
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        if chunk.len() < 16 { break; }
        let mut b = GenericArray::clone_from_slice(chunk);
        c.decrypt_block(&mut b);
        for i in 0..16 { out.push(b[i] ^ prev[i]); }
        prev.copy_from_slice(chunk);
    }
    let s = String::from_utf8_lossy(&out).trim_end_matches('\0').to_string();
    let json = s.strip_prefix("MEGA")?;
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v["n"].as_str().map(|s| s.to_string())
}

const API: &str = "https://g.api.mega.co.nz/cs";

fn api_url() -> String {
    std::env::var("OSMIUM_MEGA_API").unwrap_or_else(|_| API.to_string())
}

async fn api(client: &reqwest::Client, body: serde_json::Value, folder: Option<&str>) -> Result<serde_json::Value> {
    let seq: u32 = rand_seq();
    let mut url = format!("{}?id={seq}", api_url());
    if let Some(f) = folder { url.push_str(&format!("&n={f}")); }
    let v: serde_json::Value = client.post(url).json(&body).send().await?.error_for_status()?.json().await?;
    if let Some(code) = v.as_i64().or_else(|| v.get(0).and_then(|x| x.as_i64())) {
        bail!("{}", mega_error(code));
    }
    Ok(v.get(0).cloned().unwrap_or(v))
}

fn rand_seq() -> u32 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1)) % 1_000_000_000
}

fn mega_error(code: i64) -> &'static str {
    match code {
        -2 => "MEGA: bad request",
        -3 | -6 => "MEGA is busy, try again shortly",
        -9 => "MEGA: file not found (removed or wrong key)",
        -11 => "MEGA: access denied",
        -16 => "MEGA: the uploader's account is blocked",
        -17 | -4 => "MEGA: transfer quota exceeded, wait a few hours or use a VPN",
        -18 => "MEGA: temporarily unavailable, try later",
        _ => "MEGA error",
    }
}

/// Parsed MEGA link.
#[derive(Debug, PartialEq)]
pub enum Link {
    File { id: String, key: String },
    Folder { id: String, key: String, file: Option<String> },
}

pub fn parse(link: &str) -> Option<Link> {
    let u = url::Url::parse(link).ok()?;
    let path = u.path().to_string();
    let frag = u.fragment().unwrap_or("").to_string();
    // New style: /file/ID#KEY, /folder/ID#KEY, /folder/ID#KEY/file/NODE
    if let Some(id) = path.strip_prefix("/file/") {
        return Some(Link::File { id: id.trim_end_matches('/').into(), key: frag });
    }
    if let Some(id) = path.strip_prefix("/folder/") {
        let mut parts = frag.split('/');
        let key = parts.next().unwrap_or("").to_string();
        let file = match (parts.next(), parts.next()) { (Some("file"), Some(n)) => Some(n.to_string()), _ => None };
        return Some(Link::Folder { id: id.trim_end_matches('/').into(), key, file });
    }
    // Old style: #!ID!KEY and #F!ID!KEY
    if let Some(rest) = frag.strip_prefix('!') {
        let mut p = rest.splitn(2, '!');
        return Some(Link::File { id: p.next()?.into(), key: p.next()?.into() });
    }
    if let Some(rest) = frag.strip_prefix("F!") {
        let mut p = rest.splitn(2, '!');
        return Some(Link::Folder { id: p.next()?.into(), key: p.next()?.into(), file: None });
    }
    None
}

pub async fn resolve(client: &reqwest::Client, link: &str) -> Result<Resolution> {
    match parse(link).context("unrecognised MEGA link")? {
        Link::File { id, key } => {
            let mk = derive(&b64(&key)?)?;
            let v = api(client, serde_json::json!([{"a": "g", "g": 1, "ssl": 2, "p": id}]), None).await?;
            let url = v["g"].as_str().context("MEGA gave no download address")?.to_string();
            let name = v["at"].as_str().and_then(|at| decrypt_name(&mk.key, at));
            Ok(Resolution::One(Resolved { url, filename: name, hoster: Some("mega".into()), no_ranges: true, mega: Some(mk), max_conns: Some(1), ..Default::default() }))
        }
        Link::Folder { id, key, file } => {
            let fkey_raw = b64(&key)?;
            if fkey_raw.len() < 16 { bail!("MEGA folder key is incomplete"); }
            let mut fkey = [0u8; 16];
            fkey.copy_from_slice(&fkey_raw[..16]);
            let v = api(client, serde_json::json!([{"a": "f", "c": 1, "r": 1, "ca": 1}]), Some(&id)).await?;
            let nodes = v["f"].as_array().context("MEGA folder is empty")?;
            let mut items = Vec::new();
            let mut folder_name = None;
            for n in nodes {
                let kind = n["t"].as_i64().unwrap_or(0);
                let enc = n["k"].as_str().unwrap_or("").split('/').next().unwrap_or("").split(':').nth(1).unwrap_or("");
                let Ok(enc) = b64(enc) else { continue };
                let raw = aes_ecb_decrypt(&fkey, &enc);
                if kind == 1 {
                    if folder_name.is_none() && raw.len() >= 16 {
                        let mut k = [0u8; 16];
                        k.copy_from_slice(&raw[..16]);
                        folder_name = n["a"].as_str().and_then(|a| decrypt_name(&k, a));
                    }
                    continue;
                }
                if kind != 0 || raw.len() < 32 { continue; }
                let node = n["h"].as_str().unwrap_or("").to_string();
                let mk = derive(&raw)?;
                let name = n["a"].as_str().and_then(|a| decrypt_name(&mk.key, a));
                if let Some(want) = &file {
                    if &node != want { continue; }
                    let g = api(client, serde_json::json!([{"a": "g", "g": 1, "ssl": 2, "n": node}]), Some(&id)).await?;
                    let url = g["g"].as_str().context("MEGA gave no download address")?.to_string();
                    return Ok(Resolution::One(Resolved { url, filename: name, hoster: Some("mega".into()), no_ranges: true, mega: Some(mk), max_conns: Some(1), ..Default::default() }));
                }
                items.push(Item { link: format!("https://mega.nz/folder/{id}#{key}/file/{node}"), name, headers: vec![] });
            }
            if file.is_some() { bail!("MEGA: that file isn't in the folder anymore"); }
            if items.is_empty() { bail!("MEGA folder has no files"); }
            Ok(Resolution::Many { folder: folder_name, items })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ctr_matches_streaming() {
        let mk = MegaKey { key: [7u8; 16], nonce: [3u8; 8] };
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 % 251) as u8).collect();
        let mut whole = data.clone();
        mk.apply(&mut whole, 0);
        // Decrypting in odd-sized pieces at offsets must give the same result.
        let mut pieces = data.clone();
        let mut off = 0usize;
        for step in [5usize, 17, 100, 3, 400, 475] {
            let end = (off + step).min(pieces.len());
            mk.apply(&mut pieces[off..end], off as u64);
            off = end;
        }
        assert_eq!(whole, pieces);
        let mut back = whole.clone();
        mk.apply(&mut back, 0);
        assert_eq!(back, data);
    }
    #[test]
    fn links() {
        assert_eq!(parse("https://mega.nz/file/AbCd#KeyKey"), Some(Link::File { id: "AbCd".into(), key: "KeyKey".into() }));
        assert_eq!(parse("https://mega.nz/#!AbCd!KeyKey"), Some(Link::File { id: "AbCd".into(), key: "KeyKey".into() }));
        assert_eq!(parse("https://mega.nz/folder/F1#FK/file/N9"), Some(Link::Folder { id: "F1".into(), key: "FK".into(), file: Some("N9".into()) }));
    }
}
