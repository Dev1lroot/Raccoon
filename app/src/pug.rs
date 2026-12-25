// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pages written as Pug templates. The engine compiles them; this reads the
//! files they include and runs their code, in a JavaScript runtime of its
//! own that has no access to the page, the network or the disk.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use raccoon_engine::pug::{compile, Error, Output, RUNTIME};
use raccoon_net::{Credentials, Dest, Mode, Request, Response, Url};
use rquickjs::{CatchResultExt, CaughtError, Context, Runtime};

/// Template code may take this long.
const TIME: Duration = Duration::from_secs(3);
/// All files of a page together.
const MAX_SOURCE: usize = 16 << 20;

#[derive(Debug, PartialEq, Clone, Copy)]
enum Is {
    Page,
    /// The server gave no real type. Shown, but without the page's own
    /// scripts: it may be a file that a visitor uploaded.
    Untyped,
    No,
}

fn is_pug(r: &Response) -> Is {
    let path = r.url.path().to_ascii_lowercase();
    let named = path.ends_with(".pug") || path.ends_with(".jade");
    let header = |n: &str| r.headers.iter().find(|h| h.0 == n).map_or("", |h| h.1.trim()).to_ascii_lowercase();
    if header("content-disposition").starts_with("attachment") {
        return Is::No;
    }
    match r.mime().as_str() {
        "text/x-pug" | "text/pug" | "application/x-pug" | "application/pug" | "text/x-jade" | "text/jade" => Is::Page,
        "" | "application/octet-stream" if named && header("x-content-type-options") != "nosniff" => Is::Untyped,
        _ => Is::No,
    }
}

/// Turn a response that is a Pug template into HTML; others stay as they are.
pub fn render(r: Response, scripts: bool) -> Response {
    let is = is_pug(&r);
    if is == Is::No {
        return r;
    }
    let started = r.url.clone();
    let mut size = r.body.len();
    let mut load = |from: &str, path: &str| include(&started, from, path, &mut size);
    let html = compile(r.url.as_str(), &r.text(), &mut load).and_then(|o| match o {
        Output::Html(h) => Ok(h),
        Output::Script(_) if !scripts => {
            Err(Error { file: String::new(), line: 0, message: "This page is a template with code, and JavaScript is turned off in Settings.".into() })
        }
        Output::Script(js) => run(&js),
    });
    let (html, failed) = match html {
        Ok(h) => (h, false),
        Err(e) => (error_page(&e, r.url.as_str()), true),
    };
    Response { content_type: "text/html;charset=utf-8".into(), body: html.into_bytes(), inert: failed || is == Is::Untyped, ..r }
}

fn error_page(e: &Error, url: &str) -> String {
    let place = match e.line {
        0 => String::new(),
        n => format!("{}, line {n}: ", if e.file.is_empty() { url } else { &e.file }),
    };
    raccoon_net::error_page(url, &format!("{place}{}", e.message))
}

/// Read what `from` includes as `path`. Only files of the page's own origin.
fn include(page: &Url, from: &str, path: &str, size: &mut usize) -> Result<(String, String), String> {
    let base = Url::parse(from).map_err(|e| e.to_string())?;
    let (url, text) = if page.scheme() == "file" {
        let file = local_file(page, &base, path)?;
        let len = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
        if len > MAX_SOURCE as u64 {
            return Err("the file is too large".into());
        }
        let body = std::fs::read(&file).map_err(|e| e.to_string())?;
        *size += body.len();
        (Url::from_file_path(&file).map_err(|_| "bad path")?, raccoon_net::decode_text(&body, ""))
    } else {
        let url = base.join(path).map_err(|e| e.to_string())?;
        if url.origin() != page.origin() || !matches!(url.scheme(), "http" | "https") {
            return Err("it is on another site".into());
        }
        let r = raccoon_net::request(&Request {
            url,
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
            dest: Dest::Empty,
            referrer: Some(page.clone()),
            mode: Mode::SameOrigin,
            credentials: Credentials::SameOrigin,
        })?;
        if r.status >= 400 {
            return Err(format!("the server answered {}", r.status));
        }
        *size += r.body.len();
        (r.url.clone(), r.text())
    };
    if *size > MAX_SOURCE {
        return Err("the page's files are too large".into());
    }
    Ok((url.to_string(), text))
}

