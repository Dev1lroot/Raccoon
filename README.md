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
| `app` | The browser itself (winit): tabs, history, address bar, input, page scripts (QuickJS sandbox per page), media playback, encrypted profiles, plugins, the memory saver and the Android entry point. |

## Building and running

Linux needs a Vulkan or OpenGL driver; the build needs no extra system libraries.

```sh
cargo run --release -p raccoon                 # unlock/create a profile, then the start page
cargo run --release -p raccoon -- --private    # no profile: nothing is written to disk
cargo run --release -p raccoon -- --profile work https://en.wikipedia.org/wiki/Raccoon
cargo run --release -p raccoon -- --screenshot out.png --width 1280 --height 800 about:test
cargo run --release -p raccoon -- --pdf out.pdf about:test
```

Environment variables:

* `RACCOON_RENDERER=vulkan|gl` forces a backend. By default Vulkan is tried first and OpenGL is the fallback.
* `RACCOON_VK_VALIDATION=1` enables Khronos validation layers when they are installed.
* `RACCOON_VK_DEVICE=<substring>` prefers a GPU whose name contains the substring.
* `RACCOON_FONT_DIR=<dir>` adds a font directory.
* `RACCOON_DUMP=1` / `RACCOON_DUMP_DL=1` dump the layout tree / display list when taking a screenshot.
* `RACCOON_CONFIG_DIR=<dir>` / `RACCOON_CACHE_DIR=<dir>` override where settings, profiles, plugins and the swap directory live.
* `RACCOON_JS_LOG=1` prints page console output, fetches (with response status) and script errors.
* `RACCOON_HTTP2=0` uses HTTP/1.1 only.
* `RACCOON_MEDIA_LOG=1` traces media: codec queries, source buffers, appends and player events.
* `RACCOON_DUMP_SCRIPTS=<dir>` saves every script a page runs (to find the source of an error).
* `RACCOON_AUDIO_DEVICE=<alsa name>` picks the sound output (default `default`); `RACCOON_NO_AUDIO=1` plays without sound.
* `RACCOON_FAKE_PRESSURE=low|critical` pretends memory is short (to test the memory saver).

## Settings (`about:settings`)

**Appearance** — System, Light or Dark. The settings cog at the right end of
the toolbar opens this page. System follows the desktop (the window system's
theme, GNOME/GTK or KDE settings, or the Windows registry). Dark also tells
sites `prefers-color-scheme: dark` (not at the Ultra privacy level), and
pages that declare `color-scheme: dark` get a dark canvas and form controls.
Open pages switch at once and their `matchMedia` listeners get `change`.

**Window** — Raccoon has no title bar of the system: the buttons for the
window are in the row of the tabs. Drag a free place of the tab strip or the
toolbar to move the window, double-click it to maximize, and drag the edges to
change the size. The tabs and the address bar can each be at the top or the
bottom, here or in the menu that a right click on the tab strip opens
(`tabs = bottom` and `address_bar = bottom` in `settings.conf`). If only the
address bar is at the top, the window's buttons are in it.

**Rendering** — Potato, Low, Medium, High, Ultra. Lower levels shrink decoded
images (256 px on Potato, which also skips images entirely), drop shadows and
gradients, use a 4 MiB instead of 16/64 MiB glyph atlas, and cap animation at
15 or 30 frames per second. Machines with 1 GB of RAM or less start on Low.
Web fonts (`@font-face`, WOFF/WOFF2/TTF/OTF) are loaded only for families a
page's styles actually use, up to 0 (Potato), 2 (Low), 6 (Medium), 12 (High)
or 24 (Ultra) font files per page; the rest fall back to system fonts.
The level also bounds video:

| Level | Largest video | Frames drawn | Compressed buffer (video + audio) | Autoplay |
|---|---|---|---|---|
| Potato | 240p | 15/s | 6 + 1 MiB | off |
| Low | 360p | 25/s | 12 + 2 MiB | on |
| Medium | 720p30 | 30/s | 32 + 4 MiB | on |
| High | 1080p60 | 60/s | 64 + 8 MiB | on |
| Ultra | 2160p60 | 60/s | 128 + 12 MiB | on |

Sites learn the limits through `MediaSource.isTypeSupported` and
`navigator.mediaCapabilities`, so players such as YouTube's pick a matching
stream instead of one the machine cannot decode.

