// SPDX-License-Identifier: AGPL-3.0-or-later
//! A page as a PDF, for printing: text stays text (it can be selected and
//! searched), boxes and gradients stay sharp, images are embedded.
//!
//! Glyphs go in as "Type 3" fonts made of their outlines, which works the
//! same for system, web, variable and bitmap fonts and takes only the glyphs
//! used. Blurred shadows and alpha masks are left out.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;

use raccoon_engine::layout::Rect;
use raccoon_engine::paint::{self, DisplayItem, DisplayList, GradShape};
use raccoon_engine::values::Color;
use raccoon_engine::FontContext;
use raccoon_gfx::RgbaImage;

/// A4, in points.
const PAPER: (f32, f32) = (595.28, 841.89);
const MARGIN: f32 = 34.0;
/// Points per CSS pixel: a little smaller than life, as browsers do to fit
/// pages made for screens.
const SCALE: f32 = 0.6;

/// The size of the printed area in CSS pixels.
pub fn area() -> (f32, f32) {
    ((PAPER.0 - 2.0 * MARGIN) / SCALE, ((PAPER.1 - 2.0 * MARGIN) / SCALE).floor())
}

type Images = HashMap<String, Arc<RgbaImage>>;

#[derive(Default)]
struct File {
    /// Objects by number, from 1.
    objects: Vec<Vec<u8>>,
}

impl File {
    fn reserve(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn put(&mut self, id: usize, body: impl Into<Vec<u8>>) {
        self.objects[id - 1] = body.into();
    }

    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        let id = self.reserve();
        self.put(id, body);
        id
    }

    fn stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = z.write_all(data);
        let z = z.finish().unwrap_or_default();
        let mut o = format!("<< {dict} /Filter /FlateDecode /Length {} >>\nstream\n", z.len()).into_bytes();
        o.extend(z);
        o.extend(b"\nendstream");
        self.add(o)
    }

    fn finish(self, catalog: usize, info: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut at = Vec::new();
        for (i, o) in self.objects.iter().enumerate() {
            at.push(out.len());
            let _ = write!(out, "{} 0 obj\n", i + 1);
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let start = out.len();
        let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
        for a in &at {
            let _ = write!(out, "{a:010} 00000 n \n");
        }
        let _ = write!(out, "trailer\n<< /Size {} /Root {catalog} 0 R /Info {info} 0 R >>\nstartxref\n{start}\n%%EOF\n", at.len() + 1);
        out
    }
}

/// Up to 256 glyphs of a face.
struct Font {
    id: usize,
    face: u16,
    glyphs: Vec<u16>,
}

struct Writer<'a> {
    file: File,
    fonts: &'a mut FontContext,
    images: &'a Images,
    used: Vec<Font>,
    /// (face, glyph) → font and code in it.
    codes: HashMap<(u16, u16), (usize, u8)>,
    /// Images and coloured glyphs by address.
    pictures: HashMap<String, Option<usize>>,
    shadings: Vec<usize>,
    alphas: Vec<u8>,
}