/// A page from the disk may have come from anywhere, so it can include
/// templates, but other files only from its own folder.
fn local_file(page: &Url, base: &Url, path: &str) -> Result<PathBuf, String> {
    let dir = |u: &Url| u.to_file_path().ok().and_then(|p| p.parent().map(Path::to_path_buf)).ok_or("bad path");
    let root = dir(page)?;
    let file = match path.strip_prefix('/') {
        Some(p) => root.join(p.trim_start_matches('/')),
        None => dir(base)?.join(path),
    };
    let file = file.canonicalize().map_err(|e| e.to_string())?;
    let template = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pug") || e.eq_ignore_ascii_case("jade"));
    if !template && !file.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
        return Err("it is outside of the page's folder".into());
    }
    if !file.is_file() {
        return Err("it is not a file".into());
    }
    Ok(file)
}

/// Names that a template uses but nobody set are undefined, not an error.
const SCOPE: &str = "new Proxy(Object.create(null), {
  has: (t, k) => typeof k === 'string' && k !== '$$' && k !== 'arguments' && !(k in globalThis),
  get: (t, k) => typeof k === 'string' ? t[k] : undefined,
})";

fn run(code: &str) -> Result<String, Error> {
    let plain = |m: String| Error { file: String::new(), line: 0, message: m };
    let rt = Runtime::new().map_err(|e| plain(e.to_string()))?;
    rt.set_memory_limit(128 << 20);
    // The loader's threads have small stacks.
    rt.set_max_stack_size(512 << 10);
    let end = Instant::now() + TIME;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > end)));
    let ctx = Context::full(&rt).map_err(|e| plain(e.to_string()))?;
    ctx.with(|ctx| {
        let start = format!("globalThis.$$ = {RUNTIME}; globalThis.$$scope = {SCOPE}; globalThis.locals = {{}};");
        ctx.eval::<(), _>(start).map_err(|e| plain(e.to_string()))?;
        // On one line, so that lines in errors are those of `code`.
        let source = format!("(function () {{ with ($$scope) {{ (function () {{ {code}\n}}).call(undefined); }} }})()");
        let mut opts = rquickjs::context::EvalOptions::default();
        opts.strict = false;
        let done = ctx.eval_with_options::<(), _>(source, opts).catch(&ctx);
        let Err(e) = done else {
            return ctx.eval::<String, _>("$$.out").map_err(|e| plain(e.to_string()));
        };
        let mut line = ctx.eval::<usize, _>("$$.line").unwrap_or(0);
        let mut file = ctx.eval::<String, _>("$$.file").unwrap_or_default();
        let message = match e {
            _ if Instant::now() > end => "the template's code took too long".into(),
            CaughtError::Exception(x) => {
                let name = x.get::<_, String>("name").unwrap_or_default();
                if name == "SyntaxError" && line == 0 {
                    (file, line) = place_of(code, x.stack().as_deref().unwrap_or(""));
                }
                format!("{name}: {}", x.message().unwrap_or_default())
            }
            CaughtError::Value(v) => v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "the template's code failed".into()),
            CaughtError::Error(e) => e.to_string(),
        };
        Err(Error { file, line, message })
    })
}

