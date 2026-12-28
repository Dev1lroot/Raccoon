// SPDX-License-Identifier: AGPL-3.0-or-later
//! Headless rendering: load a page fully and write a PNG with the software
//! renderer. Useful for testing the engine without a GPU or display.

use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raccoon_engine::{FontContext, Page, Rect};
use raccoon_gfx::soft::SoftRenderer;
use raccoon_gfx::{Placement, Renderer, RgbaImage, SceneBuilder};
use raccoon_net::Url;

use crate::content::{Cmd, ContentHandle, Update};
use crate::loader::{LoadEvent, Loader, NavId};
use crate::settings::Settings;
use raccoon_engine::DisplayList;

pub struct Options {
    pub width: u32,
    pub height: Option<u32>,
    pub timeout: Duration,
}

pub fn load_page(url: &Url, opts: &Options, fonts: &mut FontContext) -> Result<(Page, HashMap<String, Arc<RgbaImage>>), String> {
    let (tx, rx) = channel();
    let loader = Loader::new(8, Arc::new(move |e| {
        let _ = tx.send(e);
    }));
    let id = NavId { tab: 1, nav: 1 };
    loader.document(id, url.clone(), None, true);
    let deadline = Instant::now() + opts.timeout;
    let resp = match rx.recv_timeout(opts.timeout).map_err(|e| e.to_string())? {
        LoadEvent::Document { result, .. } => result?,
        _ => return Err("unexpected event".into()),
    };
    let html = if resp.is_html() || resp.mime() == "text/plain" && false {
        resp.text()
    } else if resp.mime().starts_with("text/") {
        format!("<pre>{}</pre>", resp.text().replace('&', "&amp;").replace('<', "&lt;"))
    } else {
        format!("<p>Cannot display content of type {}</p>", resp.mime())
    };
    let mut page = Page::new(resp.url.clone(), &html);
    let vw = opts.width as f32;
    let vh = opts.height.unwrap_or(800) as f32;
    let mut images: HashMap<String, Arc<RgbaImage>> = HashMap::new();

    // Stylesheets (including @imports discovered after loading).
    let mut pending = 0usize;
    loop {
        for u in page.take_stylesheet_requests() {
            loader.stylesheet(id, u, Some(&page.url), None);
            pending += 1;
        }
        if pending == 0 {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(LoadEvent::Stylesheet { url, text, .. }) => {
                page.add_stylesheet(&url, text.as_deref());
                pending -= 1;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    page.layout(fonts, vw, vh);
    // Web fonts, then images (fonts change text sizes and so layout).
    let mut pending = 0usize;
    let budget = raccoon_gfx::quality::web_fonts() as usize;
    loop {
        for u in page.take_font_requests(budget) {
            loader.font(id, u, Some(&page.url));
            pending += 1;
        }
        if pending == 0 {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(LoadEvent::Font { url, data, .. }) => {
                let face = data.and_then(|d| fonts.load_web_font(url.as_str(), d));
                page.add_font(&url, face);
                pending -= 1;
                if pending == 0 {
                    page.layout(fonts, vw, vh);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    // Images.
    let mut pending = 0usize;
    loop {
        for u in page.take_image_requests() {
            loader.image(id, u, Some(&page.url));
            pending += 1;
        }
        if pending == 0 {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(LoadEvent::Image { url, image, .. }) => {
                if let Some(img) = image {
                    page.set_image_size(&url, img.natural.0, img.natural.1);
                    images.insert(url.to_string(), img);
                }
                pending -= 1;
                if pending == 0 {
                    // Newly visible background images may appear after relayout.
                    page.layout(fonts, vw, vh);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    page.layout(fonts, vw, vh);
    Ok((page, images))
}

/// Debugging aid: `RACCOON_DEBUG_INPUT="2000 click 30 40; 2500 type abc"`
/// clicks and types that many milliseconds after the start.
fn debug_inputs() -> Vec<(Duration, Vec<Cmd>)> {
    let script = std::env::var("RACCOON_DEBUG_INPUT").unwrap_or_default();
    let mods = crate::content::Mods::default;
    script
        .split(';')
        .filter_map(|step| {
            let mut w = step.trim().splitn(3, ' ');
            let at = Duration::from_millis(w.next()?.parse().ok()?);
            let (what, arg) = (w.next()?, w.next().unwrap_or(""));
            let cmds = match what {
                "click" => {
                    let (x, y) = arg.split_once(' ')?;
                    let (x, y) = (x.parse().ok()?, y.parse().ok()?);
                    vec![Cmd::PointerMove { x, y }, Cmd::MouseDown { x, y, button: 0, mods: mods() }, Cmd::Click { x, y, button: 0, mods: mods() }]
                }
                "type" => arg.chars().map(|c| Cmd::Key { key: c.into(), code: String::new(), mods: mods(), text: Some(c.into()) }).collect(),
                "wait" => Vec::new(),
                "key" => vec![Cmd::Key { key: arg.into(), code: arg.into(), mods: mods(), text: None }],
                _ => return None,
            };
            Some((at, cmds))
        })
        .collect()
}

/// Load a page the way a browser tab does: in a content thread with its
/// script sandbox. Returns the last frame once the page has settled.
pub fn load_live(url: &Url, opts: &Options) -> Result<(Arc<DisplayList>, f32, HashMap<String, Arc<RgbaImage>>), String> {
    live(url, opts, false).map(|(list, height, images, _)| (list, height, images))
}

/// Save a page as a PDF.
pub fn pdf(url: &Url, out: &std::path::Path, opts: &Options) -> Result<(), String> {
    let (list, height, images, title) = live(url, opts, true)?;
    let mut fonts = FontContext::new();
    fonts.sync();
    std::fs::write(out, crate::pdf::write(&list, height, &title, &mut fonts, &images)).map_err(|e| format!("{}: {e}", out.display()))
}

type Shown = (Arc<DisplayList>, f32, HashMap<String, Arc<RgbaImage>>, String);

/// The page on the screen, or laid out for `paper`; with its title.
fn live(url: &Url, opts: &Options, paper: bool) -> Result<Shown, String> {
    enum Ev {
        Load(LoadEvent),
        Up(Update),
    }
    let (tx, rx) = channel::<Ev>();
    let tx2 = tx.clone();
    let loader = Arc::new(Loader::new(8, Arc::new(move |e| {
        let _ = tx.send(Ev::Load(e));
    })));
    let mut settings = Settings::load();
    settings.apply_global();
    crate::adblock::set_enabled(settings.adblock, true);
    settings.freeze_background_tabs = false;
    if std::env::var("RACCOON_JS").map_or(false, |v| v == "0") {
        settings.javascript = false;
    }
    let content = ContentHandle::spawn(
        1,
        loader.clone(),
        settings,
        Arc::new(move |_, u| {
            let _ = tx2.send(Ev::Up(u));
        }),
        true,
        false,
    );
    let vw = opts.width as f32;
    let vh = opts.height.unwrap_or(800) as f32;
    content.send(Cmd::Viewport { w: vw, h: vh });
    let mut nav = 1;
    content.send(Cmd::Navigate { nav, url: url.clone(), referrer: None, post: None });
    let start = Instant::now();
    let deadline = start + opts.timeout;
    let settle = Duration::from_millis(std::env::var("RACCOON_SETTLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(800));
    let mut images: HashMap<String, Arc<RgbaImage>> = HashMap::new();
    let mut frame: Option<(Arc<DisplayList>, f32)> = None;
    let mut last_change = Instant::now();
    let mut loaded_at: Option<Instant> = None;
    let mut redirects = 0;
    let mut inputs = debug_inputs();
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        while inputs.first().is_some_and(|(at, _)| start.elapsed() >= *at) {
            for c in inputs.remove(0).1 {
                content.send(c);
            }
            last_change = now;
            loaded_at = loaded_at.map(|_| now);
        }
        if let (Some(_), Some(t), true) = (&frame, loaded_at, inputs.is_empty()) {
            if now.duration_since(last_change) >= settle || now.duration_since(t) >= settle * 4 {
                break;
            }
        }
        let wait = Duration::from_millis(50);
        match rx.recv_timeout(wait) {
            Ok(Ev::Load(ev)) => {
                if let LoadEvent::Image { id, url, image: Some(img), .. } = &ev {
                    if id.nav == nav {
                        images.insert(url.to_string(), img.clone());
                        last_change = Instant::now();
                    }
                }
                content.send(Cmd::Load(ev));
            }
            Ok(Ev::Up(u)) => match u {
                Update::Frame { nav: n, list, height } if n == nav => {
                    frame = Some((list, height));
                    last_change = Instant::now();
                }
                Update::MediaFrame { nav: n, key, image } if n == nav => {
                    images.insert(key.to_string(), image);
                }
                // Debugging aid: RACCOON_DEBUG_PERMIT=1 says yes to everything.
                Update::Tell(crate::permissions::Tell::Ask(a)) => {
                    let yes = std::env::var("RACCOON_DEBUG_PERMIT").is_ok_and(|v| v == "1");
                    eprintln!("raccoon: {} asks for {:?}: {}", a.origin, a.features, if yes { "yes" } else { "no" });
                    a.answer(yes);
                }
                Update::Title(t) => eprintln!("raccoon: title: {t}"),
                Update::Loading(false) => {
                    loaded_at.get_or_insert_with(Instant::now);
                }
                Update::Loading(true) => loaded_at = None,
                Update::Navigate { url, new_tab: false, referrer, post, .. } if redirects < 5 => {
                    redirects += 1;
                    nav += 1;
                    frame = None;
                    loaded_at = None;
                    images.clear();
                    eprintln!("raccoon: page navigated to {url}");
                    content.send(Cmd::Navigate { nav, url, referrer, post });
                }
                Update::Stats(st) => {
                    if let crate::content::JsState::Stopped(r) = &st.state {
                        eprintln!("raccoon: scripts stopped: {r}");
                    }
                }
                _ => {}
            },
            Err(_) => {}
        }
    }
    let mut title = String::new();
    if paper {
        content.send(Cmd::Print);
        frame = None;
        let end = Instant::now() + Duration::from_secs(20);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|_| frame.is_none()) {
            match rx.recv_timeout(left) {
                Ok(Ev::Up(Update::Print { list, height, title: t })) => (frame, title) = (Some((list, height)), t),
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    drop(content);
    if std::env::var_os("RACCOON_DEBUG_IMAGES").is_some() {
        for (k, v) in &images {
            eprintln!("image {}x{} {}", v.width, v.height, k);
        }
    }
    let (list, height) = frame.ok_or("page did not render")?;
    Ok((list, height, images, title))
}

pub fn screenshot(url: &Url, out: &std::path::Path, opts: &Options) -> Result<(), String> {
    if std::env::var_os("RACCOON_DUMP").is_some() || std::env::var_os("RACCOON_DUMP_DL").is_some() {
        return screenshot_direct(url, out, opts);
    }
    let t0 = Instant::now();
    let (list, content_height, images) = load_live(url, opts)?;
    let t_load = t0.elapsed();
    let mut fonts = FontContext::new();
    fonts.sync();
    let height = opts.height.unwrap_or_else(|| (content_height.ceil() as u32).clamp(1, 16000));
    let t1 = Instant::now();
    let mut scene = SceneBuilder::new();
    let render = |scene: &mut SceneBuilder, fonts: &FontContext| {
        scene.begin(opts.width, height, list.background);
        scene.draw_list(
            &list.items,
            Placement { origin: (0.0, 0.0), clip: Rect::new(0.0, 0.0, opts.width as f32, height as f32), scroll_y: 0.0, scale: 1.0 },
            fonts,
            &images,
        );
    };
    render(&mut scene, &fonts);
    for _ in 0..4 {
        if !scene.overflowed() {
            break;
        }
        scene.atlas.clear();
        render(&mut scene, &fonts);
    }
    let mut soft = SoftRenderer::new(opts.width, height);
    soft.render(&scene.frame, &mut scene.atlas)?;
    soft.save_png(out)?;
    eprintln!(
        "raccoon: rendered {} ({}x{}, {} display items, {} quads) load {:?}, paint {:?}",
        url,
        opts.width,
        height,
        list.items.len(),
        scene.frame.instances.len(),
        t_load,
        t1.elapsed()
    );
    Ok(())
}

/// Screenshot without scripts, straight from a `Page` (supports layout dumps).
fn screenshot_direct(url: &Url, out: &std::path::Path, opts: &Options) -> Result<(), String> {
    let mut fonts = FontContext::new();
    let t0 = Instant::now();
    let (mut page, images) = load_page(url, opts, &mut fonts)?;
    let t_load = t0.elapsed();
    let height = opts.height.unwrap_or_else(|| (page.content_height.ceil() as u32).clamp(1, 16000));
    if std::env::var_os("RACCOON_DUMP").is_some() {
        if let Some(root) = page.root_box() {
            let mut s = String::new();
            raccoon_engine::layout::dump(root, &page.doc, 0, &mut s);
            eprintln!("{s}");
        }
    }
    if std::env::var_os("RACCOON_DUMP_DL").is_some() {
        if let Some(dl) = page.display_list(&fonts) {
            for it in &dl.items {
                if !matches!(it, raccoon_engine::DisplayItem::Glyphs { .. }) {
                    eprintln!("{it:?}");
                }
            }
        }
    }
    let t1 = Instant::now();
    let mut scene = SceneBuilder::new();
    let list = page.display_list(&fonts).ok_or("no document")?.clone();
    let render = |scene: &mut SceneBuilder| {
        scene.begin(opts.width, height, list.background);
        scene.draw_list(
            &list.items,
            Placement { origin: (0.0, 0.0), clip: Rect::new(0.0, 0.0, opts.width as f32, height as f32), scroll_y: 0.0, scale: 1.0 },
            &fonts,
            &images,
        );
    };
    render(&mut scene);
    for _ in 0..4 {
        if !scene.overflowed() {
            break;
        }
        scene.atlas.clear();
        render(&mut scene);
    }
    let mut soft = SoftRenderer::new(opts.width, height);
    soft.render(&scene.frame, &mut scene.atlas)?;
    soft.save_png(out)?;
    eprintln!(
        "raccoon: rendered {} ({}x{}, {} display items, {} quads) load {:?}, paint {:?}",
        page.url,
        opts.width,
        height,
        list.items.len(),
        scene.frame.instances.len(),
        t_load,
        t1.elapsed()
    );
    Ok(())
}
