// SPDX-License-Identifier: AGPL-3.0-or-later
//! AdBlock inside a page: hides what the lists name, covers what looks like
//! an advertisement, and lets the user pick what else should go.

use super::*;
use crate::adblock::{self, guess, kind, Judgement, PageFilter};
use raccoon_engine::style::SelectorQuery;
use raccoon_engine::{Color, DisplayItem, Rect};

/// Commands of the picker's bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pick {
    /// At a point at once, or wherever the user clicks.
    Start(Option<(f32, f32)>),
    /// The element around the picked one / the one picked before that.
    Wider,
    Narrower,
    /// It is still there: take what is at that place now as well.
    Still,
    Done,
    Cancel,
}

/// What the picker's bar shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PickState {
    pub label: String,
    /// Something is picked (and hidden).
    pub picked: bool,
    pub wider: bool,
    pub narrower: bool,
}

/// Something the user picked.
struct Picked {
    /// From the element clicked outwards; `at` is the one hidden.
    path: Vec<NodeId>,
    at: usize,
    selector: String,
    hidden: Vec<NodeId>,
}

#[derive(Default)]
struct Picker {
    hover: Option<NodeId>,
    picked: Vec<Picked>,
    /// Where it was clicked, and what was there.
    point: (f32, f32),
    rect: Option<Rect>,
    /// Until when to look whether it comes back.
    until: Option<Instant>,
    tries: u32,
}

/// Steps after the CSS part of a rule: `a:has-text(x):upward(2)`.
enum Step {
    Text(String, Option<regex_lite::Regex>),
    Up(usize),
    UpTo(SelectorQuery),
    /// Selects inside what was found so far; only children for `> a`.
    Inside(SelectorQuery, bool),
}

struct Procedure {
    base: SelectorQuery,
    steps: Vec<Step>,
}

#[derive(Default)]
pub(super) struct Ads {
    filter: Option<PageFilter>,
    procedures: Vec<Procedure>,
    /// Nodes looked at for their classes; and those named anew since.
    scanned: usize,
    renamed: Vec<NodeId>,
    /// Pictures, videos and frames looked at: address and whether their
    /// size was known.
    judged: HashMap<NodeId, (String, bool)>,
    /// Covers taken away by the user.
    shown: HashSet<NodeId>,
    /// Pictures that were not fetched and still need their `load` event.
    faked: Vec<Url>,
    /// Covered pictures that were not fetched.
    unfetched: HashMap<NodeId, Url>,
    /// Players under a cover that the page wants to play.
    held: HashSet<u32>,
    picker: Option<Picker>,
}

const PROCEDURAL: &[&str] = &[":has-text(", ":-abp-contains(", ":upward(", ":nth-ancestor("];
const UNKNOWN: &[&str] = &[
    ":matches-css", ":xpath(", ":min-text-length(", ":watch-attr(", ":others(", ":matches-attr(", ":matches-prop(", ":matches-media(", ":remove-attr(", ":remove-class(", ":-abp-properties(", ":if(", ":if-not(", ":matches-path(", ":shadow(",
];

