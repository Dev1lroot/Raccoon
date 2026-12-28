// SPDX-License-Identifier: AGPL-3.0-or-later
//! `Page`: a loaded document with its stylesheets, ready to lay out and paint.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use url::Url;

use crate::build::Builder;
use crate::css::{self, Cv, MediaEnv, MediaQueryList, Stylesheet, Token};
use crate::dom::{Document, NodeData, NodeId};
use crate::font::FontContext;
use crate::layout::{self, ImageSizes, LayoutBox, LayoutCtx, Rect};
use crate::paint::{self, DisplayList};
use crate::style::{SheetUse, self, BackgroundImage, Cascade, ElementState, Origin, StyleContext, StyleEngine, Styles};

enum SheetSlot {
    Inline(Stylesheet),
    External { url: Url, media: MediaQueryList },
}

/// Image sizes known to the page, keyed by absolute URL.
#[derive(Default)]
pub struct ImageTable {
    sizes: HashMap<String, (f32, f32)>,
}

impl ImageSizes for ImageTable {
    fn image_size(&self, url: &str) -> Option<(f32, f32)> {
        self.sizes.get(url).copied()
    }
}

impl ImageTable {
    fn forget(&mut self, url: &str) {
        self.sizes.remove(url);
    }
}

/// Fetch state of an image element's source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageState {
    /// No source, or not requested (e.g. `display: none`).
    None,
    Pending,
    Loaded,
    Failed,
}

pub struct Page {
    /// Scroll offsets of scroll containers, by element (see `scroll`).
    scroll_offsets: HashMap<NodeId, (f32, f32)>,
    /// Elements inside fixed-position boxes, whose geometry is in
    /// viewport coordinates (filled with `geometry`).
    in_fixed: HashSet<NodeId>,
    /// Elements inside a viewport-sticky box: its sticky parameters.
    in_sticky: HashMap<NodeId, layout::Sticky>,
    /// Scroll containers whose content overflows, from the last layout.
    pub scroll_regions: Vec<crate::scroll::ScrollRegion>,
    pub url: Url,
    pub base: Url,
    /// Laid out for paper (`@media print`); a layout has to follow a change.
    pub print: bool,
    pub doc: Document,
    slots: Vec<SheetSlot>,
    /// Loaded external sheets by URL (`None` = failed).
    sheet_cache: HashMap<String, Option<Stylesheet>>,
    requested_sheets: HashSet<String>,
    /// Web fonts the current styles use: (face description, source URL).
    font_wanted: Vec<(crate::font::WebFont, String)>,
    requested_fonts: HashSet<String>,
    /// Arrived web fonts by URL (None: failed to load or decode).
    font_state: HashMap<String, Option<crate::font::FaceId>>,
    requested_images: HashSet<String>,
    failed_images: HashSet<String>,
    pub images: ImageTable,
    pub state: ElementState,
    cascade: Option<(Cascade, (u32, u32), u64)>,
    /// The page uses a dark colour scheme (see `uses_dark_scheme`).
    used_dark: bool,
    sheet_generation: u64,
    /// Rules of each shadow root, and parsed shadow style sets by content
    /// hash and viewport (identical components share one).
    shadow_cascades: HashMap<NodeId, Arc<Cascade>>,
    shadow_cache: HashMap<(u64, (u32, u32)), Arc<Cascade>>,
    shadow_sig: u64,
    styles: Option<Styles>,
    root: Option<LayoutBox>,
    display_list: Option<DisplayList>,
    selection: Option<crate::selection::Selection>,
    /// Text searched for in the page, and which match is the current one.
    find: Option<(String, usize)>,
    viewport: (f32, f32),
    pub content_height: f32,
    dirty: bool,
    /// Something besides styles changed since the last layout, so the
    /// boxes must be built anew.
    boxes_dirty: bool,
    /// Every element must be restyled at the next layout.
    full_style: bool,
    anims: crate::anim::Animator,
    started: std::time::Instant,
    /// The page's clock set by hand (tests).
    clock: Option<f64>,
    /// An animated box outside the viewport changed: the display list is
    /// out of date there. Holds the scroll position it is right for.
    stale_at: Option<f32>,
    /// Per-node restyle marks (`style::RESTYLE_*`) since the last layout.
    style_marks: Vec<u8>,
    /// Inline `<svg>` elements as `data:` image URLs.
    svg_urls: HashMap<NodeId, String>,
    /// Caption text the media layer shows over `<video>` elements.
    captions: HashMap<NodeId, String>,
    /// Scripting enabled (affects `<noscript>`).
    pub scripting: bool,
    /// Border boxes by node, built lazily after layout for scripts.
    geometry: Option<HashMap<NodeId, Rect>>,
    /// Rules added with `CSSStyleSheet.insertRule` on `<style>` elements.
    pub sheet_extra: HashMap<NodeId, String>,
    /// `document.adoptedStyleSheets`, concatenated.
    pub adopted_css: String,
    /// Set, then call `rescan_stylesheets`.
    pub style_gate: Option<StyleGate>,
    user_css: String,
    user_sheet: Option<Stylesheet>,
    veil: Veil,
    /// Drawn over the page, in its coordinates (the element picker).
    overlay: Vec<paint::DisplayItem>,
}

/// What the user does not want to see. The page is not told.
#[derive(Default)]
struct Veil {
    rules: String,
    cascade: Option<Cascade>,
    /// Selectors for which more than the element itself matters: searched
    /// for in the whole document.
    wide: Vec<style::SelectorQuery>,
    /// Single elements.
    nodes: HashSet<NodeId>,
    /// Elements with a cover painted in their place.
    covers: HashSet<NodeId>,
    /// For the words on them.
    face: Option<crate::font::FaceId>,
}

fn resolve(base: &Url, href: &str) -> Option<Url> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    base.join(href).ok()
}

/// Make the relative URLs of a `style` attribute absolute.
fn absolutize_style(s: &mut Arc<style::ComputedStyle>, base: &Url) {
    let relative = |u: &String| Url::parse(u).is_err();
    let needs = s.background_image.iter().any(|b| matches!(b, BackgroundImage::Url(u) if relative(u))) || s.list_style_image.as_ref().map_or(false, relative);
    if !needs {
        return;
    }
    let m = Arc::make_mut(s);
    let urls = m.background_image.iter_mut().filter_map(|b| if let BackgroundImage::Url(u) = b { Some(u) } else { None });
    for u in urls.chain(m.list_style_image.as_mut()) {
        if relative(u) {
            if let Some(a) = resolve(base, u) {
                *u = a.to_string();
            }
        }
    }
}

type Style = Arc<style::ComputedStyle>;

/// New styles for existing boxes. A box is recognised by the style it has,
/// which it shares with the style table.
#[derive(Default)]
struct Patch {
    /// By the address of the old style: (old, new, found in the tree).
    map: HashMap<usize, (Style, Style, bool)>,
    /// Something changed position.
    moved: bool,
    /// Something changed within the viewport.
    visible: bool,
}

impl Patch {
    fn add(&mut self, old: Style, new: Style) {
        self.map.insert(Arc::as_ptr(&old) as usize, (old, new, false));
    }

    fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Some box was not found.
    fn unseen(&self) -> bool {
        self.map.values().any(|m| !m.2)
    }

    fn apply(&mut self, root: &mut LayoutBox, port: Rect) {
        self.walk(root, port, false, None);
    }

    fn swap(&mut self, s: &mut Style) -> bool {
        match self.map.get_mut(&(Arc::as_ptr(s) as usize)) {
            Some(m) => {
                m.2 = true;
                *s = m.1.clone();
                true
            }
            None => false,
        }
    }

    /// Note whether the changed box `b` is in view.
    fn look(&mut self, b: &LayoutBox, port: Rect, fixed: bool) {
        if !self.visible {
            let mut r = visual_bounds(b);
            if fixed {
                r.y += port.y;
            }
            self.visible = r.x < port.x + port.w && r.right() > port.x && r.y < port.y + port.h && r.bottom() > port.y;
        }
    }

    /// `above`: the old and new style of the nearest changed ancestor.
    fn walk(&mut self, b: &mut LayoutBox, port: Rect, fixed: bool, above: Option<(&Style, &Style)>) {
        let fixed = fixed || b.fixed;
        let old = b.style.clone();
        let hit = self.swap(&mut b.style);
        let new = b.style.clone();
        let pair = if hit { Some((&old, &new)) } else { above };
        // Styles made from an ancestor's follow its inherited properties.
        let follow = |s: &mut Style| {
            if let Some((o, n)) = pair {
                let mut t = (**s).clone();
                t.follow_paint(o, n);
                if t != **s {
                    *s = Arc::new(t);
                }
            }
        };
        if hit {
            self.look(b, port, fixed);
            if old.translate != new.translate {
                let bb = b.border_box();
                let at = |s: &Style| s.translate.map_or((0.0, 0.0), |(x, y)| (x.resolve(bb.w), y.resolve(bb.h)));
                let (p, q) = (at(&old), at(&new));
                b.translate(q.0 - p.0, q.1 - p.1);
                self.moved = true;
                self.look(b, port, fixed);
            }
        } else if b.node.is_none() {
            follow(&mut b.style);
        }
        let mut in_lines = false;
        if let Some(ifc) = &mut b.ifc {
            for s in ifc.spans.iter_mut().map(|s| &mut s.style).chain(ifc.text_styles.iter_mut().map(|t| &mut t.style)) {
                if self.swap(s) {
                    in_lines = true;
                } else {
                    follow(s);
                }
            }
        }
        if in_lines {
            self.look(b, port, fixed);
        }
        for c in &mut b.children {
            self.walk(c, port, fixed, pair);
        }
    }
}

/// Everything a box and its descendants may paint, roughly.
fn visual_bounds(b: &LayoutBox) -> Rect {
    fn walk(b: &LayoutBox, r: &mut Rect) {
        let s = &b.style;
        let mut m = s.box_shadow.iter().map(|s| s.x.abs().max(s.y.abs()) + s.blur + s.spread.max(0.0)).fold(8.0, f32::max);
        if let Some(f) = &s.filter {
            m += f.iter().map(|f| match f {
                style::Filter::Blur(r) => r * 3.0,
                style::Filter::DropShadow(_, x, y, r) => x.abs().max(y.abs()) + r * 3.0,
                _ => 0.0,
            }).sum::<f32>();
        }
        let mut own = b.border_box();
        if b.style.overflow == style::Overflow::Visible {
            for c in &b.children {
                walk(c, &mut own);
            }
        }
        // Turned or enlarged about any origin.
        let k = s.scale().map_or(1.0, |(x, y)| x.abs().max(y.abs()));
        if k > 1.0 || s.rotation() != 0.0 || s.transform_skew != (0.0, 0.0) {
            m += own.w.max(own.h) * k.max(1.0);
        }
        *r = r.union(&Rect::new(own.x - m, own.y - m, own.w + 2.0 * m, own.h + 2.0 * m));
    }
    let bb = b.border_box();
    let mut r = Rect::new(bb.x, bb.y, 0.0, 0.0);
    walk(b, &mut r);
    r
}

