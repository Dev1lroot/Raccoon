// SPDX-License-Identifier: AGPL-3.0-or-later
//! A document's Content-Security-Policy: where it comes from, what it means
//! for styles, and telling the page and its server of violations.

use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use raccoon_net::csp::{Element, Kind, Pass, Reporter};
use raccoon_net::privacy;

/// Most violations told of per document.
const MAX_TOLD: u32 = 100;
/// Most reports sent to servers per document.
const MAX_SENT: u32 = 20;

/// Run `f`, whose requests are for `el`.
pub(super) fn under<R>(el: &Element, f: impl FnOnce() -> R) -> R {
    let before = csp::current();
    if let Some(p) = &before {
        csp::enter(Some(Pass { el: el.clone(), ..p.clone() }));
    }
    let r = f();
    csp::enter(before);
    r
}

impl Doc {
    pub(super) fn csp_element(&self, n: NodeId, parser: bool) -> Element {
        let own = |a: &str| self.page.doc.element(n).and_then(|e| e.attr(a)).unwrap_or("").to_owned();
        Element { nonce: own("nonce"), integrity: own("integrity"), parser, node: n.0 as usize }
    }

    /// May the `style=` element `n` was given count?
    pub(super) fn judge_style(&mut self, n: NodeId) {
        if self.page.doc.own_styles.is_none() {
            return;
        }
        let Some(text) = self.attribute(n, "style") else { return };
        let ok = self.csp.allows_inline(Kind::StyleAttr, &Element { node: n.0 as usize, ..Default::default() }, &text);
        if let Some(o) = &mut self.page.doc.own_styles {
            if ok { o.insert(n) } else { o.remove(&n) };
        }
    }

    /// The same for all elements in `root`.
    pub(super) fn judge_styles(&mut self, root: NodeId) {
        if self.page.doc.own_styles.is_some() {
            for n in self.page.doc.descendants(root) {
                self.judge_style(n);
            }
        }
    }
}

impl Content {
    /// The policies for the document in `page`, put to work for its styles
    /// and for the requests of this thread. `resp`: what it came with.
    pub(super) fn make_csp(&mut self, page: &mut Page, resp: Option<&raccoon_net::Response>) -> Arc<Csp> {
        let (tx, nav, told) = (Mutex::new(self.inbox.clone()), self.nav, AtomicU32::new(0));
        let report: Reporter = Arc::new(move |v| {
            if told.fetch_add(1, Ordering::Relaxed) < MAX_TOLD {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(Cmd::Csp { nav, violation: Box::new(v) });
            }
        });
        let all = |name: &str| resp.iter().flat_map(|r| &r.headers).filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        let local = std::mem::take(&mut self.srcdoc) || matches!(page.url.scheme(), "data" | "blob");
        let outer = self.place.parent.filter(|_| local && resp.is_some()).and_then(frames::csp);
        let mut made = match outer {
            Some(o) => o.inherit(report),
            None => Csp::new(&page.url, &all("content-security-policy"), &all("content-security-policy-report-only"), report),
        };
        self.report_groups = all("reporting-endpoints").iter().flat_map(|v| v.split(',')).filter_map(|e| {
            let (name, url) = e.split_once('=')?;
            Some((name.trim().to_owned(), page.url.join(url.split(';').next()?.trim().trim_matches('"')).ok()?))
        }).collect();
        self.reports_sent = 0;
        if resp.is_some() {
            for n in page.doc.elements_by_tag("meta") {
                let in_head = page.doc.node(n).parent.is_some_and(|p| page.doc.tag_name(p) == Some("head"));
                let Some(e) = page.doc.element(n).filter(|_| in_head) else { continue };
                if e.attr("http-equiv").is_some_and(|h| h.trim().eq_ignore_ascii_case("content-security-policy")) {
                    made.add_meta(e.attr("content").unwrap_or(""), n.0 as usize);
                }
            }
        }
        let made = Arc::new(made);
        frames::set_csp(self.place.window, made.clone());
        csp::enter((!made.is_empty()).then(|| Pass { csp: made.clone(), el: Default::default(), kind: None }));
        if made.is_empty() {
            return made;
        }
        if page.base != page.url && !made.allows_url(Kind::Base, &page.base, &page.base, &Default::default()) {
            page.base = page.url.clone();
        }
        if made.limits_style_attributes() {
            let mut own = HashSet::new();
            for n in page.doc.descendants(NodeId::ROOT) {
                if let Some(text) = page.doc.element(n).and_then(|e| e.attr("style")) {
                    if made.allows_inline(Kind::StyleAttr, &Element { node: n.0 as usize, ..Default::default() }, text) {
                        own.insert(n);
                    }
                }
            }
            page.doc.own_styles = Some(own);
        }
        let gate = made.clone();
        page.style_gate = Some(Arc::new(move |n, e, text| {
            let el = Element { nonce: e.attr("nonce").unwrap_or("").to_owned(), node: n.0 as usize, ..Default::default() };
            gate.allows_inline(Kind::Style, &el, text)
        }));
        page.rescan_stylesheets();
        made
    }