/// The text up to the bracket that closes the one before it, and the rest.
fn bracketed(s: &str) -> Option<(&str, &str)> {
    let mut depth = 1;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[..i], &s[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn procedure(rule: &str) -> Option<Procedure> {
    let next = |s: &str| PROCEDURAL.iter().filter_map(|p| s.find(p).map(|i| (i, *p))).min();
    let (i, _) = next(rule)?;
    let base = if rule[..i].trim().is_empty() { "*" } else { &rule[..i] };
    // The step is inside `:has(…)` or `:not(…)`: not understood here.
    if base.matches('(').count() != base.matches(')').count() {
        return None;
    }
    let mut p = Procedure { base: SelectorQuery::parse(base)?, steps: Vec::new() };
    let mut rest = &rule[i..];
    while !rest.trim().is_empty() {
        match next(rest) {
            Some((0, op)) => {
                let (arg, after) = bracketed(&rest[op.len()..])?;
                p.steps.push(match op {
                    ":has-text(" | ":-abp-contains(" => {
                        let re = arg.strip_prefix('/').and_then(|a| a.rsplit_once('/'));
                        match re {
                            Some((re, flags)) => Step::Text(String::new(), Some(regex_lite::RegexBuilder::new(re).case_insensitive(flags.contains('i')).build().ok()?)),
                            None => Step::Text(arg.trim_matches('"').to_owned(), None),
                        }
                    }
                    _ => match arg.trim().parse() {
                        Ok(n) => Step::Up(n),
                        Err(_) => Step::UpTo(SelectorQuery::parse(arg)?),
                    },
                });
                rest = after;
            }
            found => {
                let end = found.map_or(rest.len(), |f| f.0);
                let part = rest[..end].trim_start();
                let child = part.strip_prefix('>');
                p.steps.push(Step::Inside(SelectorQuery::parse(child.unwrap_or(part))?, child.is_some()));
                rest = &rest[end..];
            }
        }
    }
    Some(p)
}

impl Doc {
    /// Load the rules for this page. Before its first script and layout.
    pub(super) fn start_filter(&mut self) {
        let around = frames::ancestors(self.frames.place.window);
        if self.frames.place.worker {
            return;
        }
        self.ads.filter = adblock::page_filter(&self.page.url, &around);
        if let Some(f) = self.ads.filter.as_mut() {
            let l = std::mem::take(&mut f.hide);
            self.hide(l);
        }
    }

    pub(super) fn injections(&self) -> Vec<String> {
        self.ads.filter.as_ref().map(|f| f.inject.clone()).unwrap_or_default()
    }

    fn hide(&mut self, rules: Vec<String>) {
        let mut plain = Vec::new();
        let mut css = String::new();
        for r in rules {
            let r = r.replace(":-abp-has(", ":has(");
            let r = r.strip_suffix(":remove()").unwrap_or(&r);
            if UNKNOWN.iter().any(|u| r.contains(u)) {
                continue;
            }
            if let Some((sel, style)) = r.strip_suffix(')').and_then(|r| r.split_once(":style(")) {
                // Nothing that fetches: a list must not be able to do that.
                if !style.contains(['{', '}', '\\']) && !style.to_ascii_lowercase().contains("url") && !PROCEDURAL.iter().any(|p| sel.contains(p)) {
                    css.push_str(&format!("{sel}{{{style}}}\n"));
                }
            } else if PROCEDURAL.iter().any(|p| r.contains(p)) {
                self.ads.procedures.extend(procedure(r));
            } else {
                plain.push(r.to_owned());
            }
        }
        if !plain.is_empty() {
            self.page.veil(&plain);
        }
        if !css.is_empty() {
            self.page.add_user_css(&css);
        }
    }

    /// A class or id changed.
    pub(super) fn ad_renamed(&mut self, n: NodeId) {
        if self.ads.filter.is_some() {
            self.ads.renamed.push(n);
        }
    }

    /// Before a layout: rules for classes and ids that are new in the page.
    pub(super) fn filter_scan(&mut self) {
        let Some(f) = self.ads.filter.as_mut() else { return };
        let mut new: HashSet<String> = HashSet::new();
        let nodes = &self.page.doc.nodes;
        let mut look = |n: NodeId| {
            if let Some(e) = self.page.doc.element(n) {
                for k in e.classes.iter().map(|c| format!(".{c}")).chain(e.id.iter().map(|i| format!("#{i}"))) {
                    if f.is_new(&k) {
                        new.insert(k);
                    }
                }
            }
        };
        (self.ads.scanned..nodes.len()).for_each(|i| look(NodeId(i as u32)));
        std::mem::take(&mut self.ads.renamed).into_iter().for_each(&mut look);
        self.ads.scanned = nodes.len();
        if !new.is_empty() {
            let l = f.selectors_for(new.into_iter().collect());
            if !l.is_empty() {
                self.hide(l);
            }
        }
        self.run_procedures();
    }

    fn run_procedures(&mut self) {
        let mut gone = Vec::new();
        for p in &self.ads.procedures {
            let doc = &self.page.doc;
            let mut found = p.base.query(doc, &self.page.state, NodeId::ROOT, false);
            for s in &p.steps {
                found = match s {
                    Step::Text(t, re) => found
                        .into_iter()
                        .filter(|n| {
                            let text = doc.text_content(*n);
                            re.as_ref().map_or_else(|| text.contains(t.as_str()), |r| r.is_match(&text))
                        })
                        .collect(),
                    Step::Up(k) => found.into_iter().filter_map(|n| (0..*k).try_fold(n, |n, _| doc.node(n).parent)).collect(),
                    Step::UpTo(q) => found
                        .into_iter()
                        .filter_map(|n| std::iter::successors(doc.node(n).parent, |n| doc.node(*n).parent).find(|n| q.matches(doc, &self.page.state, *n)))
                        .collect(),
                    Step::Inside(q, child) => found
                        .into_iter()
                        .flat_map(|n| q.query(doc, &self.page.state, n, false).into_iter().filter(move |c| !child || doc.node(*c).parent == Some(n)))
                        .collect(),
                };
            }
            gone.extend(found.into_iter().filter(|n| !matches!(doc.tag_name(*n), None | Some("html" | "body"))));
        }
        for n in gone {
            self.page.veil_node(n, true);
        }
    }

    // -- Guesses ---------------------------------------------------------

    /// Is `url` from somewhere else than the page? The servers a site has
    /// for its pictures (githubassets.com for github.com) are not.
    fn is_foreign(&self, url: &Url) -> bool {
        let (Some(a), Some(b)) = (self.page.url.host_str(), url.host_str()) else { return false };
        let site = raccoon_net::registrable(a);
        let name = site.split('.').next().unwrap_or("");
        site != raccoon_net::registrable(b) && !(name.len() >= 4 && b.contains(name))
    }

    fn signs(&mut self, n: NodeId, url: &Url, frame: bool) -> guess::Signs {
        let attr = |d: &Doc, n: NodeId, a: &str| d.page.doc.element(n).and_then(|e| e.attr(a)).unwrap_or("").to_owned();
        let mut size = (0.0, 0.0);
        if !self.page.needs_layout() {
            size = self.page.element_rect(n).map_or((0.0, 0.0), |r| (r.w, r.h));
        }
        if size.0 < 2.0 || size.1 < 2.0 {
            let len = |a: &str| attr(self, n, a).trim().trim_end_matches("px").parse::<f32>().unwrap_or(0.0);
            size = (len("width"), len("height"));
        }
        let mut s = guess::Signs { url: url.to_string(), foreign: self.is_foreign(url), size, frame, alt: attr(self, n, "alt") + " " + &attr(self, n, "title"), ..Default::default() };
        if !s.foreign {
            return s;
        }
        s.names = ["class", "id", "name", "aria-label"].iter().map(|a| attr(self, n, a)).filter(|a| !a.is_empty()).collect();
        let area = (size.0 * size.1).max(1.0);
        let mut at = n;
        for level in 0..5 {
            let Some(p) = self.page.doc.node(at).parent.filter(|p| !matches!(self.page.doc.tag_name(*p), None | Some("body" | "html" | "main" | "article"))) else { break };
            if self.page.doc.tag_name(p) == Some("a") && s.link.is_none() {
                if let Some(u) = self.page.base.join(&attr(self, p, "href")).ok().filter(|u| self.is_foreign(u)) {
                    s.link = Some(u.to_string());
                    s.rel = attr(self, p, "rel");
                }
            }
            // What is around it tells something only while it is close.
            if level > 0 && !self.page.needs_layout() && self.page.element_rect(p).is_some_and(|r| r.w * r.h > 3.0 * area) {
                break;
            }
            s.names.extend(["class", "id"].iter().map(|a| attr(self, p, a)).filter(|a| !a.is_empty()));
            if level < 3 {
                for c in self.page.doc.node(p).children.iter().filter(|c| **c != at) {
                    let t = self.page.doc.text_content(*c);
                    let t = t.trim();
                    if !t.is_empty() && t.chars().count() <= 24 {
                        s.labels.push(t.to_owned());
                    }
                }
            }
            at = p;
        }
        s
    }

    fn covers(&self) -> bool {
        self.ads.filter.is_some()
    }

    /// Look at pictures and videos that are new: hide those the lists
    /// block, cover those that look like advertisements.
    pub(super) fn judge_media(&mut self) {
        if !self.covers() || self.ads.picker.is_some() {
            return;
        }
        let mut todo = Vec::new();
        let mut from: HashMap<String, usize> = HashMap::new();
        for n in self.page.doc.elements_by_tag("img") {
            let Some(u) = self.page.img_url(n).filter(|u| matches!(u.scheme(), "http" | "https")) else { continue };
            *from.entry(raccoon_net::registrable(u.host_str().unwrap_or("")).to_owned()).or_default() += 1;
            let known = self.page.element_rect(n).is_some_and(|r| r.w >= 2.0 && r.h >= 2.0);
            if self.ads.judged.get(&n).map_or(true, |(old, k)| old != u.as_str() || known && !k) {
                self.ads.judged.insert(n, (u.to_string(), known));
                todo.push((n, u, true));
            }
        }
        for n in self.page.doc.elements_by_tag("video") {
            let Some(u) = media_src(self, n).filter(|u| matches!(u.scheme(), "http" | "https")) else { continue };
            if self.ads.judged.get(&n).map_or(true, |(old, _)| old != u.as_str()) {
                self.ads.judged.insert(n, (u.to_string(), true));
                todo.push((n, u, false));
            }
        }
        for (n, u, image) in todo {
            if self.ads.shown.contains(&n) {
                continue;
            }
            // The address may be another now.
            self.page.cover(n, false, &mut self.fonts);
            let page = self.page.url.clone();
            if matches!(adblock::judge(&u, Some(&page), if image { kind::IMAGE } else { kind::MEDIA }), Judgement::Blocked { .. }) {
                self.page.veil_node(n, true);
                continue;
            }
            let mut s = self.signs(n, &u, false);
            s.siblings = from.get(raccoon_net::registrable(u.host_str().unwrap_or(""))).copied().unwrap_or(0);
            if !guess::looks_like_ad(&s) {
                continue;
            }
            adblock::log(&u, &format!("cover, {} points", guess::score(&s)));
            self.page.cover(n, true, &mut self.fonts);
            if image && s.size.0 >= 2.0 && s.size.1 >= 2.0 && self.page.image_state(n) == raccoon_engine::page::ImageState::None {
                // Not even fetched; the page is told that it was.
                self.page.mark_image_requested(&u);
                self.page.set_image_size(&u, s.size.0, s.size.1);
                self.ads.faked.push(u.clone());
                self.ads.unfetched.insert(n, u);
            } else if !image {
                if let Some(id) = self.media.for_node(n) {
                    if let Some(p) = self.media.get(id).filter(|p| !p.is_paused()) {
                        p.pause();
                        self.ads.held.insert(id);
                    }
                }
            }
        }
    }

    /// Before a frame is loaded: is it an advertisement? Then it stays
    /// empty, out of sight or under a cover.
    pub(super) fn frame_blocked(&mut self, n: NodeId, url: &Url) -> bool {
        if !self.covers() || self.ads.shown.contains(&n) || !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let page = self.page.url.clone();
        if matches!(adblock::judge(url, Some(&page), kind::FRAME), Judgement::Blocked { .. }) {
            self.page.veil_node(n, true);
            return true;
        }
        let s = self.signs(n, url, true);
        let ad = guess::looks_like_ad(&s);
        if ad {
            adblock::log(url, &format!("cover, {} points", guess::score(&s)));
        }
        self.page.cover(n, ad, &mut self.fonts);
        ad
    }

    /// The page plays a video: not while it is covered.
    pub(super) fn hold_media(&mut self, id: u32) -> bool {
        let held = self.page.covers().iter().any(|n| self.media.for_node(*n) == Some(id));
        if held {
            self.ads.held.insert(id);
        }
        held
    }

    pub(super) fn release_media(&mut self, id: u32) -> bool {
        self.ads.held.remove(&id)
    }

    pub(super) fn is_covered(&self, n: NodeId) -> bool {
        self.page.covers().contains(&n)
    }

    fn cover_at(&self, x: f32, y: f32) -> Option<NodeId> {
        if self.page.covers().is_empty() {
            return None;
        }
        let at = element_at(self, x, y)?;
        std::iter::successors(Some(at), |n| self.page.doc.node(*n).parent).find(|n| self.is_covered(*n))
    }

    /// The user wants to see it after all.
    fn uncover(&mut self, n: NodeId) {
        self.ads.shown.insert(n);
        self.page.cover(n, false, &mut self.fonts);
        if let Some(u) = self.ads.unfetched.remove(&n) {
            self.page.forget_image(&u);
        }
        if let Some(id) = self.media.for_node(n) {
            if self.release_media(id) {
                if let Some(p) = self.media.get(id) {
                    p.play();
                }
            }
        }
        if self.page.doc.tag_name(n) == Some("iframe") {
            self.frames.frames.remove(&n);
            self.frames.dirty = true;
        }
        self.page.layout_changed();
    }

    // -- Picker ----------------------------------------------------------

    fn rect_of(&mut self, n: NodeId) -> Option<Rect> {
        self.ensure_layout();
        let sy = self.scroll_y;
        self.page.element_rect_page(n, sy).filter(|r| r.w > 0.0 && r.h > 0.0)
    }

    /// Anything to see in there: text, pictures, frames?
    fn has_content(&self, n: NodeId) -> bool {
        self.page.doc.descendants(n).into_iter().any(|c| {
            !self.page.veiled(c)
                && match &self.page.doc.node(c).data {
                    NodeData::Text(t) => !t.trim().is_empty() && self.page.doc.node(c).parent.is_some_and(|p| self.page.computed_style(p).is_some_and(|s| !s.visibility_hidden)),
                    NodeData::Element(e) => matches!(e.name.as_str(), "img" | "iframe" | "video" | "canvas" | "svg" | "input" | "button" | "object" | "embed") && self.page.computed_style(c).is_some(),
                    _ => false,
                }
        })
    }

    /// Elements around `n` it makes sense to remove, from `n` outwards.
    fn pick_path(&self, n: NodeId) -> Vec<NodeId> {
        std::iter::successors(Some(n), |n| self.page.doc.node(*n).parent).take_while(|n| !matches!(self.page.doc.tag_name(*n), None | Some("body" | "html"))).filter(|n| self.page.doc.element(*n).is_some()).collect()
    }

    /// How far out to begin: boxes that are there only for this one.
    fn pick_from(&mut self, path: &[NodeId]) -> usize {
        let Some(first) = path.first().and_then(|n| self.rect_of(*n)) else { return 0 };
        let mut at = 0;
        for i in 1..path.len() {
            let Some(r) = self.rect_of(path[i]) else { continue };
            if (r.w - first.w).abs() <= 6.0 && (r.h - first.h).abs() <= 6.0 {
                at = i;
            } else {
                break;
            }
        }
        at
    }

    /// Hide what `path[at]` is, by a selector that finds it again.
    fn pick_hide(&mut self, path: Vec<NodeId>, at: usize) -> Option<Picked> {
        let selector = selector_for(self, *path.get(at)?);
        let hidden = SelectorQuery::parse(&selector)?.query(&self.page.doc, &self.page.state, NodeId::ROOT, false);
        for n in &hidden {
            self.page.veil_node(*n, true);
        }
        Some(Picked { path, at, selector, hidden })
    }

    fn unpick(&mut self, p: &Picked) {
        for n in &p.hidden {
            self.page.veil_node(*n, false);
        }
    }

    /// See whether the place is empty now; if not, take away what is left
    /// of the advertisement there. True if something was.
    fn pick_again(&mut self, forced: bool) -> bool {
        self.ensure_layout();
        let Some(p) = &self.ads.picker else { return false };
        let ((x, y), Some(was), tries) = (p.point, p.rect, p.tries) else { return false };
        let last = p.picked.last().map(|l| (l.path.clone(), l.at));
        if tries >= 12 && !forced {
            return false;
        }
        // A box around it that is empty without it: a frame, its label.
        if let Some((path, at)) = &last {
            if let Some(&up) = path.get(at + 1) {
                let r = self.rect_of(up);
                let empty = r.is_some_and(|r| r.w * r.h > 0.0 && r.h > 4.0) && !self.has_content(up);
                if empty {
                    let old = self.ads.picker.as_mut().unwrap().picked.pop().unwrap();
                    self.unpick(&old);
                    let new = self.pick_hide(path.clone(), at + 1);
                    let p = self.ads.picker.as_mut().unwrap();
                    p.picked.extend(new);
                    p.tries += 1;
                    return true;
                }
            }
        }
        let Some(n) = element_at(self, x, y) else { return false };
        let path = self.pick_path(n);
        let Some(&first) = path.first() else { return false };
        let Some(r) = self.rect_of(first) else { return false };
        let area = |r: &Rect| r.w * r.h;
        let common = {
            let (l, t) = (r.x.max(was.x), r.y.max(was.y));
            let (rr, b) = ((r.x + r.w).min(was.x + was.w), (r.y + r.h).min(was.y + was.h));
            (rr - l).max(0.0) * (b - t).max(0.0)
        };
        // In its place and of its size: another copy or layer of it.
        let same = common > 0.7 * area(&was).max(area(&r));
        // The veil over the page behind it.
        let vp = self.viewport;
        let veil = area(&r) > 0.8 * vp.0 * vp.1 && self.page.computed_style(first).is_some_and(|s| s.is_out_of_flow()) && !self.has_content(first);
        if !(same || veil || forced) {
            return false;
        }
        let at = self.pick_from(&path);
        let new = self.pick_hide(path, at);
        let done = new.is_some();
        let p = self.ads.picker.as_mut().unwrap();
        p.picked.extend(new);
        p.tries += 1;
        done
    }

    /// Rules for what was picked.
    fn pick_rules(&mut self) -> Vec<String> {
        let Some(p) = &self.ads.picker else { return Vec::new() };
        let host = self.page.url.host_str().unwrap_or("").trim_start_matches("www.").to_owned();
        let mut out: Vec<String> = p.picked.iter().map(|p| format!("{host}##{}", p.selector)).collect();
        // Windows over a page often keep it from scrolling.
        let over = p.picked.iter().any(|p| p.hidden.iter().any(|n| self.page.computed_style(*n).is_some_and(|s| s.is_out_of_flow())));
        if over {
            for tag in ["html", "body"] {
                let n = self.page.doc.find_element(tag);
                if n.and_then(|n| self.page.computed_style(n)).is_some_and(|s| s.overflow != raccoon_engine::style::Overflow::Visible) {
                    out.push(format!("{host}##{tag}:style(overflow: auto !important)"));
                }
            }
        }
        out
    }
}

/// Names made by a program are others at the next visit.
fn is_stable(name: &str) -> bool {
    let digits = name.chars().filter(|c| c.is_ascii_digit()).count();
    let changes = name.as_bytes().windows(2).filter(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase() || w[0].is_ascii_digit() != w[1].is_ascii_digit()).count();
    let vowels = name.chars().filter(|c| "aeiouyAEIOUY".contains(*c)).count();
    !name.is_empty() && name.len() < 60 && digits <= 3 && (digits == 0 || changes <= 2) && changes <= 4 && (name.len() < 6 || vowels * 8 >= name.len()) && !name.starts_with("css-") && !name.starts_with("sc-")
}

fn escape(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_alphabetic() || c == '_' || c == '-' && name.len() > 1 || c as u32 >= 0x80 || c.is_ascii_digit() && i > 0 {
            out.push(c);
        } else if c.is_ascii_digit() {
            out.push_str(&format!("\\{:x} ", c as u32));
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

/// A selector for `n` that should also work the next time.
fn selector_for(d: &Doc, n: NodeId) -> String {
    let count = |s: &str| SelectorQuery::parse(s).map_or(usize::MAX, |q| q.query(&d.page.doc, &d.page.state, NodeId::ROOT, false).len());
    let own = |n: NodeId| -> Option<String> {
        let e = d.page.doc.element(n)?;
        if let Some(id) = e.id.as_deref().filter(|i| is_stable(i)) {
            let s = format!("#{}", escape(id));
            if count(&s) == 1 {
                return Some(s);
            }
        }
        let classes: Vec<String> = e.classes.iter().filter(|c| is_stable(c)).map(|c| format!(".{}", escape(c))).collect();
        for c in &classes {
            let s = format!("{}{c}", e.name);
            if count(&s) == 1 {
                return Some(s);
            }
        }
        if classes.len() > 1 {
            let s = format!("{}{}", e.name, classes.concat());
            if count(&s) == 1 {
                return Some(s);
            }
        }
        // Where it comes from or leads to.
        for a in ["src", "href", "data-src", "data-ad", "data-ad-slot", "aria-label", "title", "name"] {
            let Some(v) = e.attr(a).filter(|v| !v.is_empty() && v.len() < 400 && !v.contains(['"', '\\', '\n'])) else { continue };
            let v = match a {
                "src" | "href" | "data-src" => {
                    let Some(u) = d.page.base.join(v).ok().filter(|u| d.is_foreign(u)) else { continue };
                    format!("*=\"{}\"", u.host_str().unwrap_or(""))
                }
                _ => format!("=\"{v}\""),
            };
            let s = format!("{}[{a}{v}]", e.name);
            if count(&s) == 1 {
                return Some(s);
            }
        }
        None
    };
    // From the closest element around it that can be named, by position.
    let mut tail = String::new();
    let mut at = n;
    loop {
        if let Some(s) = own(at) {
            return s + &tail;
        }
        let Some(name) = d.page.doc.tag_name(at) else { break };
        let Some(p) = d.page.doc.node(at).parent else { break };
        if name == "body" {
            return format!("body{tail}");
        }
        let nth = d.page.doc.node(p).children.iter().filter(|c| d.page.doc.tag_name(**c) == Some(name)).position(|c| *c == at).unwrap_or(0) + 1;
        tail = format!(" > {name}:nth-of-type({nth}){tail}");
        at = p;
    }
    tail.trim_start_matches(" > ").to_owned()
}

impl Content {
    /// Input the page is not to see: on covers, and while picking.
    pub(super) fn ad_input(&mut self, c: Cmd) -> Option<Cmd> {
        let Some(doc) = self.doc.clone() else { return Some(c) };
        if doc.borrow().ads.picker.is_some() {
            match c {
                Cmd::PointerMove { x, y } => {
                    let mut d = doc.borrow_mut();
                    d.ensure_layout();
                    let over = if d.ads.picker.as_ref().is_some_and(|p| p.picked.is_empty()) { element_at(&d, x, y) } else { None };
                    let over = over.map(|n| {
                        let path = d.pick_path(n);
                        let i = d.pick_from(&path);
                        path.get(i).copied().unwrap_or(n)
                    });
                    if d.ads.picker.as_ref().is_some_and(|p| p.hover != over) {
                        d.ads.picker.as_mut().unwrap().hover = over;
                        drop(d);
                        self.pick_changed();
                    }
                }
                Cmd::Click { x, y, button: 0, .. } => self.pick_at(x, y),
                Cmd::MouseDown { .. } | Cmd::Click { .. } | Cmd::ContextMenu { .. } | Cmd::PointerLeave => {}
                Cmd::Key { ref key, .. } => match key.as_str() {
                    "Escape" => self.pick(Pick::Cancel),
                    "Enter" => self.pick(Pick::Done),
                    "ArrowUp" => self.pick(Pick::Wider),
                    "ArrowDown" => self.pick(Pick::Narrower),
                    _ => {}
                },
                c => return Some(c),
            }
            return None;
        }
        match c {
            Cmd::MouseDown { x, y, .. } => {
                self.cover_press = doc.borrow().cover_at(x, y);
                self.cover_press.is_none().then_some(c)
            }
            Cmd::Click { button, .. } => match self.cover_press.take() {
                Some(n) => {
                    if button == 0 {
                        doc.borrow_mut().uncover(n);
                        self.need_frame = true;
                    }
                    None
                }
                None => Some(c),
            },
            c => Some(c),
        }
    }

    pub(super) fn pick(&mut self, p: Pick) {
        let Some(doc) = self.doc.clone() else { return };
        match p {
            Pick::Start(at) => {
                doc.borrow_mut().ads.picker = Some(Picker::default());
                self.set_hover(None, None);
                match at {
                    Some((x, y)) => self.pick_at(x, y),
                    None => self.pick_changed(),
                }
                return;
            }
            Pick::Wider | Pick::Narrower => {
                let mut d = doc.borrow_mut();
                let Some(old) = d.ads.picker.as_mut().and_then(|p| p.picked.pop()) else { return };
                let at = if p == Pick::Wider { old.at + 1 } else { old.at.saturating_sub(1) };
                if at >= old.path.len() || at == old.at {
                    d.ads.picker.as_mut().unwrap().picked.push(old);
                    return;
                }
                d.unpick(&old);
                let new = d.pick_hide(old.path, at);
                let p = d.ads.picker.as_mut().unwrap();
                p.picked.extend(new);
                // The user is choosing; nothing by itself any more.
                p.until = None;
            }
            Pick::Still => {
                doc.borrow_mut().pick_again(true);
            }
            Pick::Done => {
                let mut d = doc.borrow_mut();
                let rules = d.pick_rules();
                d.ads.picker = None;
                d.page.set_overlay(Vec::new());
                let own: Vec<String> = rules.iter().filter_map(|r| r.split_once("##")).map(|r| r.1.to_owned()).collect();
                d.hide(own);
                drop(d);
                self.need_frame = true;
                self.send(Update::Picker(None));
                if !rules.is_empty() {
                    self.send(Update::PickerRules(rules));
                }
                return;
            }
            Pick::Cancel => {
                let mut d = doc.borrow_mut();
                if let Some(p) = d.ads.picker.take() {
                    p.picked.iter().for_each(|p| d.unpick(p));
                }
                d.page.set_overlay(Vec::new());
                drop(d);
                self.need_frame = true;
                self.send(Update::Picker(None));
                return;
            }
        }
        self.pick_changed();
    }

    fn pick_at(&mut self, x: f32, y: f32) {
        let Some(doc) = self.doc.clone() else { return };
        {
            let mut d = doc.borrow_mut();
            d.ensure_layout();
            let Some(n) = element_at(&d, x, y) else { return };
            let path = d.pick_path(n);
            let at = d.pick_from(&path);
            let Some(rect) = path.get(at).copied().and_then(|n| d.rect_of(n)) else { return };
            let new = d.pick_hide(path, at);
            if let Some(p) = d.ads.picker.as_mut() {
                p.picked.extend(new);
                (p.point, p.rect, p.hover, p.tries) = ((x, y), Some(rect), None, 0);
                p.until = Some(Instant::now() + Duration::from_secs(4));
            }
            // Until the place is empty.
            while d.pick_again(false) {}
        }
        self.pick_changed();
    }

    /// Some advertisements put themselves back: look again for a while.
    pub(super) fn pick_watch(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let due = doc.borrow().ads.picker.as_ref().is_some_and(|p| !p.picked.is_empty() && p.until.is_some_and(|u| Instant::now() < u));
        if due && doc.borrow_mut().pick_again(false) {
            self.pick_changed();
        }
    }

    /// Mark the element under the pointer and tell the bar.
    fn pick_changed(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let state = {
            let mut d = doc.borrow_mut();
            let Some(p) = &d.ads.picker else { return };
            let (hover, last) = (p.hover, p.picked.last().map(|l| (l.selector.clone(), l.at, l.path.len())));
            let n = p.picked.len();
            let mut items = Vec::new();
            if let Some(r) = hover.and_then(|h| d.rect_of(h)) {
                items.push(DisplayItem::Rect { rect: r, color: Color { a: 70, ..Color::rgb(0xd9, 0x3a, 0x2b) }, radii: [0.0; 4], blur: 0.0 });
                items.push(DisplayItem::Ring { rect: r, color: Color::rgb(0xd9, 0x3a, 0x2b), radii: [0.0; 4], width: 2.0 });
            }
            d.page.set_overlay(items);
            match last {
                Some((s, at, len)) => PickState { label: if n > 1 { format!("{s}  (+{} more)", n - 1) } else { s }, picked: true, wider: at + 1 < len, narrower: at > 0 },
                None => PickState { label: hover.map(|h| selector_for(&d, h)).unwrap_or_default(), ..PickState::default() },
            }
        };
        self.need_frame = true;
        self.send(Update::Picker(Some(state)));
    }

    /// Pictures that were not fetched: the page hears that they came.
    pub(super) fn tell_faked(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let urls = std::mem::take(&mut doc.borrow_mut().ads.faked);
        if urls.is_empty() || self.js.is_none() {
            return;
        }
        let nodes: Vec<f64> = urls.iter().flat_map(|u| doc.borrow().page.img_nodes_for(u)).map(|n| n.0 as f64).collect();
        self.call_js(move |ctx| {
            let f: Function = hook(&ctx, "hookImageDone")?;
            f.call::<_, Value>((nodes, true))?;
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_last() {
        for n in ["ad-banner", "sidebar", "promo_2", "topBanner", "col-md-4", "hero"] {
            assert!(is_stable(n), "{n}");
        }
        for n in ["css-1x2y3z", "sc-bdVaJa", "_3kP9xQ2", "a8f3e21b", "x7Kq9ZtB", "bxkzrtwq"] {
            assert!(!is_stable(n), "{n}");
        }
        assert_eq!(escape("a:b"), "a\\:b");
        assert_eq!(escape("1a"), "\\31 a");
    }

    #[test]
    fn procedures() {
        let p = procedure("div.x:has-text(/^ad/i):upward(2) > span").unwrap();
        assert!(matches!(p.steps[..], [Step::Text(_, Some(_)), Step::Up(2), Step::Inside(_, true)]));
        assert!(procedure("div:not(:has-text(x))").is_none() && procedure("div:upward(.a)").is_some());
    }
}