/// Rewrite relative `url()` references in a stylesheet to absolute URLs.
fn absolutize(sheet: &mut Stylesheet, base: &Url) {
    fn walk(v: &mut [Cv], base: &Url) {
        for c in v.iter_mut() {
            match c {
                Cv::T(Token::Url(u)) => {
                    if let Some(abs) = resolve(base, u) {
                        *u = abs.to_string();
                    }
                }
                Cv::Func(name, args) if name == "url" => {
                    for a in args.iter_mut() {
                        if let Cv::T(Token::Str(s)) = a {
                            if let Some(abs) = resolve(base, s) {
                                *s = abs.to_string();
                            }
                        }
                    }
                }
                Cv::Func(_, args) | Cv::Block(_, args) => walk(args, base),
                _ => {}
            }
        }
    }
    for r in &mut sheet.rules {
        for d in &mut r.declarations {
            walk(&mut d.value, base);
        }
    }
    for k in &mut sheet.keyframes {
        for (_, decls) in Arc::make_mut(&mut k.frames) {
            for d in decls {
                walk(&mut d.value, base);
            }
        }
    }
    for f in &mut sheet.font_faces {
        for u in &mut f.src {
            if let Some(abs) = resolve(base, u) {
                *u = abs.to_string();
            }
        }
    }
    for i in &mut sheet.imports {
        if let Some(abs) = resolve(base, &i.url) {
            i.url = abs.to_string();
        }
    }
}

/// Collect `<style>` and `<link rel=stylesheet>` in document order.
/// True if `n` is inside a `<noscript>` element.
fn in_noscript(doc: &Document, n: NodeId) -> bool {
    let mut p = doc.node(n).parent;
    while let Some(x) = p {
        if doc.tag_name(x) == Some("noscript") {
            return true;
        }
        p = doc.node(x).parent;
    }
    false
}

/// Says whether a `<style>` with this text may be used.
pub type StyleGate = std::sync::Arc<dyn Fn(NodeId, &crate::dom::ElementData, &str) -> bool + Send + Sync>;

fn scan_sheets(doc: &Document, base: &Url, gate: Option<&StyleGate>, scripting: bool, extra: &HashMap<NodeId, String>, adopted: &str) -> Vec<SheetSlot> {
        let mut slots = Vec::new();
        for n in doc.descendants(NodeId::ROOT) {
            let Some(e) = doc.element(n) else { continue };
            // With scripting on, <noscript> content is inert text.
            if scripting && matches!(e.name.as_str(), "style" | "link") && in_noscript(doc, n) {
                continue;
            }
            match e.name.as_str() {
                "style" => {
                    let media = e.attr("media").map(|m| css::parse_media_query_list(&css::parse_component_values(m)));
                    let mut text = doc.text_content(n);
                    if gate.is_some_and(|g| !g(n, e, &text)) {
                        continue;
                    }
                    if let Some(x) = extra.get(&n) {
                        text.push('\n');
                        text.push_str(x);
                    }
                    let mut sheet = css::parse_stylesheet(&text);
                    absolutize(&mut sheet, base);
                    if let Some(m) = media {
                        for r in &mut sheet.rules {
                            r.media.insert(0, m.clone());
                        }
                    }
                    slots.push(SheetSlot::Inline(sheet));
                }
                "link" => {
                    let rel = e.attr("rel").unwrap_or("").to_ascii_lowercase();
                    let rels: Vec<&str> = rel.split_ascii_whitespace().collect();
                    if rels.contains(&"stylesheet") && !rels.contains(&"alternate") {
                        if let Some(url) = e.attr("href").and_then(|h| resolve(base, h)) {
                            let media = e
                                .attr("media")
                                .map(|m| css::parse_media_query_list(&css::parse_component_values(m)))
                                .unwrap_or_default();
                            slots.push(SheetSlot::External { url, media });
                        }
                    }
                }
                _ => {}
            }
        }
        if !adopted.is_empty() {
            let mut sheet = css::parse_stylesheet(adopted);
            absolutize(&mut sheet, base);
            slots.push(SheetSlot::Inline(sheet));
        }
        slots
}

/// A `<script>` element as found in the document.
#[derive(Debug, Clone)]
pub struct ScriptElement {
    pub node: NodeId,
    pub src: Option<Url>,
    pub text: String,
    pub module: bool,
    pub is_async: bool,
    pub defer: bool,
}

impl Page {
    pub fn new(url: Url, html: &str) -> Page {
        let doc = crate::html::parse(html);
        let mut base = url.clone();
        if let Some(b) = doc.find_element("base") {
            if let Some(h) = doc.element(b).and_then(|e| e.attr("href")) {
                if let Some(u) = resolve(&url, h) {
                    base = u;
                }
            }
        }
        let slots = scan_sheets(&doc, &base, None, false, &HashMap::new(), "");
        Page {
            url,
            base,
            doc,
            slots,
            sheet_cache: HashMap::new(),
            requested_sheets: HashSet::new(),
            font_wanted: Vec::new(),
            requested_fonts: HashSet::new(),
            font_state: HashMap::new(),
            requested_images: HashSet::new(),
            failed_images: HashSet::new(),
            images: ImageTable::default(),
            state: ElementState::default(),
            cascade: None,
            sheet_generation: 0,
            used_dark: false,
            shadow_cascades: HashMap::new(),
            shadow_cache: HashMap::new(),
            shadow_sig: 0,
            styles: None,
            root: None,
            display_list: None,
            selection: None,
            find: None,
            viewport: (0.0, 0.0),
            content_height: 0.0,
            dirty: true,
            full_style: true,
            boxes_dirty: true,
            anims: Default::default(),
            started: std::time::Instant::now(),
            clock: None,
            stale_at: None,
            style_marks: Vec::new(),
            svg_urls: HashMap::new(),
            captions: HashMap::new(),
            scripting: false,
            print: false,
            geometry: None,
            scroll_offsets: HashMap::new(),
            in_fixed: HashSet::new(),
            in_sticky: HashMap::new(),
            scroll_regions: Vec::new(),
            sheet_extra: HashMap::new(),
            adopted_css: String::new(),
            style_gate: None,
            user_css: String::new(),
            user_sheet: None,
            veil: Veil::default(),
            overlay: Vec::new(),
        }
    }

    pub fn title(&self) -> Option<String> {
        self.doc.title()
    }

    /// External stylesheets that still need fetching (each URL returned once).
    pub fn take_stylesheet_requests(&mut self) -> Vec<Url> {
        let mut out = Vec::new();
        let mut want: Vec<Url> = Vec::new();
        for s in &self.slots {
            match s {
                SheetSlot::External { url, .. } => want.push(url.clone()),
                SheetSlot::Inline(sheet) => want.extend(sheet.imports.iter().filter_map(|i| Url::parse(&i.url).ok())),
            }
        }
        // @imports of loaded sheets.
        for sheet in self.sheet_cache.values().flatten() {
            for i in &sheet.imports {
                if let Ok(url) = Url::parse(&i.url) {
                    want.push(url);
                }
            }
        }
        for u in want {
            if self.requested_sheets.insert(u.to_string()) {
                out.push(u);
            }
        }
        out
    }

    /// Work out which @font-face sources the computed styles use: for each
    /// (family, bold, italic) in use whose family has @font-face rules,
    /// the best matching rule's first source.
    fn update_font_wants(&mut self, styles: &style::Styles, env: &MediaEnv) {
        let faces: Vec<css::FontFaceRule> = self
            .author_sheets(env)
            .into_iter()
            .filter(|u| !u.names_only)
            .flat_map(|u| u.sheet.font_faces.iter())
            .filter(|f| f.media.iter().all(|m| m.matches(env)))
            .cloned()
            .collect();
        self.font_wanted.clear();
        if faces.is_empty() {
            return;
        }
        let families: HashSet<&str> = faces.iter().map(|f| f.family.as_str()).collect();
        let mut used: HashSet<(String, i32, bool)> = HashSet::new();
        let mut seen: HashSet<*const style::ComputedStyle> = HashSet::new();
        // Characters outside ASCII on the page: a part of a family split
        // by `unicode-range` is only fetched if something needs it.
        let mut chars: HashSet<char> = HashSet::new();
        for s in styles.nodes.iter().flatten().chain(styles.before.values()).chain(styles.after.values()).chain(styles.placeholder.values()) {
            // Many nodes share family lists; skip repeats cheaply.
            if !seen.insert(Arc::as_ptr(s)) {
                continue;
            }
            for c in s.content.iter().flatten() {
                if let style::ContentItem::Text(t) = c {
                    chars.extend(t.chars().filter(|c| !c.is_ascii()));
                }
            }
            if let Some(f) = s.font_family.iter().map(|f| f.to_ascii_lowercase()).find(|f| families.contains(f.as_str())) {
                used.insert((f, s.font_weight as i32, s.font_italic));
            }
        }
        if faces.iter().any(|f| !f.ranges.is_empty()) {
            for n in &self.doc.nodes {
                if let crate::dom::NodeData::Text(t) = &n.data {
                    if !t.is_ascii() {
                        chars.extend(t.chars().filter(|c| !c.is_ascii()));
                    }
                }
            }
        }
        let needed = |r: &[(u32, u32)]| crate::font::in_ranges(r, 'a') || r.iter().any(|&(lo, hi)| lo <= 0x7E && hi >= 0x21) || chars.iter().any(|c| crate::font::in_ranges(r, *c));
        let mut out: Vec<(crate::font::WebFont, String)> = Vec::new();
        for (fam, want, italic) in used {
            let dist = |f: &css::FontFaceRule| {
                let (lo, hi) = (f.weight.0.min(f.weight.1) as i32, f.weight.0.max(f.weight.1) as i32);
                let off = want.clamp(lo, hi) - want;
                ((f.italic != italic) as i32) * 10_000 + off.abs() * 2 + (off > 0) as i32
            };
            let Some(best) = faces.iter().filter(|f| f.family == fam).map(|f| dist(f)).min() else { continue };
            for rule in faces.iter().filter(|f| f.family == fam && dist(f) == best && needed(&f.ranges)) {
                let Some(url) = rule.src.first() else { continue };
                let weight = (rule.weight.0.min(rule.weight.1), rule.weight.0.max(rule.weight.1));
                let wf = crate::font::WebFont { family: fam.clone(), weight, italic: rule.italic, ranges: rule.ranges.clone(), face: 0 };
                if !out.iter().any(|(w, u)| u == url && *w == wf) {
                    out.push((wf, url.clone()));
                }
            }
        }
        // Regular faces first, so a capped budget goes to body text.
        out.sort_by_key(|(w, u)| (w.italic, !crate::font::in_ranges(&w.ranges, 'a'), (400.clamp(w.weight.0 as i32, w.weight.1 as i32) - 400).abs(), u.clone()));
        self.font_wanted = out;
    }

    /// Faces for the font context: those that have arrived, and those on
    /// their way or failed, so that no other weight takes their place.
    /// Files over the page's budget are left out: there it should.
    fn loaded_web_fonts(&self) -> Vec<crate::font::WebFont> {
        self.font_wanted
            .iter()
            .filter_map(|(w, u)| match self.font_state.get(u) {
                Some(Some(face)) => Some(crate::font::WebFont { face: *face, ..w.clone() }),
                _ if self.requested_fonts.contains(u) => Some(crate::font::WebFont { face: crate::font::NO_FACE, ..w.clone() }),
                _ => None,
            })
            .collect()
    }

