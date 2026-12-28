# Raccoon: notes for Claude

## Builds

- Packages go to `./builds/` (gitignored):
  `builds/{Linux,Windows,Android}/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.{AppImage,deb,exe,apk}`.
  `ARM` means 64-bit ARM (aarch64 / arm64).
- `./build.sh` is the interactive menu (platform, then architecture, both
  with "All"). It then lists the packages and offers to run one or open its
  folder.
- `scripts/build-packages.sh [OS[/ARCH] ...]` does the actual work and runs
  without questions (for scripts and CI).
- Cross tools (zig, cargo-zigbuild, AppImage runtimes, debug keystore) live in
  `builds/.tools`; scratch files in `builds/.work`.
- Linux binaries are linked against glibc 2.31 via zig so they run on old
  Armbian. Windows ARM uses `aarch64-pc-windows-gnullvm` via zig. Android uses
  the NDK in `~/Android/Sdk` and signs with `~/.android/debug.keystore`.
- QuickJS bindings for cross targets are bundled in
  `vendor/rquickjs-sys/src/bindings/` (see `vendor/rquickjs-sys/RACCOON.md`).
- Plain dev build: `cargo build --release -p raccoon` -> `target/release/raccoon`.
- `target/` grows without limit (cargo keeps every old artifact; it once reached
  22 GB). `scripts/clean.sh` trims it, `scripts/clean.sh --all` empties it.
  `build-packages.sh` deletes a cross target's output after packaging unless
  `KEEP_TARGETS=1`. Prefer `--release`: debug builds are another 4 GB.
- Never put build output in `/tmp` or the session scratchpad: `/tmp` is a tmpfs,
  so it uses up RAM and swap (old Rust builds there once took over 10 GB).
  This covers `CARGO_TARGET_DIR`, `--target-dir`, and git worktrees or source
  copies that get built. Use the default `target/`; if a separate one is really
  needed (other flags, a baseline to compare), use `target/alt-NAME` with an
  absolute path, and delete it when done. The scratchpad is for small files
  such as screenshots and logs.

## Workflow

- Commit and push to the current branch after every verified step, without
  asking. Commit messages end with the Co-Authored-By line.
- Run `cargo test --release --workspace` before committing.

## Testing

- Headless: `./target/release/raccoon --screenshot out.png --width W --height H URL`
  (`RACCOON_SETTLE_MS`, `RACCOON_JS_LOG=1`, `RACCOON_MEDIA_LOG=1`,
  `RACCOON_DEBUG_EVAL=<js>` logs the result of JS run in the page).
- GUI tests run on the Xvfb display `:99`; always unset `WAYLAND_DISPLAY` so no
  window opens on the user's desktop:
  `env -u WAYLAND_DISPLAY DISPLAY=:99 RACCOON_RENDERER=gl LIBGL_ALWAYS_SOFTWARE=1 RACCOON_AUDIO_DEVICE=null ./target/release/raccoon ...`
- AdBlock: `RACCOON_ADBLOCK_LOG=1` prints each blocked request with its rule.
  The lists exempt `127.0.0.1` and `localhost` from generic hiding, so test
  pages there need rules of their own. If a site breaks, compare with
  `adblock = false` in the `settings.conf` of another `RACCOON_CONFIG_DIR`.
- Android: the AVD `Medium_Phone_API_36` can be started with
  `-no-window -read-only` so its saved state is not changed.
  If adb says "unauthorized", make a fresh AVD under `target/alt-NAME` with
  `ANDROID_AVD_HOME` (first boot takes about 2.5 minutes).
- After changing `packaging/android/RaccoonActivity.java`, run
  `scripts/android-dex.sh` (updates the checked-in `classes.dex`).
- Stop only processes you started, by PID.

## Constraints

- Target: 512 MB RAM (Armbian). Codec and audio libraries are `dlopen`ed only
  while media plays; avoid loading fonts or libraries eagerly.
- License: AGPL-3.0-or-later; dependencies must be AGPL-compatible.
