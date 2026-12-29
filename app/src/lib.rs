// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Raccoon browser application (desktop and Android).

#[cfg(feature = "browser")]
pub mod browser;
#[cfg(all(feature = "browser", target_os = "android"))]
mod android;
pub mod canvas;
pub mod embed;
pub mod headless;
pub mod content;
pub mod frames;
pub mod loader;
pub mod permissions;
pub mod proxies;
pub mod settings;
pub mod profile;
pub mod adblock;
pub mod plugins;
pub mod memory;
pub mod media;
pub mod idb;
pub mod site_data;
pub mod viewer;
pub mod audio;
mod crypto;
mod wasm;
mod zip;
pub mod pdf;
pub mod pug;
pub mod devtools;

#[cfg(feature = "browser")]
use raccoon_net::Url;
#[cfg(feature = "browser")]
use winit::event_loop::EventLoop;

#[cfg(feature = "browser")]
pub use browser::StartOptions;
#[cfg(feature = "browser")]
use browser::{Browser, UserEvent};

/// Run the browser on desktop platforms.
#[cfg(all(feature = "browser", not(target_os = "android")))]
pub fn run(start: Url, opts: StartOptions) -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let mut app = Browser::with_options(event_loop.create_proxy(), start, opts);
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

/// Android entry point (NativeActivity).
#[cfg(all(feature = "browser", target_os = "android"))]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .with_android_app(app.clone())
        .build()
        .expect("event loop");
    let link = android::init(app.clone(), event_loop.create_proxy());
    let mut browser = Browser::new(event_loop.create_proxy(), link.unwrap_or_else(|| Url::parse("about:home").unwrap()));
    browser.android_app = Some(app);
    let _ = event_loop.run_app(&mut browser);
}

pub use raccoon_engine::font::set_built_in as set_built_in_font;
