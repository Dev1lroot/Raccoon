// SPDX-License-Identifier: AGPL-3.0-or-later
//! Keeping Raccoon usable on machines with very little RAM (512 MB boards).
//!
//! * [`pressure`] reads how much memory the system has left.
//! * When it runs low, the browser *hibernates* background tabs: the tab's
//!   content thread (DOM, layout, script heap) and its decoded images are
//!   dropped, and the last rendered frame is written to disk with
//!   [`SwapDir`]. Switching back to the tab shows that frame at once and
//!   reloads the page live behind it.
//! * [`trim`] hands freed heap pages back to the system.
//!
//! The swap directory lives in the user's cache directory (on disk, not in
//! a tmpfs that would itself use RAM). Its files are encrypted with a key
//! that exists only in this process, so nothing in them is readable after
//! Raccoon exits; the directory is deleted on exit anyway.

use std::path::PathBuf;
use std::sync::Arc;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use raccoon_engine::font::ShapedGlyph;
use raccoon_engine::paint::{DisplayItem, GradFill, GradShape};
use raccoon_engine::{Color, DisplayList, Rect};
use zeroize::Zeroize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    None,
    /// Hibernate background tabs.
    Low,
    /// Also drop caches of the visible tab.
    Critical,
}

#[derive(Debug, Clone, Copy)]
pub struct MemInfo {
    pub total_mb: u64,
    pub available_mb: u64,
}

pub fn info() -> Option<MemInfo> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let total = crate::settings::meminfo_field(&text, "MemTotal:")?;
    let avail = crate::settings::meminfo_field(&text, "MemAvailable:")?;
    Some(MemInfo { total_mb: total / 1024, available_mb: avail / 1024 })
}

pub fn pressure() -> Pressure {
    // For testing the memory saver on machines with plenty of RAM.
    match std::env::var("RACCOON_FAKE_PRESSURE").as_deref() {
        Ok("low") => return Pressure::Low,
        Ok("critical") => return Pressure::Critical,
        _ => {}
    }
    let Some(m) = info() else { return Pressure::None };
    if m.available_mb < (m.total_mb * 6 / 100).max(48) {
        Pressure::Critical
    } else if m.available_mb < (m.total_mb * 12 / 100).max(96) {
        Pressure::Low
    } else {
        Pressure::None
    }
}

/// Resident memory of this process in MiB.
pub fn resident_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    crate::settings::meminfo_field(&text, "VmRSS:").map(|kb| kb / 1024)
}

/// Return free heap pages to the operating system.
pub fn trim() {
    raccoon_net::cache::trim();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: malloc_trim only inspects glibc's own allocator state.
        unsafe {
            malloc_trim(0);
        }
    }
}

// ----------------------------------------------------------------------
// Session-scoped encrypted swap directory
// ----------------------------------------------------------------------

pub struct SwapDir {
    dir: PathBuf,
    key: [u8; 32],
}

fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("RACCOON_CACHE_DIR") {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    {
        return std::env::var_os("LOCALAPPDATA").map(|a| PathBuf::from(a).join("Raccoon").join("cache"));
    }
    #[allow(unreachable_code)]
    {
        if let Some(x) = std::env::var_os("XDG_CACHE_HOME").filter(|x| !x.is_empty()) {
            return Some(PathBuf::from(x).join("raccoon"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache").join("raccoon"))
    }
}

impl SwapDir {
    pub fn new() -> Option<SwapDir> {
        let base = cache_dir()?;
        // Remove swap directories left by Raccoon processes that died.
        for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(pid) = name.strip_prefix("swap-").and_then(|p| p.parse::<u32>().ok()) {
                if pid != std::process::id() && !PathBuf::from(format!("/proc/{pid}")).exists() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        let dir = base.join(format!("swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut key = [0u8; 32];
        getrandom::getrandom(&mut key).ok()?;
        Some(SwapDir { dir, key })
    }

    fn path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.bin"))
    }

    pub fn put(&self, id: u64, data: &[u8]) -> Result<(), String> {
        let mut nonce = [0u8; 24];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let ct = XChaCha20Poly1305::new((&self.key).into()).encrypt(XNonce::from_slice(&nonce), data).map_err(|_| "encrypt".to_string())?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        std::fs::write(self.path(id), out).map_err(|e| e.to_string())
    }

    /// Read and delete an entry.
    pub fn take(&self, id: u64) -> Option<Vec<u8>> {
        let p = self.path(id);
        let data = std::fs::read(&p).ok()?;
        let _ = std::fs::remove_file(&p);
        if data.len() < 24 {
            return None;
        }
        XChaCha20Poly1305::new((&self.key).into()).decrypt(XNonce::from_slice(&data[..24]), &data[24..]).ok()
    }

    pub fn remove(&self, id: u64) {
        let _ = std::fs::remove_file(self.path(id));
    }
}

impl Drop for SwapDir {
    fn drop(&mut self) {
        self.key.zeroize();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ----------------------------------------------------------------------
// Display list (de)serialization
// ----------------------------------------------------------------------

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn rect(&mut self, r: &Rect) {
        for v in [r.x, r.y, r.w, r.h] {
            self.f32(v);
        }
    }
    fn color(&mut self, c: &Color) {
        self.0.extend_from_slice(&[c.r, c.g, c.b, c.a]);
    }
    fn radii(&mut self, r: &[f32; 4]) {
        for v in r {
            self.f32(*v);
        }
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
    }
}

struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn f32(&mut self) -> Option<f32> {
        self.bytes(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()))
    }
    fn rect(&mut self) -> Option<Rect> {
        Some(Rect { x: self.f32()?, y: self.f32()?, w: self.f32()?, h: self.f32()? })
    }
    fn color(&mut self) -> Option<Color> {
        let b = self.bytes(4)?;
        Some(Color { r: b[0], g: b[1], b: b[2], a: b[3] })
    }
    fn radii(&mut self) -> Option<[f32; 4]> {
        Some([self.f32()?, self.f32()?, self.f32()?, self.f32()?])
    }
    fn gradient(&mut self) -> Option<(GradShape, Arc<[(Color, f32)]>)> {
        let kind = self.u8()?;
        let v = [self.f32()?, self.f32()?, self.f32()?, self.f32()?];
        let shape = match kind {
            0 => GradShape::Linear(v[0]),
            1 => GradShape::Radial { cx: v[0], cy: v[1], rx: v[2], ry: v[3] },
            _ => GradShape::Conic { cx: v[0], cy: v[1], from: v[2] },
        };
        let n = self.u32()? as usize;
        let mut stops = Vec::with_capacity(n.min(4096));
        for _ in 0..n {
            stops.push((self.color()?, self.f32()?));
        }
        Some((shape, stops.into()))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.bytes(n)?.to_vec()).ok()
    }
}

impl W {
    fn gradient(&mut self, shape: &GradShape, stops: &[(Color, f32)]) {
        let (kind, v) = match *shape {
            GradShape::Linear(a) => (0, [a, 0.0, 0.0, 0.0]),
            GradShape::Radial { cx, cy, rx, ry } => (1, [cx, cy, rx, ry]),
            GradShape::Conic { cx, cy, from } => (2, [cx, cy, from, 0.0]),
        };
        self.u8(kind);
        for x in v {
            self.f32(x);
        }
        self.u32(stops.len() as u32);
        for (c, p) in stops {
            self.color(c);
            self.f32(*p);
        }
    }
}

const SNAPSHOT_MAGIC: u32 = 0x5243_4632; // "RCF2"

/// Serialize a rendered frame (display list + document height).
pub fn encode_frame(list: &DisplayList, height: f32) -> Vec<u8> {
    let mut w = W(Vec::with_capacity(list.items.len() * 32));
    w.u32(SNAPSHOT_MAGIC);
    w.f32(height);
    w.color(&list.background);
    w.u32(list.items.len() as u32);
    for item in &list.items {
        match item {
            DisplayItem::Rect { rect, color, radii, blur } => {
                w.u8(0);
                w.rect(rect);
                w.color(color);
                w.radii(radii);
                w.f32(*blur);
            }
            DisplayItem::Shadow { rect, color, radii, blur, hole, hole_radii, inset } => {
                w.u8(1);
                w.rect(rect);
                w.color(color);
                w.radii(radii);
                w.f32(*blur);
                w.rect(hole);
                w.radii(hole_radii);
                w.u8(*inset as u8);
            }
            DisplayItem::Ring { rect, color, radii, width } => {
                w.u8(2);
                w.rect(rect);
                w.color(color);
                w.radii(radii);
                w.f32(*width);
            }
            DisplayItem::Glyphs { x, y, size, color, glyphs, synthetic_bold, synthetic_italic, blur, fill } => {
                w.u8(3);
                w.f32(*x);
                w.f32(*y);
                w.f32(*size);
                w.color(color);
                w.u8(*synthetic_bold as u8 | (*synthetic_italic as u8) << 1 | (fill.is_some() as u8) << 2);
                w.f32(*blur);
                if let Some(f) = fill {
                    w.rect(&f.rect);
                    w.gradient(&f.shape, &f.stops);
                }
                w.u32(glyphs.len() as u32);
                for g in glyphs.iter() {
                    w.u16(g.face);
                    w.u16(g.gid);
                    w.f32(g.x);
                    w.f32(g.y);
                }
            }
            DisplayItem::Image { rect, url, radii, opacity } => {
                w.u8(4);
                w.rect(rect);
                w.str(url);
                w.radii(radii);
                w.f32(*opacity);
            }
            DisplayItem::Gradient { rect, shape, stops, radii, blur } => {
                w.u8(5);
                w.rect(rect);
                w.gradient(shape, stops);
                w.radii(radii);
                w.f32(*blur);
            }
            DisplayItem::PushRoundClip { rect, radii, ring } => {
                w.u8(15);
                w.rect(rect);
                w.radii(radii);
                w.f32(*ring);
            }
            DisplayItem::PushMask { rect, url } => {
                w.u8(16);
                w.rect(rect);
                w.str(url);
            }
            DisplayItem::PopMask => w.u8(17),
            DisplayItem::PushClip(r) => {
                w.u8(6);
                w.rect(r);
            }
            DisplayItem::PopClip => w.u8(7),
            DisplayItem::BeginFixed => w.u8(8),
            DisplayItem::EndFixed => w.u8(9),
            DisplayItem::BeginSticky(st) => {
                w.u8(13);
                for v in [st.y, st.h, st.top.unwrap_or(f32::NAN), st.bottom.unwrap_or(f32::NAN), st.lo, st.hi] {
                    w.f32(v);
                }
            }
            DisplayItem::EndSticky => w.u8(14),
            DisplayItem::PushTransform(m) => {
                w.u8(10);
                for v in m {
                    w.f32(*v);
                }
            }
            // Already replaced by what the frame shows.
            DisplayItem::Frame { .. } => w.u8(11),
            DisplayItem::PopTransform => w.u8(11),
            DisplayItem::MaskImage { rect, url, color } => {
                w.u8(12);
                w.rect(rect);
                w.str(url);
                w.color(color);
            }
        }
    }
    w.0
}

pub fn decode_frame(data: &[u8]) -> Option<(DisplayList, f32)> {
    let mut r = R(data);
    if r.u32()? != SNAPSHOT_MAGIC {
        return None;
    }
    let height = r.f32()?;
    let background = r.color()?;
    let n = r.u32()? as usize;
    let mut items = Vec::with_capacity(n.min(1 << 20));
    for _ in 0..n {
        let item = match r.u8()? {
            0 => DisplayItem::Rect { rect: r.rect()?, color: r.color()?, radii: r.radii()?, blur: r.f32()? },
            1 => DisplayItem::Shadow { rect: r.rect()?, color: r.color()?, radii: r.radii()?, blur: r.f32()?, hole: r.rect()?, hole_radii: r.radii()?, inset: r.u8()? != 0 },
            2 => DisplayItem::Ring { rect: r.rect()?, color: r.color()?, radii: r.radii()?, width: r.f32()? },
            3 => {
                let (x, y, size, color) = (r.f32()?, r.f32()?, r.f32()?, r.color()?);
                let flags = r.u8()?;
                let blur = r.f32()?;
                let fill = if flags & 4 != 0 {
                    let rect = r.rect()?;
                    let (shape, stops) = r.gradient()?;
                    Some(Arc::new(GradFill { rect, shape, stops }))
                } else {
                    None
                };
                let gn = r.u32()? as usize;
                let mut glyphs = Vec::with_capacity(gn.min(1 << 20));
                for _ in 0..gn {
                    glyphs.push(ShapedGlyph { face: r.u16()?, gid: r.u16()?, x: r.f32()?, y: r.f32()? });
                }
                DisplayItem::Glyphs { x, y, size, color, glyphs: Arc::from(glyphs), synthetic_bold: flags & 1 != 0, synthetic_italic: flags & 2 != 0, blur, fill }
            }
            4 => DisplayItem::Image { rect: r.rect()?, url: Arc::from(r.str()?.as_str()), radii: r.radii()?, opacity: r.f32()? },
            5 => {
                let rect = r.rect()?;
                let (shape, stops) = r.gradient()?;
                DisplayItem::Gradient { rect, shape, stops, radii: r.radii()?, blur: r.f32()? }
            }
            15 => DisplayItem::PushRoundClip { rect: r.rect()?, radii: r.radii()?, ring: r.f32()? },
            16 => DisplayItem::PushMask { rect: r.rect()?, url: Arc::from(r.str()?.as_str()) },
            17 => DisplayItem::PopMask,
            6 => DisplayItem::PushClip(r.rect()?),
            7 => DisplayItem::PopClip,
            10 => DisplayItem::PushTransform([r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?]),
            11 => DisplayItem::PopTransform,
            12 => DisplayItem::MaskImage { rect: r.rect()?, url: Arc::from(r.str()?.as_str()), color: r.color()? },
            8 => DisplayItem::BeginFixed,
            9 => DisplayItem::EndFixed,
            13 => {
                let v = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
                let opt = |x: f32| if x.is_nan() { None } else { Some(x) };
                DisplayItem::BeginSticky(raccoon_engine::layout::Sticky { y: v[0], h: v[1], top: opt(v[2]), bottom: opt(v[3]), lo: v[4], hi: v[5] })
            }
            14 => DisplayItem::EndSticky,
            _ => return None,
        };
        items.push(item);
    }
    Some((DisplayList { items, background, clear: false }, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let list = DisplayList { clear: false,
            background: Color::WHITE,
            items: vec![
                DisplayItem::Rect { rect: Rect::new(1.0, 2.0, 3.0, 4.0), color: Color::rgb(1, 2, 3), radii: [1.0; 4], blur: 0.0 },
                DisplayItem::PushClip(Rect::new(0.0, 0.0, 10.0, 10.0)),
                DisplayItem::Glyphs {
                    x: 5.0,
                    y: 6.0,
                    size: 16.0,
                    color: Color::rgb(0, 0, 0),
                    glyphs: Arc::from(vec![ShapedGlyph { face: 1, gid: 42, x: 0.5, y: 0.0 }]),
                    synthetic_bold: true,
                    synthetic_italic: false,
                    blur: 1.0,
                    fill: Some(Arc::new(GradFill { rect: Rect::new(0.0, 0.0, 9.0, 9.0), shape: GradShape::Linear(45.0), stops: Arc::from(vec![(Color::WHITE, 0.0), (Color::BLACK, 1.0)]) })),
                },
                DisplayItem::Image { rect: Rect::new(0.0, 0.0, 8.0, 8.0), url: Arc::from("https://x/y.png"), radii: [0.0; 4], opacity: 0.5 },
                DisplayItem::Gradient { rect: Rect::new(0.0, 0.0, 8.0, 8.0), shape: GradShape::Conic { cx: 1.0, cy: 2.0, from: 3.0 }, stops: Arc::from(vec![(Color::WHITE, 0.0)]), radii: [2.0; 4], blur: 1.0 },
                DisplayItem::PushRoundClip { rect: Rect::new(0.0, 0.0, 8.0, 8.0), radii: [2.0; 4], ring: 1.0 },
                DisplayItem::PushMask { rect: Rect::new(0.0, 0.0, 8.0, 8.0), url: Arc::from("https://x/m.png") },
                DisplayItem::PushTransform([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
                DisplayItem::PopTransform,
                DisplayItem::PopMask,
                DisplayItem::PopClip,
                DisplayItem::PopClip,
            ],
        };
        let bytes = encode_frame(&list, 1234.0);
        let (back, h) = decode_frame(&bytes).unwrap();
        assert_eq!(h, 1234.0);
        assert_eq!(back.items.len(), list.items.len());
        assert_eq!(encode_frame(&back, h), bytes);
    }
}
