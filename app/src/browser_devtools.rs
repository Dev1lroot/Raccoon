// SPDX-License-Identifier: AGPL-3.0-or-later
//! The developer tools panel (F12), docked under the page like Firefox's:
//! Code (the live DOM as a tree), Console (messages and a JavaScript
//! prompt) and Requests (what the page loaded). Drawn natively, so opening
//! it costs no extra document or script engine; the data comes from the
//! tab's content thread (`crate::devtools`).

use std::collections::{HashMap, HashSet};

use raccoon_engine::font::{FaceId, FaceStyle};
use raccoon_engine::{Color, Rect};
use winit::keyboard::{Key, NamedKey};

use super::{theme, Browser, TextField};
use crate::content::{Cmd, Update};
use crate::devtools::{is_void, shorten, ConsoleEntry, ConsoleLevel, DomKind, DomLine, NetEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Code,
    Console,
    Requests,
}

impl Tool {
    const ALL: [Tool; 3] = [Tool::Code, Tool::Console, Tool::Requests];
    fn name(self) -> &'static str {
        match self {
            Tool::Code => "Code",
            Tool::Console => "Console",
            Tool::Requests => "Requests",
        }
    }
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum DevHit {
    Tool(Tool),
    Close,
    Clear,
    Refresh,
    Node(i64),
    Request(usize),
    Input,
    Resize,
}

pub(super) struct DevPanel {
    /// The tab the panel is attached to (follows the active tab).
    tab: u64,
    tool: Tool,
    /// Panel height in CSS pixels.
    height: f32,
    console: Vec<ConsoleEntry>,
    net: Vec<NetEntry>,
    /// Inspector: loaded children by parent id (-1: the document).
    dom: HashMap<i64, Vec<DomLine>>,
    expanded: HashSet<i64>,
    /// The selected node, and whether to scroll to it at the next draw.
    selected: Option<i64>,
    reveal: bool,
    scroll: [f32; 3],
    /// The console keeps showing the newest messages.
    follow: bool,
    pub(super) input: TextField,
    history: Vec<String>,
    hist_pos: usize,
    hits: Vec<(Rect, DevHit)>,
    mono: FaceId,
    open_req: HashSet<usize>,
    /// Dragging the top edge: offset of the pointer from it.
    pub(super) resizing: Option<f32>,
    /// Height of the current tool's rows at the last draw (device px).
    body_content: f32,
    body_h: f32,
}

/// Colours of the panel (Firefox's devtools palette).
struct Pal {
    tag: Color,
    attr: Color,
    value: Color,
    comment: Color,
    err_bg: Color,
    err_fg: Color,
    warn_bg: Color,
    warn_fg: Color,
    sep: Color,
}

fn pal() -> Pal {
    if theme::is_dark() {
        Pal {
            tag: Color::rgb(0xff, 0x7d, 0xe9),
            attr: Color::rgb(0xb9, 0x8e, 0xff),
            value: Color::rgb(0x75, 0xba, 0xff),
            comment: Color::rgb(0x86, 0xde, 0x74),
            err_bg: Color::rgb(0x4b, 0x2f, 0x36),
            err_fg: Color::rgb(0xff, 0xb3, 0xd2),
            warn_bg: Color::rgb(0x42, 0x38, 0x1f),
            warn_fg: Color::rgb(0xfc, 0xe1, 0x9f),
            sep: Color::rgba(0xfb, 0xfb, 0xfe, 0x1c),
        }
    } else {
        Pal {
            tag: Color::rgb(0xc5, 0x00, 0x42),
            attr: Color::rgb(0x7c, 0x3a, 0xed),
            value: Color::rgb(0x00, 0x61, 0xe0),
            comment: Color::rgb(0x05, 0x8b, 0x00),
            err_bg: Color::rgb(0xfd, 0xf2, 0xf5),
            err_fg: Color::rgb(0xa4, 0x00, 0x0f),
            warn_bg: Color::rgb(0xff, 0xfb, 0xd6),
            warn_fg: Color::rgb(0x71, 0x51, 0x00),
            sep: Color::rgba(0x1f, 0x23, 0x30, 0x14),
        }
    }
}

/// One drawn row: coloured runs, an indent and what clicking it does.
struct Row {
    indent: f32,
    runs: Vec<(String, Color)>,
    bg: Option<Color>,
    hit: Option<DevHit>,
    /// A disclosure triangle: Some(open).
    toggle: Option<bool>,
    /// A thin separator above the row.
    sep: bool,
}