    /// Tell the console, the page and, if the policy asks, its server.
    pub(super) fn csp_violated(&mut self, v: Violation) {
        let Some(doc) = self.doc.clone() else { return };
        let (page, referrer) = {
            let d = doc.borrow();
            let mut u = d.page.url.clone();
            u.set_fragment(None);
            (u, d.referrer.as_ref().map(|r| r.to_string()).unwrap_or_default())
        };
        let what = if v.report_only { "would block" } else { "blocked" };
        let text = format!("Content-Security-Policy {what} {} ({}): {}", v.blocked, v.effective, v.policy);
        if js_log_enabled() {
            eprintln!("raccoon[csp]: {text}");
        }
        self.dev_log.borrow_mut().push(crate::devtools::ConsoleEntry::new(crate::devtools::ConsoleLevel::Error, text));
        let disposition = if v.report_only { "report" } else { "enforce" };
        let event = serde_json::json!({
            "documentURI": page.as_str(), "referrer": referrer, "blockedURI": v.blocked, "violatedDirective": v.effective, "effectiveDirective": v.effective,
            "originalPolicy": v.policy, "sample": v.sample, "disposition": disposition, "statusCode": 200,
        });
        self.tasks.push_back(Task::Csp(event.to_string()));

        // A report says what the reader does and has: not from Strict on.
        if !matches!(page.scheme(), "http" | "https") || privacy::level() >= privacy::Level::Strict {
            return;
        }
        let group = self.report_groups.iter().find(|(n, _)| *n == v.report_to).map(|(_, u)| u.clone());
        let (to, kind, body) = match group {
            Some(u) => (vec![u], "application/reports+json", serde_json::json!([{
                "type": "csp-violation", "age": 0, "url": page.as_str(), "user_agent": raccoon_net::user_agent(),
                "body": {
                    "documentURL": page.as_str(), "referrer": referrer, "blockedURL": v.blocked, "effectiveDirective": v.effective,
                    "originalPolicy": v.policy, "sample": v.sample, "disposition": disposition, "statusCode": 200,
                },
            }])),
            None => (v.report_uri.iter().filter_map(|u| page.join(u).ok()).collect(), "application/csp-report", serde_json::json!({ "csp-report": {
                "document-uri": page.as_str(), "referrer": referrer, "blocked-uri": v.blocked, "violated-directive": v.effective, "effective-directive": v.effective,
                "original-policy": v.policy, "script-sample": v.sample, "disposition": disposition, "status-code": 200,
            } })),
        };
        for url in to.into_iter().filter(|u| matches!(u.scheme(), "http" | "https")) {
            if self.reports_sent >= MAX_SENT {
                return;
            }
            self.reports_sent += 1;
            let req = raccoon_net::Request {
                url,
                method: "POST".into(),
                headers: vec![("Content-Type".into(), kind.into())],
                body: Some(body.to_string().into_bytes()),
                dest: raccoon_net::Dest::Empty,
                referrer: Some(page.clone()),
                // These types need no preflight here: pages cannot choose them.
                mode: raccoon_net::Mode::NoCors,
                credentials: raccoon_net::Credentials::SameOrigin,
            };
            let watch = raccoon_net::watcher();
            let _ = std::thread::Builder::new().name("raccoon-report".into()).stack_size(256 << 10).spawn(move || {
                raccoon_net::watch(watch);
                let _ = raccoon_net::request(&req);
            });
        }
    }
}