/// The template line for a syntax error, whose stack is "at file:line:column".
fn place_of(code: &str, stack: &str) -> (String, usize) {
    let mut n = stack.lines().next().unwrap_or("").trim_end_matches(')').rsplit(':');
    let (_, at) = (n.next(), n.next().and_then(|l| l.parse::<usize>().ok()).unwrap_or(usize::MAX));
    let (mut file, mut line) = (String::new(), 0);
    for l in code.lines().take(at) {
        let Some((n, rest)) = l.strip_prefix("$$.line = ").and_then(|l| l.split_once(';')) else { continue };
        line = n.parse().unwrap_or(line);
        if let Some(f) = rest.trim().strip_prefix("$$.file = \"").and_then(|f| f.strip_suffix("\";")) {
            file = f.into();
        }
    }
    (file, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, ty: &str, text: &str) -> Response {
        Response { url: Url::parse(url).unwrap(), content_type: ty.into(), body: text.as_bytes().to_vec(), ..Response::default() }
    }

    fn html(text: &str) -> String {
        String::from_utf8(render(page("https://a.test/x", "text/x-pug", text), true).body).unwrap()
    }

    #[test]
    fn which_responses() {
        let r = |u: &str, t: &str| is_pug(&page(u, t, ""));
        assert_eq!(r("https://a.test/x", "text/x-pug; charset=utf-8"), Is::Page);
        assert_eq!(r("https://a.test/x.pug", "application/octet-stream"), Is::Untyped);
        assert_eq!(r("https://a.test/x.pug", "text/plain"), Is::No);
        assert_eq!(r("https://a.test/x.pug", "text/html"), Is::No);
        let mut p = page("https://a.test/x.pug", "", "");
        p.headers = vec![("x-content-type-options".into(), "nosniff".into())];
        assert_eq!(is_pug(&p), Is::No);
    }

    #[test]
    fn code_is_confined() {
        assert_eq!(html("- for (const x of [1, 2])\n  b= x + nothing"), "<b>NaN</b><b>NaN</b>");
        assert_eq!(html("p= typeof fetch + typeof document + typeof require + typeof H + unknown"), "<p>undefinedundefinedundefinedundefinedundefined</p>");
        assert!(html("p a\n- while (true) {}").contains("too long"));
        assert!(html("- let s = 'x'; while (true) s += s").contains("line 1"));
        assert!(html("- function f() { f() }\n- f()").contains("line 2"));
    }

    #[test]
    fn errors_name_the_line() {
        assert!(html("p a\np\n  = missing.name").contains("line 3: TypeError"), "{}", html("p a\np\n  = missing.name"));
        assert!(html("p a\n\np= 1 +").contains("line 3: SyntaxError"), "{}", html("p a\n\np= 1 +"));
        assert!(html("p(a=\n").contains("line "));
        let off = render(page("https://a.test/x", "text/x-pug", "p= 1 + 1"), false);
        assert!(off.inert && off.text().contains("turned off"));
    }

    #[test]
    fn local_includes() {
        let dir = std::env::temp_dir().join(format!("raccoon-pug-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("site/parts")).unwrap();
        let w = |n: &str, t: &str| std::fs::write(dir.join(n), t).unwrap();
        w("secret.txt", "secret");
        w("shared.pug", "i shared");
        w("site/a.txt", "own");
        w("site/parts/p.pug", "include q\ninclude /a.txt");
        w("site/parts/q.pug", "b q");
        let go = |t: &str| {
            let u = Url::from_file_path(dir.join("site/index.pug")).unwrap();
            render(page(u.as_str(), "text/x-pug", t), true).text()
        };
        assert_eq!(go("include parts/p\ninclude ../shared.pug"), "<b>q</b>own<i>shared</i>");
        w("site/parts/m.pug", "mixin m\n  i= 1");
        assert!(go("include parts/m\n+m\np= a.b").contains("index.pug, line 3: TypeError"));
        assert!(go("include ../secret.txt").contains("outside"));
        assert!(go("include parts/../../secret.txt").contains("outside"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn includes_stay_on_the_site() {
        assert!(html("include https://b.test/x.pug").contains("another site"));
        assert!(html("include //b.test/x.pug").contains("another site"));
        assert!(html("include file:///etc/passwd.pug").contains("another site"));
    }
}