fn color(out: &mut String, c: Color) {
    let _ = write!(out, "{:.3} {:.3} {:.3} rg ", c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
}

/// The path of a box with round corners (top left, top right, bottom right, bottom left).
fn outline(out: &mut String, r: &Rect, radii: &[f32; 4]) {
    if radii.iter().all(|r| *r <= 0.0) {
        let _ = write!(out, "{:.2} {:.2} {:.2} {:.2} re ", r.x, r.y, r.w, r.h);
        return;
    }
    let most = r.w.min(r.h) / 2.0;
    let [a, b, c, d] = radii.map(|v| v.clamp(0.0, most));
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    // How far the handles of a quarter circle are from its corner.
    let k = 1.0 - 0.5523;
    let _ = write!(out, "{:.2} {y0:.2} m {:.2} {y0:.2} l {:.2} {y0:.2} {x1:.2} {:.2} {x1:.2} {:.2} c ", x0 + a, x1 - b, x1 - b * k, y0 + b * k, y0 + b);
    let _ = write!(out, "{x1:.2} {:.2} l {x1:.2} {:.2} {:.2} {y1:.2} {:.2} {y1:.2} c ", y1 - c, y1 - c * k, x1 - c * k, x1 - c);
    let _ = write!(out, "{:.2} {y1:.2} l {:.2} {y1:.2} {x0:.2} {:.2} {x0:.2} {:.2} c ", x0 + d, x0 + d * k, y1 - d * k, y1 - d);
    let _ = write!(out, "{x0:.2} {:.2} l {x0:.2} {:.2} {:.2} {y0:.2} {:.2} {y0:.2} c h ", y0 + a, y0 + a * k, x0 + a * k, x0 + a);
}

fn inner(r: &Rect, radii: &[f32; 4], w: f32) -> (Rect, [f32; 4]) {
    (Rect::new(r.x + w, r.y + w, (r.w - 2.0 * w).max(0.0), (r.h - 2.0 * w).max(0.0)), radii.map(|v| (v - w).max(0.0)))
}

impl Writer<'_> {
    fn alpha(&mut self, out: &mut String, a: u8) {
        if !self.alphas.contains(&a) {
            self.alphas.push(a);
        }
        let _ = write!(out, "/A{a} gs ");
    }

    fn code(&mut self, face: u16, gid: u16) -> (usize, u8) {
        if let Some(c) = self.codes.get(&(face, gid)) {
            return *c;
        }
        let i = match self.used.iter().rposition(|f| f.face == face && f.glyphs.len() < 256) {
            Some(i) => i,
            None => {
                let id = self.file.reserve();
                self.used.push(Font { id, face, glyphs: Vec::new() });
                self.used.len() - 1
            }
        };
        self.used[i].glyphs.push(gid);
        let c = (i, (self.used[i].glyphs.len() - 1) as u8);
        self.codes.insert((face, gid), c);
        c
    }

    fn picture(&mut self, img: &RgbaImage, tint: Option<Color>) -> usize {
        let n = (img.width * img.height) as usize;
        let (mut rgb, mut a) = (Vec::with_capacity(n * 3), Vec::with_capacity(n));
        for p in img.pixels.chunks_exact(4) {
            rgb.extend(tint.map_or([p[0], p[1], p[2]], |c| [c.r, c.g, c.b]));
            a.push(tint.map_or(p[3], |c| (p[3] as u16 * c.a as u16 / 255) as u8));
        }
        let dict = |space: &str| format!("/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{space} /BitsPerComponent 8", img.width, img.height);
        let mask = if a.iter().any(|a| *a < 255) { format!(" /SMask {} 0 R", self.file.stream(&dict("DeviceGray"), &a)) } else { String::new() };
        self.file.stream(&(dict("DeviceRGB") + &mask), &rgb)
    }

    fn image(&mut self, url: &str, tint: Option<Color>) -> Option<usize> {
        // Effects on images are left out.
        let mut url = url;
        while let Some((_, _, inner)) = paint::parse_fx_url(url) {
            url = inner;
        }
        let key = format!("{tint:?} {url}");
        if let Some(p) = self.pictures.get(&key) {
            return *p;
        }
        let img = match url.strip_prefix(paint::SVG_SCHEME) {
            Some(src) => raccoon_gfx::decode_svg(src.as_bytes()).map(Arc::new),
            None => self.images.get(url).cloned(),
        };
        let id = img.map(|i| self.picture(&i, tint));
        self.pictures.insert(key, id);
        id
    }

    fn draw(out: &mut String, id: usize, r: &Rect) {
        // The page's space points down, that of images up.
        let _ = write!(out, "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /I{id} Do Q ", r.w, -r.h, r.x, r.y + r.h);
    }

    fn shading(&mut self, rect: &Rect, shape: &GradShape, stops: &[(Color, f32)]) -> Option<String> {
        let (first, last) = (stops.first()?, stops.last()?);
        let (t0, t1) = (first.1, last.1.max(first.1 + 0.0001));
        let rgb = |c: Color| format!("[{:.3} {:.3} {:.3}]", c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
        let part = |a: Color, b: Color| format!("<< /FunctionType 2 /Domain [0 1] /N 1 /C0 {} /C1 {} >>", rgb(a), rgb(b));
        let mut parts = Vec::new();
        let mut bounds = Vec::new();
        for w in stops.windows(2) {
            parts.push(part(w[0].0, w[1].0));
            // They have to go up.
            bounds.push(w[1].1.clamp(t0, t1));
        }
        if parts.is_empty() {
            parts.push(part(first.0, first.0));
            bounds.push(t1);
        }
        bounds.pop();
        let bounds: String = bounds.iter().map(|b| format!("{b:.5} ")).collect();
        let f = format!("<< /FunctionType 3 /Domain [{t0:.5} {t1:.5}] /Functions [{}] /Bounds [{bounds}] /Encode [{}] >>", parts.join(" "), "0 1 ".repeat(parts.len()));
        let (kind, coords, matrix) = match *shape {
            GradShape::Linear(deg) => {
                let (sn, cs) = deg.to_radians().sin_cos();
                let half = ((rect.w * sn).abs() + (rect.h * cs).abs()) / 2.0;
                let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                let at = |t: f32| (cx + sn * half * (2.0 * t - 1.0), cy - cs * half * (2.0 * t - 1.0));
                let (a, b) = (at(t0), at(t1));
                (2, format!("{:.2} {:.2} {:.2} {:.2}", a.0, a.1, b.0, b.1), String::new())
            }
            GradShape::Radial { cx, cy, rx, ry } => {
                let m = format!("{:.4} 0 0 {:.4} {:.2} {:.2} cm ", rx.max(0.01), ry.max(0.01), rect.x + cx, rect.y + cy);
                (3, format!("0 0 {:.5} 0 0 {:.5}", t0.max(0.0), t1.max(0.0001)), m)
            }
            GradShape::Conic { .. } => return None,
        };
        let id = self.file.add(format!("<< /ShadingType {kind} /ColorSpace /DeviceRGB /Coords [{coords}] /Domain [{t0:.5} {t1:.5}] /Function {f} /Extend [true true] >>"));
        self.shadings.push(id);
        Some(format!("{matrix}/S{id} sh "))
    }

    fn item(&mut self, out: &mut String, it: &DisplayItem) {
        match it {
            DisplayItem::Rect { rect, color: c, radii, blur } if *blur == 0.0 && c.a > 0 => {
                self.alpha(out, c.a);
                color(out, *c);
                outline(out, rect, radii);
                out.push_str("f\n");
            }
            DisplayItem::Ring { rect, color: c, radii, width } if c.a > 0 => {
                self.alpha(out, c.a);
                color(out, *c);
                outline(out, rect, radii);
                let (r, k) = inner(rect, radii, *width);
                outline(out, &r, &k);
                out.push_str("f*\n");
            }
            DisplayItem::Gradient { rect, shape, stops, radii, blur } if *blur == 0.0 && !stops.is_empty() => {
                // One opacity for all of it.
                let n = stops.len() as u32;
                let a = (stops.iter().map(|s| s.0.a as u32).sum::<u32>() / n) as u8;
                self.alpha(out, a);
                match self.shading(rect, shape, stops) {
                    Some(s) => {
                        out.push_str("q ");
                        outline(out, rect, radii);
                        out.push_str("W n ");
                        out.push_str(&s);
                        out.push_str("Q\n");
                    }
                    None => {
                        color(out, stops[stops.len() / 2].0);
                        outline(out, rect, radii);
                        out.push_str("f\n");
                    }
                }
            }
            DisplayItem::Image { rect, url, radii, opacity } => {
                let Some(id) = self.image(url, None) else { return };
                self.alpha(out, (opacity * 255.0).round() as u8);
                out.push_str("q ");
                outline(out, rect, radii);
                out.push_str("W n ");
                Self::draw(out, id, rect);
                out.push_str("Q\n");
            }
            DisplayItem::MaskImage { rect, url, color: c } => {
                let Some(id) = self.image(url, Some(*c)) else { return };
                self.alpha(out, 255);
                Self::draw(out, id, rect);
                out.push('\n');
            }
            DisplayItem::Glyphs { x, y, size, color: c, glyphs, synthetic_bold, synthetic_italic, blur, fill } if *blur == 0.0 => {
                let c = fill.as_ref().and_then(|f| f.stops.first()).map_or(*c, |s| s.0);
                if c.a == 0 {
                    return;
                }
                self.alpha(out, c.a);
                color(out, c);
                out.push_str("BT ");
                let lean = if *synthetic_italic { 0.2 * size } else { 0.0 };
                let mut font = usize::MAX;
                for g in glyphs.iter() {
                    if self.fonts.face(g.face).is_color() {
                        continue;
                    }
                    let (f, code) = self.code(g.face, g.gid);
                    if f != font {
                        let _ = write!(out, "/F{} 1 Tf ", self.used[f].id);
                        font = f;
                    }
                    for bold in 0..1 + *synthetic_bold as usize {
                        let dx = bold as f32 * size * 0.03;
                        let _ = write!(out, "{size:.2} 0 {lean:.2} {:.2} {:.2} {:.2} Tm <{code:02x}> Tj ", -size, x + g.x + dx, y + g.y);
                    }
                }
                out.push_str("ET\n");
                for g in glyphs.iter().filter(|g| self.fonts.face(g.face).is_color()).copied().collect::<Vec<_>>() {
                    let Some(p) = self.fonts.face(g.face).color_glyph(g.gid) else { continue };
                    let Some(img) = raccoon_gfx::decode_image(&p.png) else { continue };
                    let (w, h) = (img.natural.0 * p.scale * size, img.natural.1 * p.scale * size);
                    let key = format!("glyph {} {}", g.face, g.gid);
                    let id = match self.pictures.get(&key) {
                        Some(Some(id)) => *id,
                        _ => self.picture(&img, None),
                    };
                    self.pictures.insert(key, Some(id));
                    Self::draw(out, id, &Rect::new(x + g.x + p.x * size, y + g.y - p.y * size - h, w, h));
                }
            }
            DisplayItem::PushClip(r) => {
                out.push_str("q ");
                outline(out, r, &[0.0; 4]);
                out.push_str("W n\n");
            }
            DisplayItem::PushRoundClip { rect, radii, ring } => {
                out.push_str("q ");
                outline(out, rect, radii);
                if *ring > 0.0 {
                    let (r, k) = inner(rect, radii, *ring);
                    outline(out, &r, &k);
                }
                out.push_str("W* n\n");
            }
            DisplayItem::PushTransform(m) => {
                let _ = writeln!(out, "q {:.5} {:.5} {:.5} {:.5} {:.2} {:.2} cm", m[0], m[1], m[2], m[3], m[4], m[5]);
            }
            DisplayItem::PopClip | DisplayItem::PopTransform => out.push_str("Q\n"),
            _ => {}
        }
    }

    fn write_fonts(&mut self) {
        for i in 0..self.used.len() {
            let (id, face, glyphs) = (self.used[i].id, self.used[i].face, self.used[i].glyphs.clone());
            let chars = self.fonts.characters(face);
            let (mut widths, mut procs, mut names, mut map) = (String::new(), String::new(), String::new(), String::new());
            let mut mapped = 0;
            for (code, gid) in glyphs.iter().enumerate() {
                let w = self.fonts.face(face).advance(*gid, 1000.0);
                let o = self.fonts.outline(face, *gid);
                let (mut path, mut k) = (String::new(), 0);
                let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                while k < o.len() {
                    if o[k] == 4.0 {
                        path.push_str("h ");
                        k += 1;
                        continue;
                    }
                    let (x, y) = (o[k + 1] * 1000.0, o[k + 2] * 1000.0);
                    bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
                    let _ = write!(path, "{x:.0} {y:.0} {} ", if o[k] == 0.0 { "m" } else { "l" });
                    k += 3;
                }
                if path.is_empty() {
                    bounds = [0.0; 4];
                }
                let [a, b, c, d] = bounds;
                let p = self.file.stream("", format!("{w:.0} 0 {:.0} {:.0} {:.0} {:.0} d1 {path}{}", a - 1.0, b - 1.0, c + 1.0, d + 1.0, if path.is_empty() { "" } else { "f" }).as_bytes());
                let _ = write!(widths, "{w:.0} ");
                let _ = write!(procs, "/g{code} {p} 0 R ");
                let _ = write!(names, "/g{code} ");
                if let Some(ch) = chars.get(gid) {
                    let hex: String = ch.encode_utf16(&mut [0; 2]).iter().map(|u| format!("{u:04x}")).collect();
                    // At most 100 to a block.
                    if mapped % 100 == 0 {
                        map.push_str(if mapped > 0 { "endbfchar\n#\n" } else { "#\n" });
                    }
                    mapped += 1;
                    let _ = writeln!(map, "<{code:02x}> <{hex}>");
                }
            }
            if mapped > 0 {
                map.push_str("endbfchar\n");
            }
            // Fill in how many each block has.
            let mut left = mapped;
            while let Some(at) = map.find("#\n") {
                map.replace_range(at..at + 1, &format!("{} beginbfchar", left.min(100)));
                left -= left.min(100);
            }
            let cmap = format!("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /R def\n/CMapType 2 def\n1 begincodespacerange\n<00> <ff>\nendcodespacerange\n{map}endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
            let to = self.file.stream("", cmap.as_bytes());
            let last = glyphs.len() - 1;
            self.file.put(id, format!("<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [0.001 0 0 0.001 0 0] /Resources << >> /FirstChar 0 /LastChar {last} /Widths [{widths}] /CharProcs << {procs}>> /Encoding << /Type /Encoding /Differences [0 {names}] >> /ToUnicode {to} 0 R >>"));
        }
    }
}

/// Top and bottom of what must not be cut in two.
fn whole(list: &DisplayList, page: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut moved = 0;
    for it in &list.items {
        match it {
            DisplayItem::PushTransform(_) => moved += 1,
            DisplayItem::PopTransform => moved -= 1,
            _ if moved > 0 => {}
            DisplayItem::Glyphs { y, size, .. } => out.push((y - size, y + size * 0.3)),
            DisplayItem::Image { rect, .. } | DisplayItem::MaskImage { rect, .. } if rect.h < page * 0.6 => out.push((rect.y, rect.bottom())),
            _ => {}
        }
    }
    out
}

/// Where each page starts, and the end.
fn breaks(list: &DisplayList, height: f32, page: f32) -> Vec<f32> {
    let keep = whole(list, page);
    let mut at = vec![0.0];
    while at.len() < 2000 {
        let top = *at.last().unwrap();
        // Half a line of nothing is not worth a page.
        if top + page >= height - 8.0 {
            break;
        }
        let mut y = top + page;
        while let Some(t) = keep.iter().filter(|k| k.0 < y && k.1 > y).map(|k| k.0).reduce(f32::min) {
            y = t;
        }
        at.push(if y < top + page * 0.4 { top + page } else { y });
    }
    let top = *at.last().unwrap();
    at.push((top + page).min(height.max(top + 1.0)));
    at
}

/// Is the item within `top` to `bottom`? (What is moved is not looked at.)
fn on_page(it: &DisplayItem, top: f32, bottom: f32) -> bool {
    let (a, b) = match it {
        DisplayItem::Rect { rect, .. } | DisplayItem::Ring { rect, .. } | DisplayItem::Image { rect, .. } | DisplayItem::MaskImage { rect, .. } | DisplayItem::Gradient { rect, .. } => (rect.y, rect.bottom()),
        DisplayItem::Glyphs { y, size, .. } => (y - size * 1.5, y + size),
        _ => return true,
    };
    b > top && a < bottom
}

/// The document as a PDF. `list` was laid out for [`area`].
pub fn write(list: &DisplayList, height: f32, title: &str, fonts: &mut FontContext, images: &Images) -> Vec<u8> {
    let (w, h) = area();
    let mut wr = Writer { file: File::default(), fonts, images, used: Vec::new(), codes: HashMap::new(), pictures: HashMap::new(), shadings: Vec::new(), alphas: Vec::new() };
    let (pages, resources) = (wr.file.reserve(), wr.file.reserve());
    let at = breaks(list, height, h);
    let mut kids = String::new();
    for p in at.windows(2) {
        let (top, bottom) = (p[0], p[1]);
        // CSS pixels, y down, from the top left of the printed area.
        let mut out = format!("{SCALE} 0 0 {} {MARGIN} {:.2} cm q 0 0 {w:.2} {:.2} re W n 1 0 0 1 0 {:.2} cm\n", -SCALE, PAPER.1 - MARGIN, bottom - top, -top);
        let bg = list.background;
        if !list.clear && (bg.r, bg.g, bg.b) != (255, 255, 255) && bg.a > 0 {
            wr.item(&mut out, &DisplayItem::Rect { rect: Rect::new(0.0, top, w, bottom - top), color: bg, radii: [0.0; 4], blur: 0.0 });
        }
        let mut moved = 0;
        for it in &list.items {
            match it {
                DisplayItem::PushTransform(_) => moved += 1,
                DisplayItem::PopTransform => moved -= 1,
                _ => {}
            }
            if moved > 0 || on_page(it, top, bottom) {
                wr.item(&mut out, it);
            }
        }
        out.push('Q');
        let content = wr.file.stream("", out.as_bytes());
        let page = wr.file.add(format!("<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 {} {}] /Resources {resources} 0 R /Contents {content} 0 R >>", PAPER.0, PAPER.1));
        let _ = write!(kids, "{page} 0 R ");
    }
    wr.write_fonts();
    let list = |ids: Vec<usize>, p: &str| ids.iter().map(|i| format!("/{p}{i} {i} 0 R ")).collect::<String>();
    let fonts = list(wr.used.iter().map(|f| f.id).collect(), "F");
    let mut pics: Vec<usize> = wr.pictures.values().flatten().copied().collect();
    pics.sort_unstable();
    pics.dedup();
    let pics = list(pics, "I");
    let shadings = list(wr.shadings.clone(), "S");
    let alphas: String = wr.alphas.iter().map(|a| format!("/A{a} << /ca {:.3} >> ", *a as f32 / 255.0)).collect();
    wr.file.put(resources, format!("<< /Font << {fonts}>> /XObject << {pics}>> /Shading << {shadings}>> /ExtGState << {alphas}>> >>"));
    wr.file.put(pages, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", at.len() - 1));
    let title: String = title.encode_utf16().map(|u| format!("{u:04x}")).collect();
    let info = wr.file.add(format!("<< /Title <feff{title}> /Producer (Raccoon) >>"));
    let catalog = wr.file.add(format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    wr.file.finish(catalog, info)
}

/// A file name for a page of this title.
pub fn file_name(title: &str) -> String {
    let t: String = title.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let t = t.trim_matches(['.', ' ']);
    format!("{}.pdf", if t.is_empty() { "Page" } else { t })
}
