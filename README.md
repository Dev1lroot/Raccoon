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
| `app` | The browser itself (winit): tabs, history, address bar, input, page scripts (QuickJS sandbox per page), encrypted profiles, plugins, the memory saver and the Android entry point. |

## Building and running

Linux needs a Vulkan or OpenGL driver; the build needs no extra system libraries.

```sh
cargo run --release -p raccoon                 # unlock/create a profile, then the start page
cargo run --release -p raccoon -- --private    # no profile: nothing is written to disk
cargo run --release -p raccoon -- --profile work https://en.wikipedia.org/wiki/Raccoon
cargo run --release -p raccoon -- --screenshot out.png --width 1280 --height 800 about:test
```

Environment variables:

* `RACCOON_RENDERER=vulkan|gl` forces a backend. By default Vulkan is tried first and OpenGL is the fallback.
* `RACCOON_VK_VALIDATION=1` enables Khronos validation layers when they are installed.
* `RACCOON_VK_DEVICE=<substring>` prefers a GPU whose name contains the substring.
* `RACCOON_FONT_DIR=<dir>` adds a font directory.
* `RACCOON_DUMP=1` / `RACCOON_DUMP_DL=1` dump the layout tree / display list when taking a screenshot.
* `RACCOON_CONFIG_DIR=<dir>` / `RACCOON_CACHE_DIR=<dir>` override where settings, profiles, plugins and the swap directory live.
* `RACCOON_JS_LOG=1` prints page console output, fetches and script errors.
* `RACCOON_FAKE_PRESSURE=low|critical` pretends memory is short (to test the memory saver).

## Settings (`about:settings`)

**Rendering** — Potato, Low, Medium, High, Ultra. Lower levels shrink decoded
images (256 px on Potato, which also skips images entirely), drop shadows and
gradients, use a 4 MiB instead of 16/64 MiB glyph atlas, and cap animation at
15 or 30 frames per second. Machines with 1 GB of RAM or less start on Low.

**Privacy** — every level sends `DNT: 1` and `Sec-GPC: 1` and Raccoon has no
telemetry at all.

| Level | Adds |
|---|---|
| Regular | — |
| Enhanced (default) | Blocks known tracker/ad hosts (incl. YouTube's ad and stats endpoints), no third-party cookies, strips `utm_*`, `fbclid`, `gclid` … from navigations and redirects. |
| Strict | No cross-site `Referer`, generic `Accept-Language`, 1 ms timers. |
| Ultra | Generic Firefox-on-Windows User-Agent, fixed 1920×1080 screen, DPR 1, 4 cores / 8 GB, UTC time zone, 100 ms timers. |

## Profiles

A profile is an encrypted container in `<config>/profiles/<name>/`. The
password unwraps (Argon2id, 32 MiB) a random master key; data is never
decrypted as a whole. History (`history.db`) and saved logins / form entries
(`forms.db`) are separate SQLite files in which **every row** is sealed with
XChaCha20-Poly1305 and found through keyed HMAC tags, so the history page
decrypts only the rows it shows, autofill decrypts only the current site's
logins, and the files reveal no URLs, sites or usernames. Changing the
password rewraps the key without rewriting data. `--private` (or "Continue
without a profile") stores nothing.

Typing into page text fields works with or without JavaScript; forms are
submitted as real `POST`s, and logins are saved (and filled in again) only for
the same origin. `about:history` lists and searches the history.

## Plugins

A plugin is a folder in `<config>/plugins/<id>/` with `plugin.conf`
(`name`, `description`, `matches = example.com, *.org` or `*`) and
`content.js`, which runs in matching pages after `DOMContentLoaded`. Which
plugins are enabled, and the SHA-256 of their files at that moment, is stored
inside the encrypted profile. A plugin whose files change, or one that
appears without being enabled, does not run; Settings marks it and offers to
trust the new version.

## Low memory (512 MB boards)

With the memory saver on, free memory is checked every 2 s. When it runs low
the least recently used background tab is *hibernated*: its last frame is
written to an encrypted, per-session swap directory on disk and its DOM,
layout, script heap and decoded images are freed (`malloc_trim` returns the
pages to the system). Switching back shows the saved frame at once and
reloads the page behind it. Under critical pressure the glyph atlas and
background tabs' images are dropped as well.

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

JavaScript runs in a per-page QuickJS sandbox with a DOM, events, timers,
`fetch`/XHR (binary-safe), `Intl` (English), `TextEncoder`/`TextDecoder`,
`Blob`/`FileReader`, `crypto.subtle.digest`, custom elements and observers.

Not yet: audio/video (`<video>`, Media Source Extensions and codecs — so
YouTube's page and player UI load but videos do not play), WebSocket,
IndexedDB, workers, full CSS Grid, parent/child margin collapsing, text
selection in pages, a caret inside page text fields.

## Shaders

`crates/gfx/shaders` holds one GLSL source shared by every backend. The
Vulkan SPIR-V is precompiled and checked in. See `shaders/README.md` to
regenerate it.
