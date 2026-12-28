// SPDX-License-Identifier: AGPL-3.0-or-later
//! Raccoon web engine.
//!
//! A from-scratch HTML/CSS engine: parse HTML into an arena DOM, cascade CSS
//! into computed styles, build a box tree, lay it out and produce a display
//! list that a renderer (Vulkan, OpenGL or software) can draw.
//!
//! The engine has no `unsafe` code and no reference-counted cycles: the DOM is
//! an index-based arena and the layout tree owns its children, so dropping a
//! `Page` frees everything it allocated.

#![forbid(unsafe_code)]

pub mod anim;
pub mod build;
pub mod css;
pub mod cssom;
pub mod dom;
pub mod font;
pub mod grid;
pub mod html;
pub mod layout;
pub mod page;
pub mod paint;
pub mod pug;
pub mod scroll;
pub mod selection;
pub mod style;
pub mod values;

pub use font::FontContext;
pub use layout::Rect;
pub use page::Page;
pub use paint::{DisplayItem, DisplayList};
pub use url::Url;
pub use values::Color;
