// SPDX-License-Identifier: AGPL-3.0-or-later
//! The C interface of `raccoon_app::embed` (include/raccoon.h says what each does).

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use raccoon_app::content::Mods;
use raccoon_app::embed::{self, Input, Options, View};

pub struct RaccoonView {
    view: View,
    message: CString,
    storage: CString,
    pixels: Vec<u8>,
    seen: u64,
}

type RaccoonFile = extern "C" fn(*mut c_void, *const c_char, *mut usize) -> *const u8;

struct User(*mut c_void);
// The header asks the caller for a file function that can be called from any thread.
unsafe impl Send for User {}
unsafe impl Sync for User {}
impl User {
    fn get(&self) -> *mut c_void {
        self.0
    }
}

unsafe fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

fn c_text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

fn mods(m: c_int) -> Mods {
    Mods { ctrl: m & 1 != 0, shift: m & 2 != 0, alt: m & 4 != 0, meta: m & 8 != 0 }
}

/// Nothing may unwind into C.
fn guard<R>(otherwise: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(otherwise)
}

unsafe fn input(v: *mut RaccoonView, i: Input) {
    if let Some(v) = v.as_ref() {
        guard((), || v.view.input(i));
    }
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_open(width: u32, height: u32, scale: f32, page: *const c_char, bridge: *const c_char, file: Option<RaccoonFile>, user: *mut c_void) -> *mut RaccoonView {
    let (page, bridge) = (text(page), text(bridge));
    guard(std::ptr::null_mut(), move || {
        // (a system without any font still shows the page's text)
        raccoon_app::set_built_in_font(include_bytes!("../font/LiberationSans-Regular.ttf"));
        let user = User(user);
        let files = Arc::new(move |path: &str| {
            let (file, path) = (file?, CString::new(path).ok()?);
            let mut n = 0usize;
            let p = file(user.get(), path.as_ptr(), &mut n);
            (!p.is_null()).then(|| if n == 0 { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() })
        });
        let view = View::open(Options { width, height, scale, page, bridge, files });
        Box::into_raw(Box::new(RaccoonView { view, message: CString::default(), storage: CString::default(), pixels: Vec::new(), seen: 0 }))
    })
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_close(v: *mut RaccoonView) {
    if !v.is_null() {
        guard((), || drop(Box::from_raw(v)));
    }
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_resize(v: *mut RaccoonView, width: u32, height: u32, scale: f32) {
    input(v, Input::Resize { width, height, scale });
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_mouse_move(v: *mut RaccoonView, x: f32, y: f32) {
    input(v, Input::PointerMove { x, y });
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_mouse_leave(v: *mut RaccoonView) {
    input(v, Input::PointerLeave);
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_mouse_button(v: *mut RaccoonView, button: c_int, down: c_int, m: c_int) {
    let button = button.clamp(0, 2) as u8;
    input(v, if down != 0 { Input::MouseDown { button, mods: mods(m) } } else { Input::MouseUp { button, mods: mods(m) } });
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_wheel(v: *mut RaccoonView, dy: f32) {
    input(v, Input::Wheel { dy });
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_key(v: *mut RaccoonView, key: *const c_char, code: *const c_char, m: c_int, typed: *const c_char) {
    let typed = (!typed.is_null()).then(|| text(typed));
    input(v, Input::Key { key: text(key), code: text(code), mods: mods(m), text: typed });
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_send(v: *mut RaccoonView, t: *const c_char) {
    input(v, Input::Send(text(t)));
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_message(v: *mut RaccoonView) -> *const c_char {
    let Some(v) = v.as_mut() else { return std::ptr::null() };
    match guard(None, || v.view.message()) {
        Some(m) => {
            v.message = c_text(&m);
            v.message.as_ptr()
        }
        None => std::ptr::null(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_picture(v: *mut RaccoonView, width: *mut u32, height: *mut u32) -> *const u8 {
    let Some(v) = v.as_mut() else { return std::ptr::null() };
    let pixels = &mut v.pixels;
    let Some((w, h, serial)) = guard(None, || {
        v.view.picture(v.seen, |p| {
            pixels.clear();
            pixels.extend_from_slice(&p.pixels);
            (p.width, p.height, p.serial)
        })
    }) else {
        return std::ptr::null();
    };
    v.seen = serial;
    if !width.is_null() {
        *width = w;
    }
    if !height.is_null() {
        *height = h;
    }
    v.pixels.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_over_link(v: *const RaccoonView) -> c_int {
    v.as_ref().map_or(0, |v| v.view.over_link() as c_int)
}
#[no_mangle]
pub unsafe extern "C" fn raccoon_editing(v: *const RaccoonView) -> c_int {
    v.as_ref().map_or(0, |v| v.view.editing() as c_int)
}

// Saved as lines "key\tvalue" with \, tab and line ends written \\ \t \n \r.
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r").replace('\0', "\\0")
}
fn unescape(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        out.push(if c != '\\' {
            c
        } else {
            match it.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('0') => '\0',
                Some(o) => o,
                None => break,
            }
        });
    }
    out
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_storage(v: *mut RaccoonView) -> *const c_char {
    let Some(v) = v.as_mut() else { return std::ptr::null() };
    let mut items: Vec<_> = guard(HashMap::new(), embed::storage).into_iter().collect();
    items.sort();
    v.storage = c_text(&items.iter().map(|(k, x)| format!("{}\t{}\n", escape(k), escape(x))).collect::<String>());
    v.storage.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn raccoon_set_storage(saved: *const c_char) {
    let saved = text(saved);
    guard((), || embed::set_storage(saved.lines().filter_map(|l| l.split_once('\t')).map(|(k, x)| (unescape(k), unescape(x))).collect()));
}
