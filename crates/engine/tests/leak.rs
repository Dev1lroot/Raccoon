// SPDX-License-Identifier: AGPL-3.0-or-later
//! Leak check: load, lay out and paint pages many times and verify that the
//! number of live heap bytes returns to its baseline.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

use raccoon_engine::{FontContext, Page, Url};

struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_add(new as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, new)
    }
}

#[global_allocator]
static A: Counting = Counting;

const PAGES: [&str; 2] = [include_str!("../../net/pages/test.html"), include_str!("../../net/pages/home.html")];

fn cycle(fonts: &mut FontContext) {
    for (k, html) in PAGES.iter().enumerate() {
        let mut page = Page::new(Url::parse(&format!("about:leak{k}")).unwrap(), html);
        page.add_stylesheet(&Url::parse("https://example.org/x.css").unwrap(), Some("body{color:red} .a>.b:hover{margin:calc(1px + 2%)}"));
        for (w, h) in [(1280.0, 800.0), (420.0, 900.0), (1720.0, 600.0)] {
            page.layout(fonts, w, h);
            assert!(page.display_list(fonts).is_some());
        }
    }
}

#[test]
fn page_lifecycle_does_not_leak() {
    // Font caches are long-lived by design, so warm them up first, then
    // only measure the page lifecycle.
    let mut fonts = FontContext::new();
    cycle(&mut fonts);
    cycle(&mut fonts);
    fonts.trim_caches();
    let baseline = LIVE.load(Ordering::SeqCst);
    for _ in 0..10 {
        cycle(&mut fonts);
    }
    fonts.trim_caches();
    let after = LIVE.load(Ordering::SeqCst);
    let growth = after - baseline;
    eprintln!("live heap growth over 10 cycles: {growth} bytes");
    // Allow tiny noise from caches settling, but nothing per-iteration.
    assert!(growth < 64 * 1024, "live heap grew by {growth} bytes over 10 page cycles");
    drop(fonts);
}