    /// Web font URLs to fetch (each returned once), keeping the page
    /// within `max` distinct font files.
    pub fn take_font_requests(&mut self, max: usize) -> Vec<Url> {
        let mut out = Vec::new();
        for (_, u) in &self.font_wanted {
            if self.requested_fonts.contains(u) || self.requested_fonts.len() >= max {
                continue;
            }
            if let Ok(url) = Url::parse(u) {
                self.requested_fonts.insert(u.clone());
                out.push(url);
            }
        }
        out
    }

    /// A requested web font arrived (registered as `face`) or failed.
    pub fn add_font(&mut self, url: &Url, face: Option<crate::font::FaceId>) {
        self.font_state.insert(url.to_string(), face);
        if face.is_some() {
            // The styles stay the same, but every text is measured anew.
            self.layout_changed();
        }
    }

    /// Provide the body of an external stylesheet (or `None` if it failed).
    /// Whether the stylesheet at `url` has arrived: `Some(true)` loaded,
    /// `Some(false)` failed, `None` not yet.
    pub fn sheet_state(&self, url: &str) -> Option<bool> {
        self.sheet_cache.get(url).map(|s| s.is_some())
    }

    pub fn add_stylesheet(&mut self, url: &Url, text: Option<&str>) {
        let sheet = text.map(|t| {
            let mut s = css::parse_stylesheet(t);
            absolutize(&mut s, url);
            s
        });
        self.sheet_cache.insert(url.to_string(), sheet);
        self.sheet_generation += 1;
        self.cascade = None;
        self.dirty = true;
    }

    pub fn stylesheets_pending(&self) -> bool {
        self.requested_sheets.iter().any(|u| !self.sheet_cache.contains_key(u))
    }

    /// Image URLs referenced by the page that have not been requested yet.
    pub fn take_image_requests(&mut self) -> Vec<Url> {
        let mut urls: Vec<String> = Vec::new();
        for n in self.doc.descendants(NodeId::ROOT) {
            let Some(e) = self.doc.element(n) else { continue };
            if e.name == "video" && e.attr(crate::build::MEDIA_FRAME_ATTR).is_none() {
                if let Some(u) = e.attr("poster").and_then(|p| resolve(&self.base, p.trim())) {
                    urls.push(u.to_string());
                }
                continue;
            }
            if e.name == "img" || (e.name == "input" && e.attr("type").map_or(false, |t| t.eq_ignore_ascii_case("image"))) {
                if self.styles.as_ref().map_or(false, |s| s.get(n).is_none()) {
                    continue; // display: none
                }
                if let Some(src) = img_src(e) {
                    if let Some(u) = resolve(&self.base, &src) {
                        urls.push(u.to_string());
                    }
                }
            }
        }
        if let Some(styles) = &self.styles {
            for s in styles.nodes.iter().flatten().chain(styles.before.values()).chain(styles.after.values()) {
                for bg in &s.background_image {
                    if let BackgroundImage::Url(u) = bg {
                        urls.push(u.clone());
                    }
                }
                if let Some(u) = &s.list_style_image {
                    urls.push(u.clone());
                }
                if let Some(u) = &s.mask_image {
                    urls.push(u.clone());
                }
                if let Some(c) = &s.content {
                    for item in c {
                        if let style::ContentItem::Url(u) = item {
                            urls.push(u.clone());
                        }
                    }
                }
            }
        }
        urls.extend(self.svg_urls.values().cloned());
        let mut out = Vec::new();
        for u in urls {
            if let Some(abs) = resolve(&self.base, &u) {
                if self.requested_images.insert(abs.to_string()) {
                    out.push(abs);
                }
            }
        }
        out
    }

    /// Show `text` as captions over the `<video>` `node` (empty: none).
    pub fn set_captions(&mut self, node: NodeId, text: &str) {
        let old = self.captions.get(&node).map_or("", |s| s.as_str());
        if old == text {
            return;
        }
        if text.is_empty() {
            self.captions.remove(&node);
        } else {
            self.captions.insert(node, text.to_owned());
        }
        self.layout_changed();
    }

    /// A canvas has a picture named `key` with this size. Returns whether
    /// the page has to be laid out again.
    pub fn set_canvas(&mut self, node: NodeId, key: &Url, size: (f32, f32)) -> bool {
        let named = self.doc.element(node).is_some_and(|e| e.attr(crate::build::MEDIA_FRAME_ATTR) == Some(key.as_str()));
        if named && self.images.image_size(key.as_str()) == Some(size) {
            return false;
        }
        self.set_image_size(key, size.0, size.1);
        if !named {
            self.doc.set_attr(node, crate::build::MEDIA_FRAME_ATTR, key.as_str());
            self.note_attr(node, crate::build::MEDIA_FRAME_ATTR);
        }
        true
    }

    pub fn set_image_size(&mut self, url: &Url, w: f32, h: f32) {
        self.images.sizes.insert(url.to_string(), (w, h));
        self.layout_changed();
    }

    pub fn invalidate(&mut self) {
        self.dom_changed();
    }

