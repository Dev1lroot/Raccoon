# Raccoon

An independent web browser with its own engine, written in Rust.
Raccoon contains no Gecko, Blink, WebKit or Chromium code. Its interface is
not a web page: the tabs, toolbar and address bar are drawn with the same
GPU renderer as page content.

License: **AGPL-3.0-or-later** (see `LICENSE`). Every dependency uses a
permissive license that is compatible with the AGPL. `deny.toml` enforces this:

```sh
cargo install cargo-deny   # once
cargo deny check licenses bans
```

## Layout

| Crate | What it does |
|---|---|
| `crates/engine` | HTML parser, CSS parser and cascade, layout (block, inline, float, flex, grid, table, positioning), painting into a display list, font discovery and shaping. `#![forbid(unsafe_code)]`. |
| `crates/net` | `http(s)`, `file`, `data` and `about` loading (rustls, no OpenSSL), charset decoding, built-in pages. |
| `crates/gfx` | Turns a display list into instanced SDF quads and a glyph/image atlas. Backends: **Vulkan** (primary), **OpenGL 3.3 / GLES 3.0** (fallback), plus a software rasterizer for headless use and tests. |
| `app` | The browser itself (winit): tabs, history, address bar, input, and the Android entry point. |

## Building and running

Linux needs a Vulkan or OpenGL driver; the build needs no extra system libraries.

```sh
cargo run --release -p raccoon                 # start page
cargo run --release -p raccoon -- https://en.wikipedia.org/wiki/Raccoon
cargo run --release -p raccoon -- --screenshot out.png --width 1280 --height 800 about:test
```

Environment variables:

* `RACCOON_RENDERER=vulkan|gl` forces a backend. By default Vulkan is tried first and OpenGL is the fallback.
* `RACCOON_VK_VALIDATION=1` enables Khronos validation layers when they are installed.
* `RACCOON_VK_DEVICE=<substring>` prefers a GPU whose name contains the substring.
* `RACCOON_FONT_DIR=<dir>` adds a font directory.
* `RACCOON_DUMP=1` / `RACCOON_DUMP_DL=1` dump the layout tree / display list when taking a screenshot.

Shortcuts: `Ctrl+L` address bar, `Ctrl+T` / `Ctrl+W` open/close tab,
`Ctrl+Tab` next tab, `Ctrl+R` / `F5` reload, `Alt+←/→` back/forward,
middle-click or `Ctrl+click` opens a link in a new tab, and
`Space` / `PgUp` / `PgDn` / `Home` / `End` scroll.

### Windows

Native build (MSVC or GNU toolchain): `cargo build --release -p raccoon`.
Cross-compile from Linux:

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release -p raccoon --target x86_64-pc-windows-gnu
```

### Android

The app crate also builds as a `cdylib` with a NativeActivity entry point
(`android_main`). Packaging metadata is in `app/Cargo.toml`.

```sh
rustup target add aarch64-linux-android
cargo install cargo-apk
cargo apk build --release -p raccoon --lib
```

## Tests

```sh
cargo test --release
```

`crates/engine/tests/leak.rs` installs a counting allocator. It parses, styles,
lays out and paints pages repeatedly and checks that live heap bytes return
to the baseline. Memory is kept leak-free by construction: the DOM is an arena
with index handles (no `Rc` cycles), the layout tree owns its children, loader
threads are joined on drop, and every GPU object is released in `Drop`.

## Status

Working: HTML parsing, most of CSS 2.1 plus modern selectors, `var()`,
`calc()`, media queries, flexbox, tables, floats, positioning, web fonts from
the system, PNG/JPEG/GIF/WebP images, tabs, history and links.

Not yet: JavaScript, form interaction, SVG, full CSS Grid, parent/child margin
collapsing, text selection in pages.

## Shaders

`crates/gfx/shaders` holds one GLSL source shared by every backend. The
Vulkan SPIR-V is precompiled and checked in. See `shaders/README.md` to
regenerate it.