/// Wraps `s` into pieces of at most `cols` characters.
fn wrap(s: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(8);
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars.chunks(cols).map(|c| c.iter().collect()).collect()
}

fn size_text(n: usize) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1 << 20) as f64)
    } else if n >= 1024 {
        format!("{:.1} kB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

impl Browser {
    /// F12: open or close the developer tools.
    pub(super) fn toggle_devtools(&mut self, tool: Option<Tool>) {
        if let Some(p) = &mut self.devtools {
            match tool {
                // Ctrl+Shift+K on an open panel switches to the console.
                Some(t) if t != p.tool => {
                    p.tool = t;
                    self.request_redraw();
                    return;
                }
                _ => {}
            }
            let tab = p.tab;
            self.devtools = None;
            if let Some(i) = self.tab_by_id(tab) {
                self.tabs[i].content.send(Cmd::DevAttach(false));
            }
        } else {
            let mono = self.fonts.resolve(&["monospace".to_string()], FaceStyle::new(false, false));
            self.devtools = Some(DevPanel {
                tab: 0,
                tool: tool.unwrap_or(Tool::Console),
                height: 300.0,
                console: Vec::new(),
                net: Vec::new(),
                dom: HashMap::new(),
                expanded: HashSet::new(),
                selected: None,
                reveal: false,
                scroll: [0.0; 3],
                follow: true,
                input: TextField::default(),
                history: Vec::new(),
                hist_pos: 0,
                hits: Vec::new(),
                mono,
                open_req: HashSet::new(),
                resizing: None,
                body_content: 0.0,
                body_h: 0.0,
            });
            if tool.map_or(true, |t| t == Tool::Console) {
                if let Some(p) = &mut self.devtools {
                    p.input.focused = true;
                }
                self.address.focused = false;
            }
            self.devtools_follow();
        }
        self.send_viewport();
        self.request_redraw();
    }

    /// "Inspect" in the context menu: the Code tool, opened at `node` of the
    /// active tab.
    pub(super) fn inspect(&mut self, node: i64) {
        match &mut self.devtools {
            Some(p) => p.tool = Tool::Code,
            None => self.toggle_devtools(Some(Tool::Code)),
        }
        self.devtools_follow();
        if let Some(t) = self.tabs.get(self.active) {
            t.content.send(Cmd::DevReveal(node));
        }
        self.request_redraw();
    }

    /// Attaches the panel to the active tab if it shows another one.
    pub(super) fn devtools_follow(&mut self) {
        let Some(active) = self.tabs.get(self.active) else { return };
        let (id, page) = (active.id, !active.is_settings());
        let Some(p) = &mut self.devtools else { return };
        if p.tab == id {
            return;
        }
        let old = p.tab;
        p.tab = id;
        p.console.clear();
        p.net.clear();
        p.dom.clear();
        p.expanded.clear();
        p.selected = None;
        p.open_req.clear();
        p.scroll = [0.0; 3];
        p.follow = true;
        if let Some(i) = self.tab_by_id(old) {
            self.tabs[i].content.send(Cmd::DevAttach(false));
        }
        if page {
            if let Some(i) = self.tab_by_id(id) {
                self.tabs[i].content.send(Cmd::DevAttach(true));
                self.tabs[i].content.send(Cmd::DevDom(-1));
            }
        }
    }

    /// The panel's rectangle in device pixels.
    pub(super) fn devtools_rect(&self) -> Option<Rect> {
        let p = self.devtools.as_ref()?;
        if self.page_fullscreen {
            return None;
        }
        let bars = self.bars();
        let (w, h) = (self.size.0 as f32, bars.bottom);
        let max = (h - bars.top - self.s(80.0)).max(self.s(60.0));
        let ph = (p.height * self.scale).clamp(self.s(90.0).min(max), max);
        Some(Rect::new(0.0, h - ph, w, ph))
    }

    /// Updates from the tab's content thread for the panel.
    pub(super) fn devtools_update(&mut self, tab: u64, u: Update) {
        let Some(p) = &mut self.devtools else { return };
        if p.tab != tab {
            return;
        }
        let mut want: Vec<i64> = Vec::new();
        match u {
            Update::DevReset => {
                p.console.clear();
                p.net.clear();
                p.dom.clear();
                p.expanded.clear();
                p.selected = None;
                p.open_req.clear();
                p.scroll = [0.0; 3];
                p.follow = true;
                want.push(-1);
            }
            Update::DevConsole(mut v) => {
                p.console.append(&mut v);
                let n = p.console.len();
                if n > crate::devtools::MAX_ENTRIES {
                    p.console.drain(..n - crate::devtools::MAX_ENTRIES);
                }
            }
            Update::DevNet(mut v) => {
                p.net.append(&mut v);
                let n = p.net.len();
                if n > crate::devtools::MAX_ENTRIES {
                    p.net.drain(..n - crate::devtools::MAX_ENTRIES);
                    p.open_req.clear();
                }
            }
            Update::DevDom { parent, children } => {
                // <html> and <body> start open, as in Firefox.
                for c in &children {
                    if c.kind == DomKind::Element && matches!(c.name.as_str(), "html" | "body") && c.has_children && !p.dom.contains_key(&c.id) {
                        p.expanded.insert(c.id);
                        want.push(c.id);
                    }
                }
                p.dom.insert(parent, children);
            }
            Update::DevReveal { path, node } => {
                p.expanded.extend(path.into_iter().filter(|&n| n >= 0));
                p.selected = Some(node);
                p.reveal = true;
            }
            _ => {}
        }
        if let Some(i) = self.tab_by_id(tab) {
            for id in want {
                self.tabs[i].content.send(Cmd::DevDom(id));
            }
        }
        self.request_redraw();
    }

    fn dev_rows(&mut self, p: &DevPanel, cols: usize) -> Vec<Row> {
        let pal = pal();
        let text = theme::TEXT();
        let muted = theme::MUTED();
        let mut rows = Vec::new();
        match p.tool {
            Tool::Code => {
                fn walk(p: &DevPanel, parent: i64, depth: usize, pal: &Pal, text: Color, muted: Color, rows: &mut Vec<Row>) {
                    let Some(children) = p.dom.get(&parent) else {
                        if parent >= 0 {
                            rows.push(Row { indent: depth as f32, runs: vec![("…".into(), muted)], bg: None, hit: None, toggle: None, sep: false });
                        }
                        return;
                    };
                    for c in children {
                        let open = p.expanded.contains(&c.id);
                        let mut runs: Vec<(String, Color)> = Vec::new();
                        match c.kind {
                            DomKind::Element => {
                                runs.push((format!("<{}", c.name), pal.tag));
                                for (k, v) in &c.attrs {
                                    runs.push((format!(" {k}"), pal.attr));
                                    if !v.is_empty() {
                                        runs.push(("=".into(), text));
                                        runs.push((format!("\"{v}\""), pal.value));
                                    }
                                }
                                runs.push((">".into(), pal.tag));
                                if let Some(t) = &c.inline_text {
                                    runs.push((t.clone(), text));
                                    runs.push((format!("</{}>", c.name), pal.tag));
                                } else if c.has_children && !open {
                                    runs.push(("…".into(), muted));
                                    runs.push((format!("</{}>", c.name), pal.tag));
                                } else if !c.has_children && !is_void(&c.name) {
                                    runs.push((format!("</{}>", c.name), pal.tag));
                                }
                            }
                            DomKind::Text => runs.push((c.name.clone(), text)),
                            DomKind::Comment => runs.push((format!("<!--{}-->", c.name), pal.comment)),
                            DomKind::Doctype => runs.push((format!("<!DOCTYPE {}>", c.name), muted)),
                            DomKind::ShadowRoot => runs.push(("#shadow-root (open)".into(), muted)),
                        }
                        let toggle = c.has_children.then_some(open);
                        rows.push(Row { indent: depth as f32, runs, bg: (p.selected == Some(c.id)).then(theme::SELECTION), hit: Some(DevHit::Node(c.id)), toggle, sep: false });
                        if c.has_children && open {
                            walk(p, c.id, depth + 1, pal, text, muted, rows);
                            if c.kind == DomKind::Element {
                                rows.push(Row { indent: depth as f32, runs: vec![(format!("</{}>", c.name), pal.tag)], bg: None, hit: None, toggle: None, sep: false });
                            }
                        }
                    }
                }
                walk(p, -1, 0, &pal, text, muted, &mut rows);
                if rows.is_empty() {
                    rows.push(Row { indent: 0.0, runs: vec![("No document.".into(), muted)], bg: None, hit: None, toggle: None, sep: false });
                }
            }
            Tool::Console => {
                for e in &p.console {
                    let (bg, fg, prefix) = match e.level {
                        ConsoleLevel::Error => (Some(pal.err_bg), pal.err_fg, ""),
                        ConsoleLevel::Warn => (Some(pal.warn_bg), pal.warn_fg, ""),
                        ConsoleLevel::Input => (None, text, "› "),
                        ConsoleLevel::Result => (None, muted, "← "),
                        ConsoleLevel::Log => (None, text, ""),
                    };
                    let mut first = true;
                    let mut count = 0;
                    'lines: for line in e.text.split('\n') {
                        for piece in wrap(line, cols.saturating_sub(2)) {
                            if count >= 60 {
                                rows.push(Row { indent: 0.0, runs: vec![("…".into(), muted)], bg, hit: None, toggle: None, sep: false });
                                break 'lines;
                            }
                            let lead = if first { prefix } else if prefix.is_empty() { "" } else { "  " };
                            let mut runs = Vec::new();
                            if !lead.is_empty() {
                                runs.push((lead.to_string(), if e.level == ConsoleLevel::Input { theme::ACCENT() } else { muted }));
                            }
                            runs.push((piece, fg));
                            rows.push(Row { indent: 0.0, runs, bg, hit: None, toggle: None, sep: first });
                            first = false;
                            count += 1;
                        }
                    }
                }
            }
            Tool::Requests => {
                for (i, r) in p.net.iter().enumerate() {
                    let failed = r.status == 0 || r.status >= 400;
                    let fg = if failed { pal.err_fg } else { text };
                    let status = if r.status == 0 { "—".to_string() } else { r.status.to_string() };
                    let (name, host) = match url::Url::parse(&r.url) {
                        Ok(u) => {
                            let seg = u.path_segments().and_then(|s| s.filter(|x| !x.is_empty()).last().map(|s| s.to_owned())).unwrap_or_else(|| "/".into());
                            let q = u.query().map(|q| format!("?{q}")).unwrap_or_default();
                            (format!("{seg}{q}"), u.host_str().unwrap_or("").to_owned())
                        }
                        Err(_) => (r.url.clone(), String::new()),
                    };
                    let size = if r.status == 0 { String::new() } else { size_text(r.size) };
                    // Fixed columns in characters: status 5, method 7, type 11,
                    // then file and domain, size 10, time 8 at the right.
                    let tail = 19;
                    let flex = cols.saturating_sub(5 + 7 + 12 + tail).max(10);
                    let file_w = flex * 3 / 5;
                    let host_w = flex - file_w;
                    let pad = |s: &str, w: usize| {
                        let s = shorten(s, w.saturating_sub(2).max(1));
                        let n = s.chars().count();
                        format!("{s}{}", " ".repeat(w.saturating_sub(n)))
                    };
                    let runs = vec![
                        (pad(&status, 5), if failed { pal.err_fg } else { pal.comment }),
                        (pad(&r.method, 7), fg),
                        (pad(r.kind, 12), muted),
                        (pad(&name, file_w), fg),
                        (pad(&host, host_w), muted),
                        (format!("{:>9} ", size), muted),
                        (format!("{:>6} ms", r.ms), muted),
                    ];
                    let open = p.open_req.contains(&i);
                    rows.push(Row { indent: 0.0, runs, bg: failed.then_some(pal.err_bg), hit: Some(DevHit::Request(i)), toggle: Some(open), sep: true });
                    if open {
                        let mut detail = vec![format!("URL: {}", r.url)];
                        if !r.mime.is_empty() {
                            detail.push(format!("Type: {}", r.mime));
                        }
                        if r.status != 0 {
                            detail.push(format!("Status: {} · {} · {} ms", r.status, size_text(r.size), r.ms));
                        }
                        if let Some(e) = &r.error {
                            detail.push(format!("Error: {e}"));
                        }
                        for d in detail {
                            for piece in wrap(&d, cols.saturating_sub(4)) {
                                rows.push(Row { indent: 1.0, runs: vec![(piece, if d.starts_with("Error") { pal.err_fg } else { muted })], bg: None, hit: None, toggle: None, sep: false });
                            }
                        }
                    }
                }
                if rows.is_empty() {
                    rows.push(Row { indent: 0.0, runs: vec![("No requests yet. Reload the page to see everything it loads.".into(), muted)], bg: None, hit: None, toggle: None, sep: false });
                }
            }
        }
        rows
    }

    pub(super) fn draw_devtools(&mut self) {
        self.devtools_follow();
        let Some(r) = self.devtools_rect() else { return };
        let Some(mut p) = self.devtools.take() else { return };
        p.hits.clear();
        let s = self.scale;
        let sc = |v: f32| v * s;
        let face = self.ui_face;
        let ui = 12.5 * s;
        let mono = p.mono;
        let msize = (12.0 * s).round();
        let pal = pal();

        self.scene.push_clip_rect(r);
        self.scene.rect(r, theme::TOOLBAR(), 0.0);
        self.scene.rect(Rect::new(r.x, r.y, r.w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
        p.hits.push((Rect::new(r.x, r.y - sc(3.0), r.w, sc(6.0)), DevHit::Resize));

        // Toolbar: the tools on the left, actions on the right.
        let bar_h = sc(30.0);
        let m = self.fonts.line_metrics(face, ui);
        let base = (r.y + (bar_h + m.ascent - m.descent) / 2.0).round();
        let mut x = r.x + sc(8.0);
        for t in Tool::ALL {
            let w = self.text_width(face, ui, t.name()) + sc(20.0);
            let tr = Rect::new(x, r.y, w, bar_h);
            let on = t == p.tool;
            if on {
                self.scene.rect(Rect::new(tr.x, tr.bottom() - sc(2.0), tr.w, sc(2.0)), theme::ACCENT(), 0.0);
            }
            self.scene.text(&mut self.fonts, face, ui, tr.x + sc(10.0), base, if on { theme::TEXT() } else { theme::MUTED() }, t.name());
            p.hits.push((tr, DevHit::Tool(t)));
            x += w;
        }
        let close = Rect::new(r.right() - sc(32.0), r.y + sc(3.0), sc(26.0), bar_h - sc(6.0));
        self.icon(close, "×", theme::MUTED(), 16.0 * s);
        p.hits.push((close, DevHit::Close));
        let mut rx = close.x - sc(6.0);
        let action = match p.tool {
            Tool::Code => ("Refresh", DevHit::Refresh),
            Tool::Console | Tool::Requests => ("Clear", DevHit::Clear),
        };
        let aw = self.text_width(face, ui, action.0) + sc(16.0);
        let ar = Rect::new(rx - aw, r.y + sc(4.0), aw, bar_h - sc(8.0));
        self.scene.rect(ar, theme::HOVER(), sc(4.0));
        self.scene.text(&mut self.fonts, face, ui, ar.x + sc(8.0), base, theme::TEXT(), action.0);
        p.hits.push((ar, action.1));
        rx = ar.x - sc(12.0);
        // Summary next to the action.
        let summary = match p.tool {
            Tool::Requests if !p.net.is_empty() => {
                let total: usize = p.net.iter().map(|n| n.size).sum();
                let failed = p.net.iter().filter(|n| n.status == 0 || n.status >= 400).count();
                let mut s = format!("{} requests · {}", p.net.len(), size_text(total));
                if failed > 0 {
                    s.push_str(&format!(" · {failed} failed"));
                }
                s
            }
            Tool::Console if !p.console.is_empty() => {
                let errs = p.console.iter().filter(|e| e.level == ConsoleLevel::Error).count();
                let warns = p.console.iter().filter(|e| e.level == ConsoleLevel::Warn).count();
                format!("{errs} errors · {warns} warnings")
            }
            _ => String::new(),
        };
        if !summary.is_empty() {
            let sw = self.text_width(face, ui, &summary);
            if rx - sw > x + sc(12.0) {
                self.scene.text(&mut self.fonts, face, ui, rx - sw, base, theme::MUTED(), &summary);
            }
        }
        self.scene.rect(Rect::new(r.x, r.y + bar_h, r.w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);

        // Body.
        let input_h = if p.tool == Tool::Console { sc(28.0) } else { 0.0 };
        let body = Rect::new(r.x, r.y + bar_h + sc(1.0), r.w, (r.h - bar_h - sc(1.0) - input_h).max(0.0));
        let tab_page = self.tabs.get(self.active).map_or(false, |t| !t.is_settings());
        let rh = (msize * 1.5).round();
        let cw = self.text_width(mono, msize, "M").max(1.0);
        let pad_l = sc(8.0);
        let cols = ((body.w - pad_l - sc(18.0)) / cw).floor().max(10.0) as usize;
        let mut rows = if tab_page { self.dev_rows(&p, cols) } else { Vec::new() };
        if !tab_page {
            rows.push(Row { indent: 0.0, runs: vec![("Developer tools are not available for browser pages.".into(), theme::MUTED())], bg: None, hit: None, toggle: None, sep: false });
        }
        let ti = p.tool.index();
        let content_h = rows.len() as f32 * rh + sc(6.0);
        p.body_content = content_h;
        p.body_h = body.h;
        let max_scroll = (content_h - body.h).max(0.0);
        if p.tool == Tool::Console && p.follow {
            p.scroll[ti] = max_scroll;
        }
        if p.tool == Tool::Code && p.reveal {
            // In the middle, to show what is around it.
            if let Some(i) = p.selected.and_then(|n| rows.iter().position(|r| r.hit == Some(DevHit::Node(n)))) {
                p.scroll[ti] = i as f32 * rh - (body.h - rh) / 2.0;
                p.reveal = false;
            }
        }
        p.scroll[ti] = p.scroll[ti].clamp(0.0, max_scroll);
        let scroll = p.scroll[ti];
        self.scene.push_clip_rect(body);
        let mm = self.fonts.line_metrics(mono, msize);
        let first = (scroll / rh).floor().max(0.0) as usize;
        let visible = (body.h / rh).ceil() as usize + 1;
        let indent_w = sc(14.0);
        for (i, row) in rows.iter().enumerate().skip(first).take(visible) {
            let y = body.y + sc(3.0) + i as f32 * rh - scroll;
            let rr = Rect::new(body.x, y, body.w, rh);
            if let Some(bg) = row.bg {
                self.scene.rect(rr, bg, 0.0);
            }
            if row.sep && i > 0 {
                self.scene.rect(Rect::new(body.x, y, body.w, sc(1.0).max(1.0)), pal.sep, 0.0);
            }
            let b = (y + (rh + mm.ascent - mm.descent) / 2.0).round();
            let mut x = body.x + pad_l + row.indent * indent_w;
            if let Some(open) = row.toggle {
                // A small disclosure triangle, drawn as bars (no font needed).
                let tcol = theme::MUTED();
                let cx = x + sc(5.0);
                let cy = y + rh / 2.0;
                for k in 0..5 {
                    let kf = k as f32 * sc(1.0);
                    if open {
                        let half = sc(4.0) - kf;
                        self.scene.rect(Rect::new(cx - half, cy - sc(2.0) + kf, half * 2.0, sc(1.0)), tcol, 0.0);
                    } else {
                        let half = sc(4.0) - kf;
                        self.scene.rect(Rect::new(cx - sc(2.0) + kf, cy - half, sc(1.0), half * 2.0), tcol, 0.0);
                    }
                }
                x += sc(14.0);
            } else if p.tool == Tool::Code {
                x += sc(14.0);
            }
            // Only the characters that fit are shaped.
            let mut room = (((body.right() - x) / cw).ceil().max(0.0)) as usize + 1;
            for (t, c) in &row.runs {
                if room == 0 {
                    break;
                }
                let piece: String = t.chars().take(room).collect();
                room = room.saturating_sub(piece.chars().count());
                let adv = self.scene.text(&mut self.fonts, mono, msize, x, b, *c, &piece);
                x += adv;
            }
            if let Some(h) = row.hit {
                p.hits.push((Rect::new(rr.x, rr.y.max(body.y), rr.w, (rr.bottom().min(body.bottom()) - rr.y.max(body.y)).max(0.0)), h));
            }
        }
        // Scrollbar.
        if max_scroll > 0.0 {
            let th = (body.h * body.h / content_h).max(sc(20.0));
            let ty = body.y + (body.h - th) * (scroll / max_scroll);
            self.scene.rect(Rect::new(body.right() - sc(8.0), ty, sc(5.0), th), theme::SCROLL_THUMB(), sc(2.5));
        }
        self.scene.pop_clip_rect();

        // Console prompt.
        if p.tool == Tool::Console {
            let ir = Rect::new(r.x, body.bottom(), r.w, input_h);
            self.scene.rect(Rect::new(ir.x, ir.y, ir.w, sc(1.0).max(1.0)), theme::BORDER(), 0.0);
            let b = (ir.y + (ir.h + mm.ascent - mm.descent) / 2.0).round();
            self.scene.text(&mut self.fonts, mono, msize, ir.x + pad_l, b, theme::ACCENT(), "»");
            let fx = ir.x + pad_l + sc(16.0);
            let inner = Rect::new(fx, ir.y, (ir.right() - fx - sc(8.0)).max(0.0), ir.h);
            self.scene.push_clip_rect(inner);
            let focused = p.input.focused;
            let text = p.input.text.clone();
            if text.is_empty() && !focused {
                self.scene.text(&mut self.fonts, mono, msize, fx, b, theme::MUTED(), "Run JavaScript in this page");
            } else {
                let caret_rel = self.text_width(mono, msize, &text[..p.input.byte_at(p.input.caret)]);
                let shift = (caret_rel - inner.w + sc(4.0)).max(0.0);
                let tx = fx - shift;
                if focused && p.input.all_selected && !text.is_empty() {
                    let tw = self.text_width(mono, msize, &text);
                    self.scene.rect(Rect::new(tx, b - mm.ascent, tw, mm.ascent + mm.descent), theme::SELECTION(), sc(2.0));
                }
                self.scene.text(&mut self.fonts, mono, msize, tx, b, theme::TEXT(), &text);
                if focused && !p.input.all_selected {
                    self.scene.rect(Rect::new((tx + caret_rel).round(), b - mm.ascent, sc(1.5).max(1.0), mm.ascent + mm.descent), theme::TEXT(), 0.0);
                }
            }
            self.scene.pop_clip_rect();
            p.hits.push((ir, DevHit::Input));
        }
        self.scene.pop_clip_rect();
        self.devtools = Some(p);
    }

    /// What the pointer is over in the panel.
    pub(super) fn devtools_hit_at(&self, x: f32, y: f32) -> Option<DevHit> {
        let p = self.devtools.as_ref()?;
        // Later entries are drawn on top; the resize edge wins.
        p.hits.iter().find(|(r, h)| *h == DevHit::Resize && r.contains(x, y)).or_else(|| p.hits.iter().rev().find(|(r, _)| r.contains(x, y))).map(|(_, h)| *h)
    }

    /// A press in the panel (left button).
    pub(super) fn devtools_press(&mut self, x: f32, y: f32) {
        let hit = self.devtools_hit_at(x, y);
        let tab = self.devtools.as_ref().map(|p| p.tab);
        let Some(p) = &mut self.devtools else { return };
        p.input.focused = hit == Some(DevHit::Input);
        if p.input.focused {
            self.address.focused = false;
        }
        let send = |b: &Browser, c: Cmd| {
            if let Some(i) = tab.and_then(|t| b.tab_by_id(t)) {
                b.tabs[i].content.send(c);
            }
        };
        match hit {
            Some(DevHit::Tool(t)) => {
                p.tool = t;
                if t == Tool::Console {
                    p.input.focused = true;
                }
            }
            Some(DevHit::Close) => {
                self.toggle_devtools(None);
                return;
            }
            Some(DevHit::Clear) => match p.tool {
                Tool::Console => {
                    p.console.clear();
                    p.follow = true;
                }
                Tool::Requests => {
                    p.net.clear();
                    p.open_req.clear();
                }
                Tool::Code => {}
            },
            Some(DevHit::Refresh) => {
                p.dom.clear();
                send(self, Cmd::DevDom(-1));
                let open: Vec<i64> = self.devtools.as_ref().map(|p| p.expanded.iter().copied().collect()).unwrap_or_default();
                for id in open {
                    send(self, Cmd::DevDom(id));
                }
            }
            Some(DevHit::Node(id)) => {
                p.selected = Some(id);
                let opens = p.dom.values().flatten().any(|c| c.id == id && c.has_children);
                if opens && !p.expanded.remove(&id) {
                    p.expanded.insert(id);
                    if !p.dom.contains_key(&id) {
                        send(self, Cmd::DevDom(id));
                    }
                }
            }
            Some(DevHit::Request(i)) => {
                if !p.open_req.remove(&i) {
                    p.open_req.insert(i);
                }
            }
            Some(DevHit::Resize) => {
                let top = self.devtools_rect().map_or(y, |r| r.y);
                if let Some(p) = &mut self.devtools {
                    p.resizing = Some(y - top);
                }
            }
            Some(DevHit::Input) | None => {}
        }
        self.request_redraw();
    }

    /// Dragging the panel's top edge.
    pub(super) fn devtools_drag(&mut self, y: f32) -> bool {
        let scale = self.scale;
        let h = self.bars().bottom;
        let Some(p) = &mut self.devtools else { return false };
        let Some(off) = p.resizing else { return false };
        p.height = ((h - (y - off)) / scale).max(90.0);
        self.send_viewport();
        self.request_redraw();
        true
    }

    /// Mouse wheel over the panel.
    pub(super) fn devtools_scroll(&mut self, dy: f32) {
        let s = self.scale;
        let Some(p) = &mut self.devtools else { return };
        let i = p.tool.index();
        let max = (p.body_content - p.body_h).max(0.0);
        p.scroll[i] = (p.scroll[i] + dy * s).clamp(0.0, max);
        if p.tool == Tool::Console {
            p.follow = p.scroll[i] >= max - 1.0;
        }
        self.request_redraw();
    }

    /// Keys while the console prompt has focus. Returns false for keys the
    /// browser should handle itself.
    pub(super) fn devtools_key(&mut self, key: &Key, text: Option<&str>, ctrl: bool) -> bool {
        let pasted = if ctrl && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("v")) { self.paste() } else { None };
        let Some(p) = &mut self.devtools else { return false };
        if !p.input.focused {
            return false;
        }
        let f = &mut p.input;
        match key {
            Key::Named(NamedKey::Enter) => {
                let code = f.text.trim().to_owned();
                if !code.is_empty() {
                    if p.history.last() != Some(&code) {
                        p.history.push(code.clone());
                        if p.history.len() > 100 {
                            p.history.remove(0);
                        }
                    }
                    p.hist_pos = p.history.len();
                    p.input.set("");
                    p.follow = true;
                    let tab = p.tab;
                    if let Some(i) = self.tab_by_id(tab) {
                        self.tabs[i].content.send(Cmd::DevEval(code));
                    }
                }
            }
            Key::Named(NamedKey::Escape) => f.focused = false,
            Key::Named(NamedKey::Backspace) => f.backspace(),
            Key::Named(NamedKey::Delete) => f.delete(),
            Key::Named(NamedKey::ArrowLeft) => {
                f.all_selected = false;
                f.caret = f.caret.saturating_sub(1);
            }
            Key::Named(NamedKey::ArrowRight) => {
                f.all_selected = false;
                f.caret = (f.caret + 1).min(f.len());
            }
            Key::Named(NamedKey::Home) => {
                f.all_selected = false;
                f.caret = 0;
            }
            Key::Named(NamedKey::End) => {
                f.all_selected = false;
                f.caret = f.len();
            }
            Key::Named(NamedKey::ArrowUp) => {
                if p.hist_pos > 0 {
                    p.hist_pos -= 1;
                    let h = p.history[p.hist_pos].clone();
                    p.input.set(&h);
                }
            }
            Key::Named(NamedKey::ArrowDown) => {
                if p.hist_pos + 1 < p.history.len() {
                    p.hist_pos += 1;
                    let h = p.history[p.hist_pos].clone();
                    p.input.set(&h);
                } else {
                    p.hist_pos = p.history.len();
                    p.input.set("");
                }
            }
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "a" => f.all_selected = true,
                "v" => {
                    if let Some(t) = pasted {
                        f.insert(&t.replace('\n', " "));
                    }
                }
                "c" | "x" => {
                    let t = f.text.clone();
                    if c.eq_ignore_ascii_case("x") {
                        f.set("");
                    }
                    self.copy(&t);
                }
                // Other shortcuts (Ctrl+L, Ctrl+T, ...) are the browser's.
                _ => return false,
            },
            Key::Named(NamedKey::Tab) => {}
            _ => {
                if let Some(t) = text {
                    if !t.chars().all(|c| c.is_control()) {
                        f.insert(t);
                    }
                } else if let Key::Character(c) = key {
                    f.insert(c);
                } else if let Key::Named(NamedKey::Space) = key {
                    f.insert(" ");
                } else {
                    return false;
                }
            }
        }
        self.request_redraw();
        true
    }
}
