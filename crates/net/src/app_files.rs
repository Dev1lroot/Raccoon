// SPDX-License-Identifier: AGPL-3.0-or-later
//! A program that embeds Raccoon serves its own files as a site of their own: a host name that never reaches the
//! network. It is an ordinary https origin to the page, so relative links, modules, fetch() and storage all work.

use std::sync::{Arc, RwLock};

use crate::{Request, Response, Url};

/// A file by its path ("ui/index.html"), or None.
pub type Provider = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

static APP: RwLock<Option<(String, Provider)>> = RwLock::new(None);

/// Serve `https://host/...` from `files` (one host in the program).
pub fn set(host: &str, files: Provider) {
    *APP.write().unwrap_or_else(|e| e.into_inner()) = Some((host.to_ascii_lowercase(), files));
}

/// Is this the embedding program's own site?
pub fn is_app(url: &Url) -> bool {
    url.scheme() == "https"
        && APP.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(h, _)| url.host_str() == Some(h.as_str()))
}

fn unescape(path: &str) -> Option<String> {
    let b = path.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' {
            let hex = path.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(crate) fn request(r: &Request) -> Option<Result<Response, String>> {
    let app = |u: &Url| APP.read().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(h, _)| u.scheme() == "https" && u.host_str() == Some(h.as_str())).map(|(_, f)| f.clone());
    let files = app(&r.url)?;
    // Other sites have no business in here.
    if r.referrer.as_ref().is_some_and(|p| !is_app(p)) {
        return Some(Err("access to the program's files is not allowed from this page".into()));
    }
    let mut path = unescape(r.url.path())?.trim_start_matches('/').to_owned();
    if path.is_empty() || path.ends_with('/') {
        path.push_str("index.html");
    }
    let Some(body) = files(&path) else {
        return Some(Ok(Response { url: r.url.clone(), status: 404, content_type: "text/plain;charset=utf-8".into(), body: format!("no such file: {path}").into_bytes(), shared: true, ..Response::default() }));
    };
    let ext = path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    let content_type = match ext.as_str() {
        "js" | "mjs" => "text/javascript;charset=utf-8",
        "json" => "application/json;charset=utf-8",
        "html" | "htm" => "text/html;charset=utf-8",
        "css" => "text/css;charset=utf-8",
        "txt" | "md" => "text/plain;charset=utf-8",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        e => crate::type_of_extension(e),
    };
    Some(Ok(Response { url: r.url.clone(), status: 200, content_type: content_type.into(), body, shared: true, ..Response::default() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_its_own_pages() {
        set("app.test", Arc::new(|p| (p == "ui/a b.css").then(|| b"x{}".to_vec()).or_else(|| (p == "index.html").then(|| b"hi".to_vec()))));
        let get = |u: &str, from: Option<&str>| {
            let mut r = Request { url: Url::parse(u).unwrap(), method: "GET".into(), headers: vec![], body: None, dest: crate::Dest::Style, referrer: None, mode: crate::Mode::NoCors, credentials: crate::Credentials::Include };
            r.referrer = from.map(|f| Url::parse(f).unwrap());
            crate::request(&r)
        };
        let css = get("https://app.test/ui/a%20b.css", Some("https://app.test/")).unwrap();
        assert_eq!((css.status, css.mime().as_str(), css.body.as_slice()), (200, "text/css", b"x{}".as_slice()));
        assert_eq!(get("https://app.test/", None).unwrap().body, b"hi");
        assert_eq!(get("https://app.test/none.js", None).unwrap().status, 404);
        assert!(get("https://app.test/", Some("https://elsewhere.test/")).is_err());
        assert!(!is_app(&Url::parse("http://app.test/").unwrap()));
    }
}