**Privacy** — every level sends `DNT: 1` and `Sec-GPC: 1` and Raccoon has no
telemetry at all.

| Level | Adds |
|---|---|
| Regular | — |
| Enhanced (default) | Blocks known tracker/ad hosts (incl. YouTube's ad and stats endpoints), no third-party cookies, strips `utm_*`, `fbclid`, `gclid` … from navigations and redirects. |
| Strict | No cross-site `Referer`, generic `Accept-Language`, 1 ms timers. |
| Ultra | Generic Firefox-on-Windows User-Agent, fixed 1920×1080 screen, DPR 1, 4 cores / 8 GB, UTC time zone, 100 ms timers. |

**Browser identity** (about:settings) — which browser sites are told this is:
Automatic (by privacy level), Raccoon, Firefox, Chrome, Android (Chrome), or
Safari. It is separate from the privacy level: scripts, cookies and storage
keep working, so a site that only accepts well-known browsers can be given one
without giving up logins. The `User-Agent`, client hint headers (`Sec-CH-UA*`),
`navigator` and `window.chrome` always agree. For any other string set
`user_agent = custom` and `user_agent_custom = …` in `settings.conf`. A page
picks the change up when it is reloaded.

## Browsing

| Keys | |
|---|---|
| Ctrl+F, F3, Shift+F3 | Find in the page and its frames |
| Ctrl + / - / 0, Ctrl+wheel | Zoom, kept for each site until Raccoon closes |
| Ctrl+D, Ctrl+Shift+O | Bookmark the page (or click the ribbon in the address field), show bookmarks |
| Ctrl+P | Save the page as a PDF, for printing |
| Ctrl+J, Ctrl+H | Downloads (`about:downloads`), history |
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close it, open the closed one again (after a start: those of the last session) |
| Ctrl+Tab, Ctrl+1 … Ctrl+9 | Change tabs |
| Ctrl+Shift+X | AdBlock: pick something to remove from the page |

Files a server sends as attachments, or of a kind Raccoon cannot show, go to
your downloads folder, as do links with `download` and "Save link" / "Save
image" in the context menu. A download never replaces a file. File fields use
the desktop's chooser (`zenity` or `kdialog`; on Windows its own) and ask for
a path when there is none; `RACCOON_FILE_CHOOSER=<program>` replaces it. On
Android they use the system's picker; the chosen files are copied into the
app's cache until its next start.

## Connection and permissions

The shield at the left end of the address field shows how safe the connection
is: green (encrypted), grey (this computer or a built-in page), amber (parts
are not encrypted) or red (nothing is). Click it for the certificate and the
authority that issued it, the protocol and cipher, what the site uses or
tried to use, and every server the page has contacted. Permissions can be
changed there.

Sites have to ask for the camera, microphone, location, notifications and
reading the clipboard at every privacy level. Above Regular they also have to
ask for WebGL, WebGPU and WebXR, and a page whose scripts keep the processor
busy (a miner, for example) is slowed down until you allow it. "Allow" and
"Block" hold until Raccoon is closed; with a profile, "Always" keeps the
decision encrypted in the profile. Frames may only ask if the page around
them lets them.

The camera and microphone are not implemented: after "Allow" a site is told
that there is no device. The location is what you set in `settings.conf`
(`location = 52.52, 13.40`); without it sites get no location.

## Proxies

The button with the two rings, left of the settings cog, opens the proxy
panel. Click a proxy, a pool or a chain to use it for all connections; the dot
on the button is green while it works and red when it does not.

- **Proxies**: SOCKS5, SOCKS4 (as 4a) and HTTP. Type or paste one address or a
  whole list: `socks5://user:password@host:port`, or without the scheme
  `host:port`, `user:password@host:port`, `host:port:user:password` or
  `user:password:host:port`, for which the kind is chosen below the field.
  Proxies that are themselves reached by HTTPS are not supported.
- **Pools**: with a name in the second field, the addresses go to that pool. Of
  a pool one proxy is used for as long as it works, then the fastest other one,
  so that sites do not see a new address all the time.
- **Chains**: "New chain", then **+** at the proxies and pools it leads
  through, in this order. Each hop only learns the one before and after it.
- **Status**: while the panel is open, all are checked every minute, by asking
  each for a connection to `example.com:443` (nothing is sent there). A check
  goes directly to the proxy, which so sees your address, unless the proxy is
  only used further back in chains: then it goes through the hops before it.

If no proxy of a pool works, or a hop of a chain does not, pages fail to load;
nothing is ever loaded directly instead. The lists are in `proxies.conf` in the
configuration folder, also with the passwords, which are **not encrypted**
(only your user can read the file):

```
socks5://10.0.0.1:1080
[pool Home]
http://user:password@10.0.0.2:8080
[chain]
socks5://10.0.0.1:1080
pool Home
```

`proxy = custom` and `proxy_custom = socks5://10.0.0.1:1080 > pool Home` in
`settings.conf` choose what is used.

## 3D graphics

WebGL 1 and 2 use the OpenGL ES driver, WebGPU uses Vulkan (through wgpu); the
drivers are loaded when a page asks for them. Sites are not told the name of
the graphics card, and above Regular WebGPU claims only what every card has.
WebXR has "inline" sessions; headsets are not supported. Not there: WebGPU in
workers and offscreen canvases, video textures, timestamp queries.
`webgl = false` in `settings.conf` turns all of this off.

## Profiles

A profile is an encrypted container in `<config>/profiles/<name>/`. The
password unwraps (Argon2id, 32 MiB) a random master key; data is never
decrypted as a whole. History (`history.db`), saved logins / form entries
(`forms.db`), bookmarks (`bookmarks.db`) and what sites store (`sites.db`:
cookies with an expiry date, `localStorage`, IndexedDB) are separate SQLite files in which **every row** is sealed with
XChaCha20-Poly1305 and found through keyed HMAC tags, so the history page
decrypts only the rows it shows, autofill decrypts only the current site's
logins, and the files reveal no URLs, sites or usernames. Changing the
password rewraps the key without rewriting data. A site's storage is read when
it is first used; Settings can turn keeping it off, or delete it. `--private` (or "Continue
without a profile") stores nothing.

Typing into page text fields works with or without JavaScript; forms are
checked (`required`, `type=email`, `pattern` …) and submitted as real `POST`s,
with files as `multipart/form-data`, and logins are saved (and filled in again) only for
the same origin. `about:history` lists and searches the history.

## AdBlock

A plugin that comes with Raccoon. It is on from the start and needs no
profile; Settings → Plugins turns it off.

* **Lists.** EasyList, EasyPrivacy, uBlock Origin's lists and URLhaus (servers
  that spread malware) are compiled into an SQLite database
  (`<config>/adblock/filters.db`, about 12 MB) and read from there as needed,
  which costs a page about 8 MB of memory. Raccoon fetches new lists, and one
  of phishing sites, from easylist.to, ublockorigin.github.io and
  malware-filter.gitlab.io when they are older than four days, or with "Update
  lists". Those servers see your address, but not what you visit.
* **Not noticed by pages.** A blocked request gets an empty but successful
  answer, or a harmless stand-in for the script the page expects. Hidden
  elements keep their computed style and a size; nothing is added to the
  document. Injected functions look like the browser's own. A site can still
  find out, for example by asking its server whether an advertisement was shown.
* **Script injections.** The most used scriptlets of uBlock Origin (`set`,
  `aopr`, `acs`, `nostif`, `json-prune`, `no-fetch-if`, `trusted-rpnt` …; see
  `app/src/js/scriptlets.js`). Rules with others are ignored.
* **Guesses.** Pictures, videos and frames from other sites that no list knows
  are judged by size, names, link and labels. What looks like an advertisement
  is not loaded, or paused, under a cover "Blocked by AdBlock (Show)"; a click
  shows it.
* **Element picker.** Ctrl+Shift+X, the shield, or "Remove this from the page…"
  in the context menu. After a click it removes the element, then looks again
  for a few seconds for what is left there: empty frames around it, other
  layers, the veil behind a dialog, copies that a script puts back. "Still
  there", "More" and "Less" correct it by hand.
* **Dangerous sites** are not opened; a warning offers a way past it.

The shield pauses AdBlock on a site and brings back what you removed there.
Your own rules name sites, so they are kept encrypted in the profile
(`adblock.enc`); without one they last until Raccoon is closed.

`scripts/update-filters.sh` renews the lists in `assets/adblock`. Their
licenses: EasyList and EasyPrivacy GPL-3.0-or-later or CC BY-SA 3.0 (© The
EasyList authors), uBlock Origin's uAssets GPL-3.0, urlhaus-filter CC0 / MIT
with data from abuse.ch. `RACCOON_ADBLOCK_LOG=1` prints what is blocked, and
why.

## Plugins

A plugin is a folder in `<config>/plugins/<id>/` with `plugin.conf`
(`name`, `description`, `matches = example.com, *.org` or `*`) and
`content.js`, which runs in matching pages after `DOMContentLoaded`. Which
plugins are enabled, and the SHA-256 of their files at that moment, is stored
inside the encrypted profile. A plugin whose files change, or one that
appears without being enabled, does not run; Settings marks it and offers to
trust the new version.

## Video and audio

`<video>`, `<audio>` and Media Source Extensions play **WebM** (VP8/VP9 video,
Opus audio) and **MP4** (H.264, HEVC and AAC, plus AV1 at the Ultra render
level): plain files with the index at either end, fragmented MP4, and MSE
buffers carrying audio and video separately or together; **MP3** files play
too. VP9 and Opus come
from libvpx and libopus; MP3 and the MP4 codecs from the system's libavcodec
(FFmpeg, LGPL) when it is installed, and are reported as unsupported
otherwise, so sites fall back to WebM.

Captions work as in other browsers: `<track>` elements with WebVTT files,
`addTextTrack()`/`VTTCue`, `cuechange` events, and tracks in "showing" mode
drawn over the video. Players that need WebSockets (live chat, P2P loaders)
get real ones (`ws:`/`wss:`). Tested players: YouTube, Vimeo (videos without
DRM; Widevine is proprietary and not supported), hls.js, dash.js 3 and 4,
Plyr and plain `<video>` pages.

Raccoon links no codec at build time. The system's libvpx (BSD), libopus
(BSD), libavcodec (LGPL) and libasound (ALSA, LGPL-2.1, also provided by
PulseAudio and PipeWire) are opened with `dlopen` when a page first plays or
asks about media, shared by all players, and closed again when the last
player goes away. A browser that is not playing anything carries none of
them. Install them with `apt install libvpx9 libopus0 libavcodec61
libasound2` (any recent soname works).

Each player decodes on its own two threads: video (libvpx, frames converted
to RGBA at the size they are shown and updated in place in the atlas) and
audio (libopus to ALSA). The sound card paces the clock when there is one.
Compressed data behind the playhead is dropped once the buffer is full, and
`appendBuffer` then reports `QuotaExceededError` as browsers do. Frames are
not converted for hidden tabs, and a tab that is playing is only hibernated
when memory is critical. Plain files (`<video src>`) are downloaded in 512 KiB
ranges, pausing while a minute is buffered.

Without scripts, a click on a video starts or pauses it; with scripts, a
click does that on videos with the `controls` attribute (Raccoon draws no
control bar of its own yet).

**YouTube** finds MSE, picks VP9 + Opus within the render level's limits and
plays videos to the end. Search, comments, playlists and fullscreen work. It
needs about 800 MB of memory.

## Pug pages

Raccoon opens [Pug](https://pugjs.org) templates like HTML pages, with no
build step: from the disk, or from a server that sends them as `text/x-pug`.

```pug
doctype html
html
  head
    title Hello
  body
    each name in ['One', 'Two']
      p Hello, #{name}
```

- All of the language works: includes, `extends` and blocks, mixins,
  conditions, loops, code. Filters: `:markdown-it`, `:cdata`, `:verbatim`,
  `:escape`. Values given to `&attributes` are escaped, unlike in Pug.
- Template code runs before the page exists, in a JavaScript runtime of its
  own with no access to the page, network or files, for up to 3 seconds.
  Nothing passes data in: unknown names are `undefined`. Scripts for the
  page itself go in `script.` as usual. Templates without code also work with
  JavaScript turned off.
- Includes must be on the page's own site. A page from the disk can include
  other templates, but other types of files only from its own folder.
- A `.pug` file sent without a type (`application/octet-stream`) is shown, but
  its page scripts do not run, as visitors may have uploaded it. As
  `text/plain` it is shown as text.
- Set the type with `types { text/x-pug pug; }` (nginx) or
  `AddType text/x-pug .pug` (Apache). Other browsers do not read Pug.

## Separation of sites

- Scripts read other origins only if the server agrees (CORS, with preflight
  requests, checked again at every redirect).
- Cookies follow `SameSite` (`Lax` if not given), `Secure`, `HttpOnly` and the
  `__Host-`/`__Secure-` prefixes, and cannot be set for a public suffix such
  as `co.uk`.
- HTTPS pages do not load scripts, styles, fonts or data over plain HTTP.
- Storage belongs to one origin.
- Addresses of sites can be looked up encrypted, over HTTPS (DoH) or TLS
  (DoT): choose a server under Settings, Connection, or write your own into
  `settings.conf` (`dns = https://…/dns-query` or `dns = tls://…`). If it does
  not answer, the page fails; Raccoon does not fall back to unencrypted DNS.
  Names of the local network (`printer`, `nas.local`) still go to the system.
- All connections can go through Tor (it, or Tor Browser, must be running;
  `.onion` sites then open) or other proxies, see [Proxies](#proxies). The
  proxy looks up the names. Only this machine
  (`localhost`) is reached directly. Tor hides your address, but Raccoon is
  not Tor Browser: sites can still tell it from other browsers.
- With a profile, the open tabs are written down encrypted. Settings, Profile
  has a switch to open them again when the profile is unlocked; each loads when
  it is first looked at.
- The HTTP cache is kept apart by the site in the address bar, so a file one
  site made you load says nothing to another. It holds up to 32 MB in memory
  (6 MB on machines with 1 GB or less) and, with a profile that keeps site
  data, 128 MB on the disk, encrypted. Deleting site data or the history
  empties it. Audio and video are not cached.
- `Content-Security-Policy` is enforced, from headers and `<meta>`: sources
  (also after redirects), nonces, hashes, `'strict-dynamic'`, `eval`, inline
  handlers and `style=`, workers, frames, forms, `<base>`, `sandbox` and
  `upgrade-insecure-requests`. Report-only policies are told to the page and
  the console. Reports go to the site's server only at the Regular and Enhanced
  privacy levels. Not enforced: Trusted Types, and a `<meta>` added by script.
- `integrity` on scripts and style sheets is checked.
- Not there yet: a process for each site.

## Viewers and developer tools

- **JSON and Markdown** open in a viewer instead of as plain text:
  `application/json` (and `*.json` served as text) as a collapsible tree,
  `text/markdown` and `*.md` rendered. The **Raw** tab shows the text as
  received. The viewers are plain HTML and CSS, so they also work with
  JavaScript off. Try `http://ip-api.com/json`.
- **Page source**: `inspect:URL` (or `view-source:URL`), Ctrl+U, or "View
  page source" in the context menu shows the page as the server sent it,
  with line numbers and highlighting. `href` and `src` values open the
  source of what they point to. Web pages cannot open `inspect:` URLs.
- **Developer tools**: F12 (or Ctrl+Shift+I) opens a panel under the page,
  as in Firefox:
  - **Code**: the live DOM as a tree (Ctrl+Shift+C). "Inspect" in the
    context menu opens it at the element you clicked.
  - **Console**: the page's messages and uncaught errors, and a prompt that
    runs JavaScript in the page (Ctrl+Shift+K). Up and Down go through what
    you typed before.
  - **Requests**: everything the page loaded, with status, type, size and
    time. Click a row for the full URL and details.

  Drag the panel's top edge to resize it. The panel is drawn by the browser
  itself, so it adds no document or script engine. Each tab keeps its last
  500 console messages and requests, so opening the panel after a page
  loaded still shows them.

## Low memory (512 MB boards)

With the memory saver on, free memory is checked every 2 s. When it runs low
the least recently used background tab is *hibernated*: its last frame is
written to an encrypted, per-session swap directory on disk and its DOM,
layout, script heap and decoded images are freed (`malloc_trim` returns the
pages to the system). Switching back shows the saved frame at once and
reloads the page behind it. Under critical pressure the glyph atlas and
background tabs' images are dropped as well.

Shortcuts: `Ctrl+L` address bar, `Ctrl+T` / `Ctrl+W` open/close tab,
`Ctrl+Tab` next tab, `Ctrl+R` / `F5` reload (`Ctrl+Shift+R`: without the cache), `Alt+←/→` back/forward,
middle-click or `Ctrl+click` opens a link in a new tab, and
`Space` / `PgUp` / `PgDn` / `Home` / `End` scroll.

### Packages for every platform

Run `./build.sh`: it asks for a platform and an architecture ("All" builds
every one), builds, lists the packages, and offers to run one or open its
folder. It calls `scripts/build-packages.sh`, which you can also run
directly (no questions). Both cross-compile from Linux and put the packages
in `builds/` (not tracked by git):

```
builds/Linux/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.{AppImage,deb}
builds/Windows/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.exe
builds/Android/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.apk
```

`ARM` is 64-bit ARM (aarch64 / arm64). Pass `OS` or `OS/ARCH` to build only
some of them, for example `scripts/build-packages.sh linux/arm android`.

- **Linux:** built against glibc 2.31, so the same binary runs on Debian 11,
  Ubuntu 20.04 and older Armbian images. The `.deb` recommends libvpx, Opus
  and ALSA for media; they are loaded only when something plays. Windows plays
  through winmm and Android through AAudio.
- **Windows:** a single `.exe` that only needs DLLs Windows ships with.
- **Android:** an `.apk` per ABI (API 26+, GLES 3): native code behind a small
  Java activity (`packaging/android`), signed with
  `~/.android/debug.keystore` unless `RACCOON_KEYSTORE` /
  `RACCOON_KEYSTORE_PASS` name a release key.

Needs rustup, gcc and mingw-w64, `mksquashfs`, `dpkg-deb`, ImageMagick, and
the Android SDK + NDK (`ANDROID_HOME`, default `~/Android/Sdk`). zig and
cargo-zigbuild, used for the ARM and 32-bit cross builds, are installed into
`builds/.tools` on first use.

A plain native build is still `cargo build --release -p raccoon`.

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

CSS animations and transitions, `element.animate()` and their events. What
only changes how a box is painted (`transform`, `opacity`, colours, shadows,
filters) is updated in the existing boxes without a new layout; other
properties go through restyling and layout. Nothing is repainted for
animations outside the viewport, background tabs do not animate, and frames
are spaced so that animations take at most half of the tab's thread.
Filtered images change in small steps, and the insides of inline SVG do not
animate.

JavaScript runs in a per-page QuickJS sandbox with a DOM, events, timers,
`fetch`/XHR (binary-safe), `Intl` (English), `TextEncoder`/`TextDecoder`,
`Blob`/`FileReader`, `BroadcastChannel`, custom elements and observers.
`crypto.subtle` has SHA, HMAC, AES-GCM/CBC/CTR, PBKDF2, HKDF, RSA
(PKCS #1 v1.5, PSS, OAEP), and ECDSA and ECDH on P-256 and P-384. `integrity` on scripts and style sheets is checked.

Media: `<video>`/`<audio>` and Media Source Extensions with WebM (VP8, VP9,
Opus); see *Video and audio*. Ogg (Vorbis, Opus, FLAC) and WAV files play too.

Web Audio (`AudioContext`, `OfflineAudioContext`): all nodes, parameter
automation, `decodeAudioData`, `ScriptProcessorNode` and `AudioWorklet`. Sound
starts with the first click or key press on the page. Limits: worklets run on
the page's thread, so heavy ones can stutter; the HRTF panning model sounds
like `equalpower`; `WaveShaperNode` does not oversample; there are no
microphone streams. The sample rate a page sees is always 48 kHz, whatever the
sound card.

Frames (`<iframe>`) run in a thread and script sandbox of their own, with
`postMessage`, `sandbox`, `X-Frame-Options`/`frame-ancestors` and storage kept
apart for each site around them. The widgets of reCAPTCHA, hCaptcha and
Cloudflare Turnstile work with their public test keys. Whether a real check
lets you through is up to the service, which also looks at the address and at
how unusual the browser is.

WebAssembly runs in an interpreter (wasmi): safe and small, but much slower
than a compiler, and without threads or exceptions.

Not yet: service workers, HTTP/3, camera and microphone capture, headsets.

## Shaders

`crates/gfx/shaders` holds one GLSL source shared by every backend. The
Vulkan SPIR-V is precompiled and checked in. See `shaders/README.md` to
regenerate it.
