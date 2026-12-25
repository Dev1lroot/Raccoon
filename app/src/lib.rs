// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Raccoon browser application (desktop and Android).

pub mod browser;
pub mod canvas;
pub mod headless;
pub mod content;
pub mod frames;
pub mod loader;
pub mod permissions;
pub mod settings;
pub mod profile;
pub mod plugins;
pub mod memory;
pub mod media;
pub mod idb;
pub mod viewer;
mod zip;
pub mod pug;
pub mod devtools;

use raccoon_net::Url;
use winit::event_loop::EventLoop;

pub use browser::StartOptions;
use browser::{Browser, UserEvent};

/// Run the browser on desktop platforms.
#[cfg(not(target_os = "android"))]
pub fn run(start: Url, opts: StartOptions) -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let mut app = Browser::with_options(event_loop.create_proxy(), start, opts);
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

/// Android entry point (NativeActivity).
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .with_android_app(app.clone())
        .build()
        .expect("event loop");
    let mut browser = Browser::new(event_loop.create_proxy(), Url::parse("about:home").unwrap());
    browser.android_app = Some(app);
    let _ = event_loop.run_app(&mut browser);
}