    /// Author sheets in order, without those whose media conditions do not
    /// match `env`. Imported sheets come before the one importing them.
    fn author_sheets(&self, env: &MediaEnv) -> Vec<SheetUse<'_>> {
        fn push<'a>(cache: &'a HashMap<String, Option<Stylesheet>>, s: &'a Stylesheet, prefix: &str, out: &mut Vec<SheetUse<'a>>, depth: u32, env: &MediaEnv) {
            let mut add = |names_only| out.push(SheetUse { origin: Origin::Author, sheet: s, prefix: prefix.to_owned(), names_only });
            if s.first_layers > 0 {
                add(true);
            }
            for i in &s.imports {
                if depth < 8 && i.media.iter().all(|m| m.matches(env)) {
                    if let Some(Some(inner)) = cache.get(&i.url) {
                        let prefix = match i.layer {
                            Some(l) => format!("{prefix}.{}", s.layers[l as usize]),
                            None => prefix.to_owned(),
                        };
                        push(cache, inner, &prefix, out, depth + 1, env);
                    }
                }
            }
            out.push(SheetUse { origin: Origin::Author, sheet: s, prefix: prefix.to_owned(), names_only: false });
        }
        let mut out = Vec::new();
        for s in &self.slots {
            match s {
                SheetSlot::Inline(sheet) => push(&self.sheet_cache, sheet, "", &mut out, 0, env),
                SheetSlot::External { url, media } if media.matches(env) => {
                    if let Some(Some(s)) = self.sheet_cache.get(url.as_str()) {
                        push(&self.sheet_cache, s, "", &mut out, 0, env);
                    }
                }
                SheetSlot::External { .. } => {}
            }
        }
        out
    }

    /// Build the rules of every shadow root from the `<style>` elements in
    /// its tree. Returns whether they differ from the last pass.
    fn update_shadow_cascades(&mut self, env: &MediaEnv, key: (u32, u32)) -> bool {
        use std::hash::{Hash, Hasher};
        if self.doc.shadow_host.is_empty() && self.shadow_cascades.is_empty() {
            return false;
        }
        let mut sig = std::collections::hash_map::DefaultHasher::new();
        let mut map = HashMap::new();
        let mut roots: Vec<NodeId> = self.doc.shadow_host.keys().copied().collect();
        roots.sort_unstable();
        for root in roots {
            let mut text = String::new();
            if let Some(a) = self.doc.element(root).and_then(|e| e.attr("adopted")) {
                text.push_str(a);
                text.push('\n');
            }
            for n in self.doc.descendants(root) {
                if self.doc.tag_name(n) == Some("style") {
                    text.push_str(&self.doc.text_content(n));
                    text.push('\n');
                    if let Some(x) = self.sheet_extra.get(&n) {
                        text.push_str(x);
                        text.push('\n');
                    }
                }
            }
            if text.is_empty() {
                continue;
            }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            let hash = h.finish();
            (root, hash).hash(&mut sig);
            if self.shadow_cache.len() > 256 {
                self.shadow_cache.clear();
            }
            let base = &self.base;
            let c = self
                .shadow_cache
                .entry((hash, key))
                .or_insert_with(|| {
                    let mut sheet = css::parse_stylesheet(&text);
                    absolutize(&mut sheet, base);
                    Arc::new(Cascade::new(&[(Origin::Author, &sheet)], env))
                })
                .clone();
            map.insert(root, c);
        }
        let sig = sig.finish();
        self.shadow_cascades = map;
        let changed = sig != self.shadow_sig;
        self.shadow_sig = sig;
        changed
    }

    /// Run style, box construction and layout for a viewport.
    pub fn layout(&mut self, fonts: &mut FontContext, width: f32, height: f32) {
        self.update_clock();
        let vp = (width.max(1.0), height.max(1.0));
        if !self.dirty && self.viewport == vp && self.root.is_some() {
            return;
        }
        let vp_changed = self.viewport != vp;
        self.viewport = vp;
        // Paper is white.
        let dark = !self.print && css::prefers_dark_for(&self.url);
        let env = MediaEnv { width: vp.0, height: vp.1, touch: cfg!(target_os = "android"), dark, print: self.print };
        // The scheme is part of the key: media queries depend on it.
        let key = (vp.0 as u32, vp.1 as u32 | if dark { 1 << 31 } else { 0 } | if self.print { 1 << 30 } else { 0 });
        let regen = match &self.cascade {
            Some((_, k, g)) => *k != key || *g != self.sheet_generation,
            None => true,
        };
        if regen {
            let ua = |sheet| SheetUse { origin: Origin::UserAgent, sheet, prefix: String::new(), names_only: false };
            let mut sheets = vec![ua(style::ua_stylesheet())];
            if self.doc.quirks() {
                sheets.push(ua(style::quirks_stylesheet()));
            }
            let author = self.author_sheets(&env);
            let used_dark = self.uses_dark_scheme(&author.iter().map(|u| u.sheet).collect::<Vec<_>>(), &env);
            if used_dark {
                sheets.push(ua(style::dark_ua_stylesheet()));
            }
            sheets.extend(author);
            sheets.extend(self.user_sheet.as_ref().map(|sheet| SheetUse { origin: Origin::Author, sheet, prefix: String::new(), names_only: false }));
            let cascade = Cascade::from_uses(&sheets, &env);
            self.used_dark = used_dark;
            self.cascade = Some((cascade, key, self.sheet_generation));
        }
        let shadow_changed = self.update_shadow_cascades(&env, key);
        let cascade = &self.cascade.as_ref().unwrap().0;
        let mut engine = StyleEngine {
            doc: &self.doc,
            cascade,
            shadow: &self.shadow_cascades,
            state: &self.state,
            ctx: StyleContext { root_font_size: 16.0, viewport: vp },
            scripting: self.scripting,
            anims: std::mem::take(&mut self.anims),
            veil: self.veil.cascade.as_ref(),
        };
        let t_style = std::time::Instant::now();
        let full = regen || vp_changed || self.full_style || self.styles.is_none() || shadow_changed;
        let mut styles = match (&self.styles, full) {
            (Some(old), false) => engine.compute_incremental(old, &self.style_marks),
            // New rules (a stylesheet arrived) apply at once.
            _ => engine.compute_all(if regen { None } else { self.styles.as_ref() }),
        };
        if !full && std::env::var_os("RACCOON_STYLE_VERIFY").is_some() {
            let all = engine.compute_all(None);
            let mut bad = 0;
            for (i, (a, b)) in all.nodes.iter().zip(styles.nodes.iter()).enumerate() {
                let same = match (a, b) {
                    (Some(a), Some(b)) => **a == **b,
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    bad += 1;
                    if bad <= 3 {
                        let n = NodeId(i as u32);
                        let el = self.doc.element(n);
                        eprintln!(
                            "raccoon[style-verify] MISMATCH <{} class={:?}> full={} incr={} mark={}",
                            el.map_or("?", |e| e.name.as_str()),
                            el.and_then(|e| e.attr("class")),
                            a.as_ref().map_or("none".into(), |s| format!("{:?}", s.display)),
                            b.as_ref().map_or("none".into(), |s| format!("{:?}", s.display)),
                            self.style_marks.get(i).copied().unwrap_or(0),
                        );
                    }
                }
            }
            if bad > 0 {
                eprintln!("raccoon[style-verify] {bad} mismatches");
            }
        }
        self.anims = std::mem::take(&mut engine.anims);
        styles.veiled = styles.veiled_simple.clone();
        styles.veiled.extend(self.veil.nodes.iter().copied());
        styles.veiled.extend(self.veil.wide.iter().flat_map(|q| q.query(&self.doc, &self.state, NodeId::ROOT, false)));
        self.full_style = false;
        self.style_marks.clear();
        let d_style = t_style.elapsed();
        // Make style-attribute URLs absolute.
        for s in styles.nodes.iter_mut().flatten().chain(styles.before.values_mut()).chain(styles.after.values_mut()) {
            absolutize_style(s, &self.base);
        }
        if !full && !vp_changed && !self.boxes_dirty && self.patch_styles(&mut styles) {
            self.styles = Some(styles);
            self.dirty = false;
            return;
        }
        self.boxes_dirty = false;
        self.stale_at = None;

        self.svg_urls = inline_svgs(&self.doc, &styles);
        self.update_font_wants(&styles, &env);
        fonts.set_web_fonts(&self.loaded_web_fonts());
        let base2 = self.base.clone();
        let resolve_url = move |s: &str| resolve(&base2, s).map(|u| u.to_string());
        let t_build = std::time::Instant::now();
        let mut root = {
            let mut b = Builder { doc: &self.doc, styles: &styles, fonts, resolve_url: &resolve_url, svg_urls: &self.svg_urls, captions: &self.captions, edit: self.state.edit };
            b.build_root()
        };
        let d_build = t_build.elapsed();
        let t_layout = std::time::Instant::now();
        // <img> URLs come from attributes (incl. srcset/data-src fallbacks).
        if let Some(r) = root.as_mut() {
            fix_img_urls(r, &self.doc, &self.base);
            let mut ctx = LayoutCtx { fonts, images: &self.images, viewport: vp };
            layout::layout_root(r, &mut ctx);
            self.scroll_regions = crate::scroll::apply(r, &mut self.scroll_offsets, true);
            r.apply_transforms();
            self.content_height = layout::document_height(r).max(vp.1);
        }
        if std::env::var_os("RACCOON_LAYOUT_LOG").is_some() {
            eprintln!(
                "raccoon[layout-phases] full={full} regen={} style={:.1} build={:.1} layout={:.1} nodes={}",
                regen,
                d_style.as_secs_f64() * 1e3,
                d_build.as_secs_f64() * 1e3,
                t_layout.elapsed().as_secs_f64() * 1e3,
                styles.nodes.len()
            );
        }
        self.styles = Some(styles);
        self.root = root;
        self.mark_covers();
        self.display_list = None;
        self.geometry = None;
        self.dirty = false;
    }

    // ------------------------------------------------------------------
    // Animations
    // ------------------------------------------------------------------

    fn update_clock(&mut self) {
        let now = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64() * 1000.0);
        self.anims.set_now(now);
    }

    /// Run on a clock set by hand from now on (tests).
    pub fn set_time(&mut self, ms: f64) {
        self.clock = Some(ms);
    }

    /// Milliseconds from now until something animated can look different.
    pub fn next_animation(&self) -> Option<f64> {
        let now = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64() * 1000.0);
        self.anims.next().map(|t| (t - now).max(0.0))
    }

    /// Bring what is animated up to date. Boxes whose looks alone change
    /// are updated in place, the rest is left to the next layout. Does
    /// nothing while a layout is due (which samples animations itself).
    pub fn animate(&mut self, scroll_y: f32) {
        self.update_clock();
        if let Some(y) = self.stale_at {
            if (y - scroll_y).abs() > 1.0 {
                self.stale_at = None;
                self.display_list = None;
            }
        }
        if self.anims.is_empty() {
            return;
        }
        let changed = self.anims.tick();
        if self.dirty || changed.is_empty() {
            return;
        }
        if changed.iter().any(|c| c.style.is_none()) {
            if std::env::var_os("RACCOON_LAYOUT_LOG").is_some() {
                let what: Vec<String> = changed.iter().filter(|c| c.style.is_none()).map(|c| self.describe(c.key)).collect();
                eprintln!("raccoon[anim] restyle for {}", what.join(", "));
            }
            // The rest is only sampled anew.
            for c in changed.iter().filter(|c| c.cascade) {
                self.mark(c.key.0, style::RESTYLE_SELF);
            }
            self.dirty = true;
            return;
        }
        let (Some(styles), Some(root)) = (self.styles.as_mut(), self.root.as_mut()) else { return };
        let mut patch = Patch::default();
        for c in changed {
            let slot = match c.key.1 {
                0 => styles.nodes.get_mut(c.key.0.idx()).and_then(|s| s.as_mut()),
                1 => styles.before.get_mut(&c.key.0),
                _ => styles.after.get_mut(&c.key.0),
            };
            let (Some(slot), Some(mut new)) = (slot, c.style) else { continue };
            // Decided by the parent, not the cascade.
            new.display = slot.display;
            let mut new = Arc::new(new);
            absolutize_style(&mut new, &self.base);
            patch.add(std::mem::replace(slot, new.clone()), new);
        }
        let port = Rect::new(0.0, scroll_y, self.viewport.0, self.viewport.1);
        patch.apply(root, port);
        if patch.unseen() {
            // Not a box of its own (or a changed copy): build again.
            if std::env::var_os("RACCOON_LAYOUT_LOG").is_some() {
                eprintln!("raccoon[anim] {} changed styles have no box", patch.map.values().filter(|m| !m.2).count());
            }
            self.boxes_dirty = true;
            self.dirty = true;
            return;
        }
        if patch.moved {
            self.geometry = None;
        }
        if patch.visible {
            self.display_list = None;
        } else if self.display_list.is_some() {
            self.stale_at.get_or_insert(scroll_y);
        }
    }

    /// An element for the log: tag, id, classes and what runs on it.
    fn describe(&self, key: crate::anim::Key) -> String {
        let Some(e) = self.doc.element(key.0) else { return "?".into() };
        format!("<{} id={:?} class={:?}>{} [{}]", e.name, e.id, e.classes, ["", "::before", "::after"][key.1 as usize], self.anims.describe(key))
    }

    /// Put new styles that differ from the present ones only in how boxes
    /// are painted into the box tree. False if a layout is needed.
    fn patch_styles(&mut self, new: &mut Styles) -> bool {
        let (Some(old), Some(root)) = (self.styles.as_ref(), self.root.as_mut()) else { return false };
        if old.nodes.len() != new.nodes.len() || old.before.len() != new.before.len() || old.after.len() != new.after.len() || old.selection != new.selection {
            return false;
        }
        if old.veiled != new.veiled || old.marker != new.marker || old.placeholder != new.placeholder || old.backdrop != new.backdrop {
            return false;
        }
        let mut patch = Patch::default();
        let mut add = |a: &Arc<style::ComputedStyle>, b: &Arc<style::ComputedStyle>| {
            if Arc::ptr_eq(a, b) {
                return true;
            }
            if **a != **b {
                let mut t = (**a).clone();
                t.copy_paint(b);
                if t != **b {
                    return false;
                }
            }
            patch.add(a.clone(), b.clone());
            true
        };
        for (i, pair) in old.nodes.iter().zip(&new.nodes).enumerate() {
            match pair {
                (Some(a), Some(b)) => {
                    if !add(a, b) {
                        return false;
                    }
                    // Inline SVG is drawn with the colours of its styles.
                    if !Arc::ptr_eq(a, b) && a.color != b.color && self.svg_urls.contains_key(&NodeId(i as u32)) {
                        return false;
                    }
                }
                (None, None) => {}
                _ => return false,
            }
        }
        for (a, b) in [(&old.before, &new.before), (&old.after, &new.after)] {
            for (k, v) in b {
                match a.get(k) {
                    Some(o) if add(o, v) => {}
                    _ => return false,
                }
            }
        }
        if patch.is_empty() {
            return true;
        }
        patch.apply(root, Rect::new(0.0, 0.0, f32::MAX, f32::MAX));
        if patch.unseen() {
            return false;
        }
        if patch.moved {
            self.geometry = None;
        }
        self.display_list = None;
        self.stale_at = None;
        true
    }

    /// `element.animate()`: start an animation of `node` and return its
    /// number. `keyframes`: the body of a `@keyframes` rule.
    pub fn start_animation(&mut self, node: NodeId, pseudo: u8, keyframes: &str, timing: crate::anim::Timing) -> u32 {
        self.update_clock();
        let id = self.anims.start((node, pseudo), keyframes, timing);
        self.mark(node, style::RESTYLE_SELF);
        self.dirty = true;
        id
    }

    /// See [`crate::anim::Animator::control`].
    pub fn control_animation(&mut self, id: u32, op: &str, value: f32) {
        self.update_clock();
        if let Some(n) = self.anims.control(id, op, value) {
            self.mark(n, style::RESTYLE_SELF);
            self.dirty = true;
        }
    }

    pub fn animation_time(&mut self, id: u32) -> Option<f32> {
        self.update_clock();
        self.anims.current_time(id)
    }

    /// `animationstart`, `transitionend` and so on since the last call.
    pub fn take_animation_events(&mut self) -> Vec<crate::anim::AnimEvent> {
        self.anims.take_events()
    }

    // ------------------------------------------------------------------
    // Scripting support
    // ------------------------------------------------------------------

    /// Turn scripting on or off for this document. With scripting on,
    /// `<noscript>` content (including its styles) does not apply.
    pub fn set_scripting(&mut self, on: bool) {
        if self.scripting != on {
            self.scripting = on;
            self.rescan_stylesheets();
        }
    }

    /// Border box of an element in page coordinates, given the page's
    /// scroll position (boxes inside fixed boxes move with it).
    pub fn element_rect_page(&mut self, node: NodeId, scroll_y: f32) -> Option<Rect> {
        let mut r = self.element_rect(node)?;
        if self.in_fixed.contains(&node) {
            r.y += scroll_y;
        } else if let Some(st) = self.in_sticky.get(&node) {
            r.y += st.shift(scroll_y, self.viewport.1);
        }
        Some(r)
    }

    /// Border box of an element without its borders (`clientWidth` and
    /// `clientHeight`).
    pub fn client_size(&mut self, node: NodeId) -> Option<(f32, f32)> {
        let r = self.element_rect(node)?;
        let s = self.computed_style(node)?;
        if s.display == style::Display::Inline {
            return None;
        }
        Some(((r.w - s.border_px(1) - s.border_px(3)).max(0.0), (r.h - s.border_px(0) - s.border_px(2)).max(0.0)))
    }

    /// Scroll offset of a scroll container (0, 0 if it is not one).
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.scroll_regions.iter().find(|r| r.node == node).map_or_else(|| self.scroll_offsets.get(&node).copied().unwrap_or((0.0, 0.0)), |r| (r.x, r.y))
    }

    /// Size of what a scroll container can show when scrolled to the end
    /// (scrollWidth/scrollHeight): its padding box plus the overflow.
    pub fn scroll_size(&mut self, node: NodeId) -> Option<(f32, f32)> {
        if let Some(r) = self.scroll_regions.iter().find(|r| r.node == node) {
            return Some((r.rect.w + r.max_x, r.rect.h + r.max_y));
        }
        None
    }

    /// Scroll a container to (x, y), clamped to its overflow. Moves its
    /// content without a new layout. Returns the offset it ends up at, or
    /// None when nothing changed.
    pub fn scroll_element_to(&mut self, node: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let before = self.scroll_offset(node);
        self.scroll_offsets.insert(node, (x.max(0.0), y.max(0.0)));
        if self.dirty {
            // Applied (and clamped) by the next layout.
            return (before != (x.max(0.0), y.max(0.0))).then(|| (x.max(0.0), y.max(0.0)));
        }
        let Some(r) = self.root.as_mut() else { return None };
        self.scroll_regions = crate::scroll::apply(r, &mut self.scroll_offsets, false);
        let after = self.scroll_offset(node);
        if after == before {
            return None;
        }
        self.display_list = None;
        self.geometry = None;
        Some(after)
    }

    /// Call after scripts change the DOM in ways not described by the
    /// `note_*` calls: restyles everything.
    pub fn dom_changed(&mut self) {
        self.full_style = true;
        self.layout_changed();
    }

    /// Something changed that needs a new layout but no restyle.
    pub fn layout_changed(&mut self) {
        self.boxes_dirty = true;
        self.dirty = true;
        self.display_list = None;
        self.geometry = None;
    }

    fn mark(&mut self, n: NodeId, kind: u8) {
        if self.style_marks.len() < self.doc.nodes.len() {
            self.style_marks.resize(self.doc.nodes.len(), 0);
        }
        let m = &mut self.style_marks[n.idx()];
        *m = (*m).max(kind);
        // :has() lets a change restyle ancestors and earlier siblings.
        if self.cascade.as_ref().map_or(false, |c| c.0.has_has_rules) {
            let mut cur = self.doc.composed_parent(n);
            while let Some(p) = cur {
                if self.style_marks[p.idx()] == 0 {
                    self.style_marks[p.idx()] = style::RESTYLE_SELF;
                }
                for s in self.doc.prev_element_siblings(p).collect::<Vec<_>>() {
                    if self.style_marks[s.idx()] == 0 {
                        self.style_marks[s.idx()] = style::RESTYLE_SELF;
                    }
                }
                cur = self.doc.composed_parent(p);
            }
            for s in self.doc.prev_element_siblings(n).collect::<Vec<_>>() {
                if self.style_marks[s.idx()] == 0 {
                    self.style_marks[s.idx()] = style::RESTYLE_SELF;
                }
            }
        }
    }

    fn sibling_rules(&self) -> bool {
        self.cascade.as_ref().map_or(true, |c| c.0.has_sibling_rules)
    }

    /// An attribute of `n` changed.
    pub fn note_attr(&mut self, n: NodeId, name: &str) {
        // Classes and inline styles reach boxes only through the styles.
        if matches!(name, "class" | "style") {
            self.dirty = true;
        } else {
            self.layout_changed();
        }
        // Only `n` itself can match differently on its inline style; other
        // attributes can be in any compound of a selector.
        let kind = if name == "style" { style::RESTYLE_SELF } else { style::RESTYLE_SUBTREE };
        self.mark(n, kind);
        if kind == style::RESTYLE_SUBTREE && self.sibling_rules() {
            let next: Vec<NodeId> = self.doc.next_element_siblings(n).collect();
            for s in next {
                self.mark(s, style::RESTYLE_SELF);
            }
        }
    }

    /// The children of `p` changed; `moved` is a node that was put there
    /// (it may have had another parent before).
    pub fn note_children(&mut self, p: NodeId, moved: Option<NodeId>) {
        self.layout_changed();
        self.mark(p, style::RESTYLE_SELF);
        if let Some(m) = moved {
            self.mark(m, style::RESTYLE_SUBTREE);
        }
        if self.sibling_rules() {
            let kids = self.doc.node(p).children.clone();
            for c in kids {
                if self.doc.element(c).is_some() {
                    self.mark(c, style::RESTYLE_SELF);
                }
            }
        }
    }

    /// The text of `n` (a text node, or an element's contents) changed.
    pub fn note_text(&mut self, n: NodeId) {
        if self.doc.element(n).is_some() {
            self.note_children(n, None);
        } else if let Some(p) = self.doc.node(n).parent {
            self.note_children(p, None);
        } else {
            self.layout_changed();
        }
    }

    /// Re-read `<style>`/`<link>` elements after scripts added or changed them.
    pub fn rescan_stylesheets(&mut self) {
        self.slots = scan_sheets(&self.doc, &self.base, self.style_gate.as_ref(), self.scripting, &self.sheet_extra, &self.adopted_css);
        self.sheet_generation += 1;
        self.cascade = None;
        self.dom_changed();
    }

    pub fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    pub fn computed_style(&self, node: NodeId) -> Option<&Arc<style::ComputedStyle>> {
        self.styles.as_ref()?.get(node)
    }

    /// Border box of the element's first box, in document coordinates.
    pub fn element_rect(&mut self, node: NodeId) -> Option<Rect> {
        if self.geometry.is_none() {
            // Elements with boxes of their own report their border box
            // (the union, if split). Inline elements report the union of
            // their text and span fragments: a fragment counts towards
            // its inline ancestors up to the first one that has a box.
            let mut map: HashMap<NodeId, Rect> = HashMap::new();
            fn boxes(b: &LayoutBox, map: &mut HashMap<NodeId, Rect>, fixed: bool, in_fixed: &mut HashSet<NodeId>, st: Option<layout::Sticky>, in_sticky: &mut HashMap<NodeId, layout::Sticky>) {
                let fixed = fixed || b.fixed;
                let st = b.vsticky.or(st);
                if let Some(n) = b.node {
                    if b.kind != layout::BoxKind::Anonymous {
                        let r = b.border_box();
                        map.entry(n).and_modify(|e: &mut Rect| *e = e.union(&r)).or_insert(r);
                        if fixed {
                            in_fixed.insert(n);
                        } else if let Some(s) = st {
                            in_sticky.insert(n, s);
                        }
                    }
                }
                for c in &b.children {
                    boxes(c, map, fixed, in_fixed, st, in_sticky);
                }
            }
            fn frags(b: &LayoutBox, boxed: &HashSet<NodeId>, map: &mut HashMap<NodeId, Rect>, doc: &Document, fixed: bool, in_fixed: &mut HashSet<NodeId>, st: Option<layout::Sticky>, in_sticky: &mut HashMap<NodeId, layout::Sticky>) {
                let fixed = fixed || b.fixed;
                let st = b.vsticky.or(st);
                let mut mark = |n: NodeId, in_fixed: &mut HashSet<NodeId>| {
                    if fixed {
                        in_fixed.insert(n);
                    } else if let Some(s) = st {
                        in_sticky.insert(n, s);
                    }
                };
                for l in &b.lines {
                    for f in &l.frags {
                        match f {
                            layout::Frag::Text { x, baseline, w, node, .. } => {
                                let r = Rect::new(*x, baseline - 14.0, *w, 18.0);
                                let mut n = doc.node(*node).parent;
                                while let Some(p) = n {
                                    if boxed.contains(&p) {
                                        break;
                                    }
                                    map.entry(p).and_modify(|e: &mut Rect| *e = e.union(&r)).or_insert(r);
                                    mark(p, in_fixed);
                                    n = doc.node(p).parent;
                                }
                            }
                            layout::Frag::Span { rect, span, .. } => {
                                if let Some(ifc) = &b.ifc {
                                    if let Some(Some(sn)) = ifc.spans.get(*span as usize).map(|sp| sp.node) {
                                        if !boxed.contains(&sn) {
                                            map.entry(sn).and_modify(|e: &mut Rect| *e = e.union(rect)).or_insert(*rect);
                                            mark(sn, in_fixed);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                for c in &b.children {
                    frags(c, boxed, map, doc, fixed, in_fixed, st, in_sticky);
                }
            }
            let mut in_fixed = HashSet::new();
            let mut in_sticky = HashMap::new();
            if let Some(r) = &self.root {
                boxes(r, &mut map, false, &mut in_fixed, None, &mut in_sticky);
                let boxed: HashSet<NodeId> = map.keys().copied().collect();
                frags(r, &boxed, &mut map, &self.doc, false, &mut in_fixed, None, &mut in_sticky);
            }
            self.in_fixed = in_fixed;
            self.in_sticky = in_sticky;
            self.geometry = Some(map);
        }
        self.geometry.as_ref()?.get(&node).copied()
    }

    /// Natural size of an `<img>` element's loaded image.
    /// Note that `url` is being fetched on behalf of an element outside the
    /// document (e.g. `new Image()`); returns false if it already was.
    pub fn mark_image_requested(&mut self, url: &Url) -> bool {
        self.requested_images.insert(url.to_string())
    }

    /// The resolved source of an `<img>`, in or out of the document.
    pub fn img_url(&self, node: NodeId) -> Option<Url> {
        self.doc.element(node).and_then(img_src).and_then(|s| resolve(&self.base, &s))
    }

    /// Record that `url` could not be fetched or decoded.
    pub fn set_image_failed(&mut self, url: &Url) {
        self.failed_images.insert(url.to_string());
    }

    /// Load state of an `<img>`: what `HTMLImageElement.complete` and the
    /// load/error events report.
    pub fn image_state(&self, node: NodeId) -> ImageState {
        let Some(url) = self.doc.element(node).and_then(img_src).and_then(|s| resolve(&self.base, &s)) else { return ImageState::None };
        let key = url.as_str();
        if self.images.image_size(key).is_some() {
            ImageState::Loaded
        } else if self.failed_images.contains(key) {
            ImageState::Failed
        } else if self.requested_images.contains(key) {
            ImageState::Pending
        } else {
            ImageState::None
        }
    }

    /// The `<img>` elements whose source is `url`.
    pub fn img_nodes_for(&self, url: &Url) -> Vec<NodeId> {
        self.doc
            .elements_by_tag("img")
            .into_iter()
            .filter(|&n| self.doc.element(n).and_then(img_src).and_then(|s| resolve(&self.base, &s)).map_or(false, |u| u == *url))
            .collect()
    }

    /// The absolute URL of an `<img>`'s source.
    pub fn image_url(&self, node: NodeId) -> Option<Url> {
        self.doc.element(node).and_then(img_src).and_then(|s| resolve(&self.base, &s))
    }

    pub fn natural_image_size(&self, node: NodeId) -> Option<(f32, f32)> {
        let e = self.doc.element(node)?;
        let src = img_src(e)?;
        let url = resolve(&self.base, &src)?;
        self.images.image_size(url.as_str())
    }

    /// `<script>` elements in document order.
    pub fn scripts(&self) -> Vec<ScriptElement> {
        let mut out = Vec::new();
        for n in self.doc.descendants(NodeId::ROOT) {
            if let Some(s) = self.script_element(n) {
                out.push(s);
            }
        }
        out
    }

    /// Describe one `<script>` element, or `None` if it is not runnable JS.
    pub fn script_element(&self, n: NodeId) -> Option<ScriptElement> {
        let e = self.doc.element(n)?;
        if e.name != "script" || in_noscript(&self.doc, n) {
            return None;
        }
        let ty = e.attr("type").unwrap_or("").trim().to_ascii_lowercase();
        let module = ty == "module";
        let classic = matches!(
            ty.as_str(),
            "" | "text/javascript" | "application/javascript" | "text/ecmascript" | "application/ecmascript" | "application/x-javascript" | "text/jscript"
        );
        if !(module || classic) || e.attr("nomodule").is_some() && false {
            return None;
        }
        if classic && e.attr("nomodule").is_some() {
            // We support modules, so `nomodule` fallbacks are skipped.
            return None;
        }
        Some(ScriptElement {
            node: n,
            src: e.attr("src").and_then(|s| resolve(&self.base, s)),
            text: self.doc.text_content(n),
            module,
            is_async: e.attr("async").is_some(),
            defer: e.attr("defer").is_some() || module,
        })
    }

    /// `<meta http-equiv=refresh>`: (delay seconds, target).
    /// The used colour scheme is dark: `<meta name=color-scheme>` or the
    /// root element's `color-scheme` asks for dark (or for "light dark"
    /// while the user prefers dark).
    fn uses_dark_scheme(&self, author: &[&css::Stylesheet], env: &MediaEnv) -> bool {
        let decide = |words: &[String]| -> Option<bool> {
            let has = |w: &str| words.iter().any(|x| x.eq_ignore_ascii_case(w));
            if words.is_empty() || has("normal") {
                return None;
            }
            Some(has("dark") && (env.dark || !has("light")))
        };
        let mut result = None;
        for n in self.doc.elements_by_tag("meta") {
            let Some(e) = self.doc.element(n) else { continue };
            if e.attr("name").map_or(false, |v| v.eq_ignore_ascii_case("color-scheme")) {
                let words: Vec<String> = e.attr("content").unwrap_or("").split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).map(str::to_owned).collect();
                if let Some(d) = decide(&words) {
                    result = Some(d);
                }
            }
        }
        if let Some(root) = self.doc.html_element() {
            for sheet in author {
                for rule in &sheet.rules {
                    let Some(decl) = rule.declarations.iter().rev().find(|d| d.name == "color-scheme") else { continue };
                    if !rule.media.iter().all(|m| m.matches(env)) {
                        continue;
                    }
                    if !rule.selectors.iter().any(|sel| style::selector_matches(&self.doc, &self.state, sel, root)) {
                        continue;
                    }
                    let words: Vec<String> = decl.value.iter().filter_map(|c| c.ident().map(str::to_owned)).collect();
                    if let Some(d) = decide(&words) {
                        result = Some(d);
                    }
                }
            }
        }
        result.unwrap_or(false)
    }

    /// Whether the page is drawn with a dark colour scheme.
    pub fn is_dark(&self) -> bool {
        self.used_dark
    }

    /// The preferred colour scheme changed: restyle.
    pub fn color_scheme_changed(&mut self) {
        self.cascade = None;
        self.shadow_sig = 0;
        self.dirty = true;
        self.display_list = None;
    }

    pub fn meta_refresh(&self) -> Option<(f32, Url)> {
        for n in self.doc.elements_by_tag("meta") {
            let e = self.doc.element(n)?;
            if !e.attr("http-equiv").map_or(false, |v| v.eq_ignore_ascii_case("refresh")) {
                continue;
            }
            // Inside <noscript> it only applies when scripting is off.
            let mut p = self.doc.parent_element(n);
            let mut in_noscript = false;
            while let Some(x) = p {
                if self.doc.tag_name(x) == Some("noscript") {
                    in_noscript = true;
                }
                p = self.doc.parent_element(x);
            }
            if in_noscript && self.scripting {
                continue;
            }
            let content = e.attr("content")?;
            let (delay, rest) = content.split_once([';', ',']).unwrap_or((content, ""));
            let delay: f32 = delay.trim().parse().ok()?;
            let rest = rest.trim();
            let target = rest
                .strip_prefix("url=")
                .or_else(|| rest.strip_prefix("URL="))
                .or_else(|| rest.strip_prefix("Url="))
                .unwrap_or(rest)
                .trim()
                .trim_matches(|c| c == '\'' || c == '"');
            let url = if target.is_empty() { self.url.clone() } else { resolve(&self.base, target)? };
            return Some((delay, url));
        }
        None
    }

    pub fn display_list(&mut self, fonts: &FontContext) -> Option<&DisplayList> {
        if self.display_list.is_none() {
            let sel = self.selection_paint();
            let root = self.root.as_ref()?;
            let mut list = paint::build_display_list(root, fonts, &self.images, self.viewport, &sel);
            if self.used_dark && list.background == crate::Color::WHITE {
                // Dark colour scheme: the default canvas is dark too.
                list.background = crate::Color::rgb(0x1c, 0x1b, 0x22);
            }
            list.items.extend(self.overlay.iter().cloned());
            self.display_list = Some(list);
        }
        self.display_list.as_ref()
    }

    // -- What the user does not want to see ------------------------------

    /// Hide what matches these selectors, from now on. Those that cannot
    /// be read are left out.
    pub fn veil(&mut self, selectors: &[String]) {
        for s in selectors {
            // Between elements next to or inside each other.
            if s.contains(":has(") || s.contains(['+', '~']) && !s.contains('[') || s.contains("-child") || s.contains("-of-type") || s.contains(":empty") || s.contains(" + ") || s.contains(" ~ ") {
                self.veil.wide.extend(style::SelectorQuery::parse(s));
            } else if !s.contains(['{', '}']) {
                self.veil.rules.push_str(s);
                self.veil.rules.push_str("{display:none}\n");
            }
        }
        let sheet = css::parse_stylesheet(&self.veil.rules);
        self.veil.cascade = Some(Cascade::new(&[(Origin::Author, &sheet)], &MediaEnv { width: 0.0, height: 0.0, touch: false, dark: false, print: false }));
        self.full_style = true;
        self.layout_changed();
    }

    /// Rules that count as the last of the page's own sheets.
    pub fn add_user_css(&mut self, css: &str) {
        self.user_css.push_str(css);
        self.user_sheet = Some(css::parse_stylesheet(&self.user_css));
        self.sheet_generation += 1;
        self.layout_changed();
    }

    /// Ask for the image again when it is next needed.
    pub fn forget_image(&mut self, url: &Url) {
        self.requested_images.remove(url.as_str());
        self.failed_images.remove(url.as_str());
        self.images.forget(url.as_str());
        self.layout_changed();
    }

    /// Hide a single element, or show it again.
    pub fn veil_node(&mut self, n: NodeId, on: bool) {
        if if on { self.veil.nodes.insert(n) } else { self.veil.nodes.remove(&n) } {
            self.layout_changed();
        }
    }

    /// Is it, or something it is in, hidden this way?
    pub fn veiled(&self, n: NodeId) -> bool {
        let Some(s) = self.styles.as_ref().filter(|s| !s.veiled.is_empty()) else { return false };
        let mut n = Some(n);
        while let Some(x) = n {
            if s.veiled.contains(&x) {
                return true;
            }
            n = self.doc.composed_parent(x);
        }
        false
    }

    /// About where a hidden element would be, for scripts that measure it.
    pub fn veiled_rect(&mut self, n: NodeId) -> Option<Rect> {
        if !self.veiled(n) {
            return None;
        }
        let style = self.computed_style(n)?.clone();
        // What it is in, if that is shown.
        let mut p = self.doc.composed_parent(n);
        let mut around = Rect::new(0.0, 0.0, self.viewport.0, 0.0);
        while let Some(x) = p {
            if let Some(r) = self.element_rect(x) {
                around = r;
                break;
            }
            p = self.doc.composed_parent(x);
        }
        let own = |len: Option<crate::values::Len>, of: f32, attr: &str| match len {
            Some(l) => Some(l.resolve(of)),
            None => self.doc.element(n).and_then(|e| e.attr(attr)).and_then(|v| v.trim().trim_end_matches("px").parse().ok()),
        };
        let edges = |a: usize, b: usize| style.padding[a].px + style.padding[b].px + style.border_width[a] + style.border_width[b];
        let w = own(style.width, around.w, "width").unwrap_or(if style.display.is_inline_level() && !matches!(self.doc.tag_name(n), Some("img" | "iframe" | "video")) { 60.0 } else { around.w });
        let text = !self.doc.text_content(n).trim_matches([' ', '\n', '\t', '\r']).is_empty();
        let h = own(style.height, 0.0, "height").unwrap_or(if text { style.line_height_px(style.font_size * 1.2) } else { 0.0 });
        Some(Rect::new(around.x, around.y, w + edges(1, 3), h + edges(0, 2)))
    }

    /// Paint a cover in place of an element, or take it away.
    pub fn cover(&mut self, n: NodeId, on: bool, fonts: &mut FontContext) {
        if on && self.veil.face.is_none() {
            self.veil.face = Some(fonts.resolve(&["sans-serif".to_owned()], Default::default()));
        }
        if if on { self.veil.covers.insert(n) } else { self.veil.covers.remove(&n) } {
            self.mark_covers();
            self.display_list = None;
        }
    }

    pub fn covers(&self) -> &HashSet<NodeId> {
        &self.veil.covers
    }

    fn mark_covers(&mut self) {
        fn walk(b: &mut LayoutBox, covers: &HashSet<NodeId>, face: Option<crate::font::FaceId>) {
            b.covered = face.filter(|_| b.node.is_some_and(|n| covers.contains(&n)));
            b.children.iter_mut().for_each(|c| walk(c, covers, face));
        }
        if let Some(r) = self.root.as_mut() {
            walk(r, &self.veil.covers, self.veil.face);
        }
    }

    /// Draw this over the page.
    pub fn set_overlay(&mut self, items: Vec<paint::DisplayItem>) {
        self.overlay = items;
        self.display_list = None;
    }

    pub fn root_box(&self) -> Option<&LayoutBox> {
        self.root.as_ref()
    }

    pub fn hit_test(&self, x: f32, y: f32, scroll_y: f32) -> Option<NodeId> {
        paint::hit_test(self.root.as_ref()?, x, y, scroll_y, self.viewport.1)
    }

    /// The link (`a[href]`/`area[href]`) at a viewport point, if any.
    pub fn link_at(&self, x: f32, y: f32, scroll_y: f32) -> Option<Url> {
        let mut n = self.hit_test(x, y, scroll_y);
        while let Some(id) = n {
            if let Some(e) = self.doc.element(id) {
                if matches!(e.name.as_str(), "a" | "area") {
                    if let Some(h) = e.attr("href") {
                        return resolve(&self.base, h);
                    }
                }
            }
            n = self.doc.node(id).parent;
        }
        None
    }

    /// Update hover state; returns true if a restyle is needed.
    pub fn set_hover(&mut self, node: Option<NodeId>) -> bool {
        let mut chain = Vec::new();
        let mut n = node;
        while let Some(id) = n {
            if self.doc.element(id).is_some() {
                chain.push(id);
            }
            n = self.doc.node(id).parent;
        }
        if chain == self.state.hover {
            return false;
        }
        let needs = self.cascade.as_ref().map_or(false, |c| c.0.has_hover_rules);
        if needs {
            let old = std::mem::take(&mut self.state.hover);
            for &n in old.iter().filter(|n| !chain.contains(n)).chain(chain.iter().filter(|n| !old.contains(n))) {
                self.mark(n, style::RESTYLE_SUBTREE);
            }
            self.dirty = true;
        }
        self.state.hover = chain;
        needs
    }

    /// A form control's text lines: its content box and, per line, the
    /// line rect and where its text starts (layout coordinates).
    pub fn control_lines(&self, node: NodeId) -> Option<(Rect, Vec<(Rect, f32)>)> {
        fn find<'a>(b: &'a crate::layout::LayoutBox, n: NodeId) -> Option<&'a crate::layout::LayoutBox> {
            if b.node == Some(n) && b.ifc.is_some() {
                return Some(b);
            }
            b.children.iter().find_map(|c| find(c, n))
        }
        let b = find(self.root.as_ref()?, node)?;
        let lines = b
            .lines
            .iter()
            .map(|l| {
                let x = l.frags.iter().find_map(|f| if let crate::layout::Frag::Text { x, .. } = f { Some(*x) } else { None }).unwrap_or(l.rect.x);
                (l.rect, x)
            })
            .collect();
        Some((b.content, lines))
    }

    /// Select text from `anchor` to `focus` (layout coordinates), or clear.
    pub fn set_selection(&mut self, sel: Option<crate::selection::Selection>) {
        if self.selection != sel {
            self.selection = sel;
            self.display_list = None;
        }
    }

    pub fn selection(&self) -> Option<crate::selection::Selection> {
        self.selection
    }

    /// The selected page text.
    pub fn selection_text(&self) -> String {
        match (&self.selection, &self.root) {
            (Some(s), Some(r)) => crate::selection::text(&crate::selection::runs(r), s),
            _ => String::new(),
        }
    }

    /// The text of `node` as it is shown (`innerText`): without what is
    /// hidden, spaces collapsed, a line for each block. None if the element
    /// itself is not shown.
    pub fn inner_text(&self, node: NodeId) -> Option<String> {
        use crate::style::{Display, WhiteSpace};
        let styles = self.styles.as_ref()?;
        let of = |n: NodeId| styles.nodes.get(n.0 as usize).and_then(|s| s.as_ref());
        of(node)?;
        #[derive(Default)]
        struct Out {
            text: String,
            space: bool,
            /// Line breaks owed before the next character.
            breaks: usize,
        }
        impl Out {
            fn settle(&mut self) {
                if self.breaks > 0 && !self.text.is_empty() {
                    self.text.extend(std::iter::repeat_n('\n', self.breaks));
                } else if self.space && !self.text.is_empty() && !self.text.ends_with(['\n', '\t']) {
                    self.text.push(' ');
                }
                (self.breaks, self.space) = (0, false);
            }
            fn owe(&mut self, n: usize) {
                (self.breaks, self.space) = (self.breaks.max(n), false);
            }
        }
        let mut out = Out::default();
        enum Step {
            Enter(NodeId),
            Owe(usize),
            Tab,
        }
        let mut todo = vec![Step::Enter(node)];
        while let Some(step) = todo.pop() {
            let n = match step {
                Step::Enter(n) => n,
                Step::Owe(k) => {
                    out.owe(k);
                    continue;
                }
                Step::Tab => {
                    out.settle();
                    out.text.push('\t');
                    continue;
                }
            };
            match &self.doc.node(n).data {
                crate::dom::NodeData::Text(t) => {
                    let Some(st) = self.doc.node(n).parent.and_then(of).filter(|s| !s.visibility_hidden) else { continue };
                    for c in t.chars() {
                        match c {
                            '\n' if matches!(st.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine) => {
                                out.space = false;
                                out.settle();
                                out.text.push('\n');
                            }
                            ' ' | '\n' | '\t' | '\r' | '\u{c}' if st.white_space.collapses_spaces() => out.space = out.breaks == 0,
                            _ => {
                                out.settle();
                                out.text.push(c);
                            }
                        }
                    }
                }
                crate::dom::NodeData::Element(e) => {
                    let Some(st) = of(n) else { continue };
                    match e.name.as_str() {
                        "br" => {
                            out.space = false;
                            out.settle();
                            out.text.push('\n');
                            continue;
                        }
                        "script" | "style" | "textarea" | "input" | "select" | "video" | "audio" | "iframe" | "canvas" if n != node => continue,
                        _ => {}
                    }
                    let lines = match st.display {
                        _ if n == node => 0,
                        _ if e.name == "p" => 2,
                        Display::Block | Display::Flex | Display::Grid | Display::Table | Display::ListItem | Display::TableCaption | Display::TableRow => 1,
                        _ => 0,
                    };
                    if lines > 0 {
                        out.owe(lines);
                        todo.push(Step::Owe(lines));
                    }
                    // A tab between the cells of a row.
                    if st.display == Display::TableCell && n != node {
                        let next = self.doc.node(n).parent.is_some_and(|p| {
                            let k = &self.doc.node(p).children;
                            k.iter().position(|&x| x == n).is_some_and(|i| k[i + 1..].iter().any(|&x| of(x).is_some_and(|s| s.display == Display::TableCell)))
                        });
                        if next {
                            todo.push(Step::Tab);
                        }
                    }
                    todo.extend(self.doc.node(n).children.iter().rev().map(|&c| Step::Enter(c)));
                }
                _ => {}
            }
        }
        Some(out.text)
    }

    /// Mark every place that shows `query`, `current` as the one the user
    /// is at. None: stop searching.
    pub fn set_find(&mut self, query: Option<(String, usize)>) {
        if self.find != query {
            self.find = query;
            self.display_list = None;
        }
    }

    /// Where the text searched for is: one rectangle for each match, in
    /// page coordinates.
    pub fn found(&self) -> Vec<crate::layout::Rect> {
        let (Some((q, _)), Some(root)) = (&self.find, &self.root) else { return Vec::new() };
        let mut out: Vec<crate::layout::Rect> = Vec::new();
        for f in crate::selection::find(root, q) {
            if f.nth == out.len() {
                out.push(crate::layout::Rect { x: f.x0, y: f.line.y, w: f.x1 - f.x0, h: f.line.h });
            }
        }
        out
    }

    /// The selection as DOM points: (anchor node, char offset, focus node,
    /// char offset).
    pub fn dom_selection(&self) -> Option<(NodeId, usize, NodeId, usize)> {
        let (sel, root) = (self.selection.as_ref()?, self.root.as_ref()?);
        let runs = crate::selection::runs(root);
        let (a, f) = crate::selection::ends(&runs, sel)?;
        let map = crate::selection::DomMap::new(&runs, &self.doc);
        let (an, ao) = map.to_dom(&runs, a.0, a.1);
        let (fn_, fo) = map.to_dom(&runs, f.0, f.1);
        Some((an, ao, fn_, fo))
    }

    /// Run positions of the DOM range a..f (in document order), with
    /// whether `a` comes after `f`.
    fn dom_run_range(&self, runs: &[crate::selection::Run], a: (NodeId, usize), f: (NodeId, usize)) -> Option<((usize, usize), (usize, usize), bool)> {
        if runs.is_empty() {
            return None;
        }
        let map = crate::selection::DomMap::new(runs, &self.doc);
        let ka = crate::selection::boundary_key(&self.doc, &map.idx, a.0, a.1)?;
        let kf = crate::selection::boundary_key(&self.doc, &map.idx, f.0, f.1)?;
        let (ks, ke) = if ka <= kf { (ka, kf) } else { (kf, ka) };
        let ps = map.run_pos_of(runs, ks, true)?;
        let pe = map.run_pos_of(runs, ke, false)?;
        Some((ps, pe.max(ps), ka > kf))
    }

    /// Select from DOM point `a` to `f` (char offsets in text nodes, child
    /// indices in elements). A collapsed range clears the highlight.
    pub fn select_dom(&mut self, a: (NodeId, usize), f: (NodeId, usize)) {
        let sel = self.root.as_ref().and_then(|root| {
            let runs = crate::selection::runs(root);
            let (ps, pe, back) = self.dom_run_range(&runs, a, f)?;
            if pe <= ps {
                return None;
            }
            let (ps, pe) = if back { (pe, ps) } else { (ps, pe) };
            Some(crate::selection::Selection {
                anchor: crate::selection::point_of(&runs, ps),
                focus: crate::selection::point_of(&runs, pe),
                mode: crate::selection::Granularity::Char,
            })
        });
        self.set_selection(sel);
    }

    /// Layout rectangles of the text between two DOM points (Range rects).
    pub fn dom_range_rects(&self, a: (NodeId, usize), f: (NodeId, usize)) -> Vec<crate::layout::Rect> {
        self.root
            .as_ref()
            .and_then(|root| {
                let runs = crate::selection::runs(root);
                let (ps, pe, _) = self.dom_run_range(&runs, a, f)?;
                Some(crate::selection::rects_between(&runs, ps, pe))
            })
            .unwrap_or_default()
    }

    pub fn select_all(&mut self) {
        self.set_selection(Some(crate::selection::Selection {
            anchor: (f32::MIN / 4.0, f32::MIN / 4.0),
            focus: (f32::MAX / 4.0, f32::MAX / 4.0),
            mode: crate::selection::Granularity::Char,
        }));
    }

    /// Highlight colours for the selected frags (::selection, inherited).
    fn selection_paint(&self) -> paint::SelPaint {
        let mut out = paint::SelPaint::new();
        if let (Some((q, cur)), Some(root)) = (&self.find, &self.root) {
            for f in crate::selection::find(root, q) {
                // The text keeps its colour, so the marks have to suit it.
                let (r, g, b) = match (f.nth == *cur, f.light) {
                    (true, false) => (0xff, 0x96, 0x32),
                    (false, false) => (0xff, 0xe9, 0x4d),
                    (true, true) => (0xc2, 0x50, 0x00),
                    (false, true) => (0x6b, 0x5a, 0x00),
                };
                out.entry(f.frag).or_default().push((f.x0, f.x1, crate::values::Color::rgb(r, g, b), None));
            }
        }
        let (Some(sel), Some(root)) = (&self.selection, &self.root) else { return out };
        let runs = crate::selection::runs(root);
        let styles = self.styles.as_ref();
        for (i, x0, x1) in crate::selection::spans(&runs, sel) {
            let r = &runs[i];
            let mut colors = (crate::values::Color::rgb(0xb4, 0xd5, 0xfe), None);
            if let Some(st) = styles.filter(|s| !s.selection.is_empty()) {
                let mut n = Some(r.node);
                while let Some(x) = n {
                    if let Some(&(bg, fg)) = st.selection.get(&x) {
                        colors = (if bg.is_transparent() { colors.0 } else { bg }, fg);
                        break;
                    }
                    n = self.doc.node(x).parent;
                }
            }
            out.entry(r.frag as *const crate::layout::Frag as usize).or_default().push((x0, x1, colors.0, colors.1));
        }
        out
    }

    /// The caret / selection of the text field being edited (None: no
    /// field is being edited).
    pub fn set_edit(&mut self, edit: Option<(NodeId, usize, usize)>) {
        if self.state.edit == edit {
            return;
        }
        self.state.edit = edit;
        self.layout_changed();
    }

    /// Keyboard focus moved: restyle for `:focus` / `:focus-within`.
    pub fn set_focus_state(&mut self, node: Option<NodeId>, visible: bool) {
        let old = self.state.focus;
        if old == node {
            if self.state.focus_visible != visible {
                self.state.focus_visible = visible;
                if let Some(n) = node {
                    self.mark(n, style::RESTYLE_SUBTREE);
                    self.layout_changed();
                }
            }
            return;
        }
        self.state.focus = node;
        self.state.focus_visible = visible;
        // The focused elements and their ancestors (:focus-within), with
        // their subtrees for descendant selectors.
        for start in [old, node].into_iter().flatten() {
            let mut n = Some(start);
            while let Some(x) = n {
                if self.doc.element(x).is_some() {
                    self.mark(x, if x == start { style::RESTYLE_SUBTREE } else { style::RESTYLE_SELF });
                }
                n = self.doc.node(x).parent;
            }
        }
        self.layout_changed();
    }

    /// Show `node` fullscreen (or none): it matches :fullscreen and the
    /// UA style lays it over the whole viewport.
    pub fn set_fullscreen(&mut self, node: Option<NodeId>) {
        if self.state.fullscreen == node {
            return;
        }
        if let Some(old) = self.state.fullscreen {
            self.mark(old, style::RESTYLE_SUBTREE);
        }
        if let Some(n) = node {
            self.mark(n, style::RESTYLE_SUBTREE);
        }
        self.state.fullscreen = node;
        self.layout_changed();
    }

    /// Add or remove `node` from the open popovers / modal dialogs.
    pub fn set_top_layer(&mut self, node: NodeId, modal: bool, open: bool) {
        let list = if modal { &mut self.state.modal } else { &mut self.state.popover_open };
        let had = list.contains(&node);
        if had == open {
            return;
        }
        if open {
            list.push(node);
        } else {
            list.retain(|&n| n != node);
        }
        self.mark(node, style::RESTYLE_SUBTREE);
        self.layout_changed();
    }

    pub fn needs_layout(&self) -> bool {
        self.dirty
    }

    /// Laid out, but the display list must be built again (content of a
    /// scroll container moved).
    pub fn needs_paint(&self) -> bool {
        self.root.is_some() && self.display_list.is_none()
    }

    /// Document y position of the element with the given id/name (for `#fragment`).
    pub fn anchor_y(&self, frag: &str) -> Option<f32> {
        let frag = percent_decode(frag);
        let target = self.doc.descendants(NodeId::ROOT).into_iter().find(|&n| {
            self.doc.element(n).map_or(false, |e| {
                e.id.as_deref() == Some(frag.as_str()) || (e.name == "a" && e.attr("name") == Some(frag.as_str()))
            })
        })?;
        fn find(b: &LayoutBox, target: NodeId, doc: &Document) -> Option<f32> {
            if b.node == Some(target) {
                return Some(b.border_box().y);
            }
            for l in &b.lines {
                for f in &l.frags {
                    if let layout::Frag::Text { node, baseline, .. } = f {
                        let mut n = Some(*node);
                        while let Some(x) = n {
                            if x == target {
                                return Some(baseline - 16.0);
                            }
                            n = doc.node(x).parent;
                        }
                    }
                }
            }
            b.children.iter().find_map(|c| find(c, target, doc))
        }
        find(self.root.as_ref()?, target, &self.doc)
    }

    /// All visible text, for find-in-page and tests.
    pub fn text(&self) -> String {
        let mut s = String::new();
        if let Some(body) = self.doc.find_element("body") {
            for n in self.doc.descendants(body) {
                if let NodeData::Text(t) = &self.doc.node(n).data {
                    let p = self.doc.node(n).parent;
                    if p.and_then(|p| self.styles.as_ref().and_then(|s| s.get(p))).is_some() {
                        s.push_str(t);
                    }
                }
            }
        }
        s
    }
}

fn img_src(e: &crate::dom::ElementData) -> Option<String> {
    let src = e.attr("src").map(str::trim).filter(|s| !s.is_empty());
    let lazy = e.attr("data-src").or(e.attr("data-lazy-src")).or(e.attr("data-original"));
    let srcset = e.attr("srcset").or(e.attr("data-srcset")).and_then(|s| {
        // Choose the candidate closest to 1x / the largest under 1200w.
        let mut best: Option<(f32, String)> = None;
        for cand in s.split(',') {
            let mut parts = cand.split_whitespace();
            let Some(u) = parts.next() else { continue };
            let d = parts.next().unwrap_or("1x");
            let score = if let Some(x) = d.strip_suffix('x') {
                (x.parse::<f32>().unwrap_or(1.0) - 1.0).abs() * 1000.0
            } else if let Some(w) = d.strip_suffix('w') {
                (w.parse::<f32>().unwrap_or(800.0) - 800.0).abs()
            } else {
                500.0
            };
            if best.as_ref().map_or(true, |b| score < b.0) {
                best = Some((score, u.to_owned()));
            }
        }
        best.map(|b| b.1)
    });
    let is_placeholder = |s: &str| s.starts_with("data:image/gif") || s.starts_with("data:image/svg") || s.contains("blank.gif") || s.contains("placeholder");
    match src {
        Some(s) if !is_placeholder(s) => Some(s.to_owned()),
        _ => lazy.map(str::to_owned).or(srcset).or(src.map(str::to_owned)),
    }
}

fn fix_img_urls(b: &mut LayoutBox, doc: &Document, base: &Url) {
    if let layout::BoxKind::Image { url } = &mut b.kind {
        if let Some(n) = b.node {
            if let Some(e) = doc.element(n) {
                if e.name == "img" {
                    *url = img_src(e).and_then(|s| resolve(base, &s)).map(|u| u.to_string());
                }
            }
        }
    }
    for c in &mut b.children {
        fix_img_urls(c, doc, base);
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How the image URL of an `<svg>` element starts. The parameter keeps it
/// apart from what pages write themselves.
pub(crate) const INLINE_SVG: &str = "data:image/svg+xml;charset=utf-8;inline,";

/// Serialize every outermost rendered `<svg>` into a `data:` URL so it goes
/// through the image pipeline. `currentColor` is resolved from CSS `color`.
fn inline_svgs(doc: &Document, styles: &Styles) -> HashMap<NodeId, String> {
    let mut out = HashMap::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(n) = stack.pop() {
        if doc.tag_name(n) == Some("svg") {
            if let Some(st) = styles.get(n) {
                let c = st.color;
                let rgba = |c: crate::values::Color| format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a as f32 / 255.0);
                let color = rgba(c);
                let mut markup = doc.serialize_styled(n, &|id| {
                    let el = doc.element(id)?;
                    let Some(s) = styles.get(id) else {
                        // `display: none` elements have no style.
                        let drawn = matches!(
                            el.name.as_str(),
                            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "g" | "text" | "tspan" | "image" | "use" | "a" | "svg"
                        );
                        let top = doc.parent_element(id).map_or(false, |p| styles.get(p).is_some());
                        return (drawn && top).then(|| "display:none;".to_owned());
                    };
                    let mut out = String::new();
                    for (name, value, own) in s.svg_props.iter() {
                        // What the `<svg>` inherits counts unless it has the
                        // attribute; further down the drawing inherits by itself.
                        if (s.svg_own && *own) || (id == n && el.attr(name).is_none()) {
                            let value = if value == "currentColor" { rgba(s.color) } else { value.clone() };
                            out.push_str(&format!("{name}:{value};"));
                        }
                    }
                    if id != n {
                        if s.color != c {
                            for name in ["fill", "stroke"] {
                                let current = el.attr(name).map_or(false, |v| v.eq_ignore_ascii_case("currentcolor"));
                                if current && !(s.svg_own && s.svg_props.iter().any(|p| p.2 && p.0 == name)) {
                                    out.push_str(&format!("{name}:{};", rgba(s.color)));
                                }
                            }
                        }
                        if s.opacity != 1.0 {
                            out.push_str(&format!("opacity:{};", s.opacity));
                        }
                    }
                    (!out.is_empty()).then_some(out)
                });
                // Resolve currentColor and make sure the namespace is declared.
                markup = replace_ci(&markup, "currentcolor", &color);
                if !markup.starts_with("<svg xmlns") && !markup[..markup.find('>').unwrap_or(0)].contains("xmlns=") {
                    markup = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"{}", &markup[4..]);
                }
                if !markup.contains("xmlns:xlink") && markup.contains("xlink:") {
                    markup = format!("<svg xmlns:xlink=\"http://www.w3.org/1999/xlink\"{}", &markup[4..]);
                }
                out.insert(n, format!("{INLINE_SVG}{}", url_escape(&markup)));
            }
            continue; // nested svgs are part of this one
        }
        stack.extend(doc.node(n).children.iter().copied());
        // SVGs inside shadow trees (web components) render too.
        if let Some(sr) = doc.shadow_root(n) {
            stack.push(sr);
        }
    }
    out
}

fn replace_ci(hay: &str, needle: &str, with: &str) -> String {
    let lower = hay.to_ascii_lowercase();
    let mut out = String::with_capacity(hay.len());
    let mut last = 0;
    for (i, _) in lower.match_indices(needle) {
        out.push_str(&hay[last..i]);
        out.push_str(with);
        last = i + needle.len();
    }
    out.push_str(&hay[last..]);
    out
}

fn url_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 4);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~!*'()/:;=,<>@+$".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod svg_tests {
    #[test]
    fn stylesheets_reach_svg_shapes() {
        let html = "<style>.r{fill:rgb(1,2,3)} .g{stroke:currentColor;color:rgb(4,5,6)} svg{stroke-width:3px} .h{display:none}</style>\
            <svg viewBox='0 0 9 9'><path class=r fill=blue /><path class=g /><path id=p fill=red /><path class=h /></svg>";
        let mut p = super::Page::new(url::Url::parse("https://a.test/").unwrap(), html);
        let mut fonts = crate::font::FontContext::new();
        p.layout(&mut fonts, 300.0, 200.0);
        let u = p.svg_urls.values().next().unwrap().replace("%20", " ").replace("%22", "'");
        for want in ["fill:rgba(1,2,3,1.000);", "stroke:rgba(4,5,6,1.000);", "stroke-width:3;", "display:none;"] {
            assert_eq!(u.matches(want).count(), 1, "{want} in {u}");
        }
    }
}
