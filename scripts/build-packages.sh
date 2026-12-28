#!/usr/bin/env bash
# Build Raccoon for every supported platform and package it into ./builds:
#
#   builds/Linux/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.{AppImage,deb}
#   builds/Windows/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.exe
#   builds/Android/{x86,ARM,x86_64}/raccoon-VERSION-ARCH.apk
#
# ARM means 64-bit ARM (aarch64 / arm64) everywhere.
#
# Usage: scripts/build-packages.sh [OS[/ARCH] ...]
#   e.g. scripts/build-packages.sh               (everything)
#        scripts/build-packages.sh linux/arm android
#
# Needs: rustup, gcc + mingw-w64 (Windows x86/x86_64), mksquashfs and
# dpkg-deb (Linux), the Android SDK + NDK (Android, $ANDROID_HOME or
# ~/Android/Sdk), ImageMagick for the icon. zig and cargo-zigbuild (for the
# Linux and Windows ARM / Linux x86 cross builds) are installed into
# builds/.tools on first use. Builds/ is not tracked by git.
#
# The compiled dependencies of each target take 1-2 GB in target/ and are
# deleted once it is packaged. KEEP_TARGETS=1 keeps them, which makes the
# next build of the same package faster.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
OUT="$ROOT/builds"
TOOLS="$OUT/.tools"
WORK="$OUT/.work"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
mkdir -p "$TOOLS" "$WORK"

log() { printf '\033[1m==> %s\033[0m\n' "$*" >&2; }
skip() { printf '\033[33m--> skipped %s: %s\033[0m\n' "$1" "$2"; SKIPPED+=("$1: $2"); }
SKIPPED=()
BUILT=()

# --- which jobs --------------------------------------------------------------
ALL=(linux/x86_64 linux/x86 linux/arm windows/x86_64 windows/x86 windows/arm android/x86_64 android/x86 android/arm)
JOBS=()
if [ $# -eq 0 ]; then JOBS=("${ALL[@]}"); else
  for a in "$@"; do
    a="${a,,}"
    for j in "${ALL[@]}"; do [[ "$j" == "$a" || "$j" == "$a"/* ]] && JOBS+=("$j"); done
  done
fi
[ ${#JOBS[@]} -gt 0 ] || { echo "nothing to build for: $*"; exit 1; }

# --- tools -------------------------------------------------------------------
zig_tools() {
  if [ ! -x "$TOOLS/zigbin/zig" ]; then
    log "Installing zig into builds/.tools"
    python3 -m pip install -q --target "$TOOLS/zig" ziglang
    mkdir -p "$TOOLS/zigbin"
    ln -sf ../zig/ziglang/zig "$TOOLS/zigbin/zig"
  fi
  if [ ! -x "$TOOLS/bin/cargo-zigbuild" ]; then
    log "Installing cargo-zigbuild into builds/.tools"
    cargo install -q --root "$TOOLS" cargo-zigbuild
  fi
  export PATH="$TOOLS/zigbin:$TOOLS/bin:$PATH"
}

rust_target() { rustup target list --installed | grep -qx "$1" || rustup target add "$1"; }

icon_png() { # size -> path
  local p="$WORK/icon-$1.png"
  if [ ! "$p" -nt icon.png ]; then
    # Drop the near-transparent haze around the drawing, trim, make square.
    local t="$WORK/icon-trimmed.png" side
    convert icon.png -channel A -level 8%,100% +channel -trim +repage "$t"
    side="$(identify -format '%[fx:int(max(w,h)*1.03)]' "$t")"
    convert "$t" -background none -gravity center -extent "${side}x$side" -resize "$1x$1" -strip "$p"
  fi
  echo "$p"
}

# --- Linux -------------------------------------------------------------------
appimage_runtime() { # appimage arch -> path
  local f="$TOOLS/runtime-$1"
  if [ ! -s "$f" ]; then
    log "Downloading AppImage runtime for $1"
    curl -fsSL -o "$f" "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$1"
  fi
  echo "$f"
}

build_linux() { # arch-dir rust-target deb-arch appimage-arch
  local dir="$1" target="$2" debarch="$3" aiarch="$4"
  rust_target "$target"
  log "Linux $dir ($target)"
  zig_tools
  # Linked against glibc 2.31 so the binary runs on Debian 11 / Ubuntu 20.04
  # and older Armbian images, not just on the build machine's glibc.
  cargo zigbuild --release -p raccoon --target "$target.2.31"
  local bin="target/$target/release/raccoon" dest="$OUT/Linux/$dir" name="raccoon-$VERSION-$dir"
  mkdir -p "$dest"

  # .deb
  local deb="$WORK/deb-$dir"
  rm -rf "$deb"; mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/share/applications" \
    "$deb"/usr/share/icons/hicolor/{48x48,128x128,256x256}/apps
  install -m755 "$bin" "$deb/usr/bin/raccoon"
  install -m644 packaging/raccoon.desktop "$deb/usr/share/applications/raccoon.desktop"
  local size
  for size in 48 128 256; do
    install -m644 "$(icon_png $size)" "$deb/usr/share/icons/hicolor/${size}x$size/apps/raccoon.png"
  done
  cat > "$deb/DEBIAN/control" <<EOF
Package: raccoon
Version: $VERSION
Section: web
Priority: optional
Architecture: $debarch
Depends: libc6 (>= 2.31)
Recommends: libvpx9 | libvpx7 | libvpx6, libopus0, libasound2 | libasound2t64
Installed-Size: $(( $(stat -c %s "$bin") / 1024 ))
Maintainer: Raccoon developers <noreply@raccoon.invalid>
Homepage: https://github.com/Dev1lroot/Raccoon
Description: Independent, private, low-memory web browser
 Raccoon is a free (AGPL) web browser with its own engine, built to run
 in 512 MB of RAM. Video codecs are loaded only when media plays.
EOF
  find "$deb" -type d -exec chmod 755 {} +
  dpkg-deb --root-owner-group -Zxz --build "$deb" "$dest/$name.deb" >/dev/null

  # .AppImage = runtime + squashfs of an AppDir
  local app="$WORK/AppDir-$dir"
  rm -rf "$app"; mkdir -p "$app/usr/bin"
  install -m755 "$bin" "$app/usr/bin/raccoon"
  install -m644 packaging/raccoon.desktop "$app/raccoon.desktop"
  install -m644 "$(icon_png 256)" "$app/raccoon.png"
  ln -s raccoon.png "$app/.DirIcon"
  cat > "$app/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/raccoon" "$@"
EOF
  chmod 755 "$app/AppRun"
  local sq="$WORK/$name.squashfs"
  rm -f "$sq"
  mksquashfs "$app" "$sq" -root-owned -noappend -comp zstd -quiet >/dev/null
  cat "$(appimage_runtime "$aiarch")" "$sq" > "$dest/.$name.AppImage.new"
  chmod 755 "$dest/.$name.AppImage.new"
  # Renamed into place: the old one may be running.
  mv -f "$dest/.$name.AppImage.new" "$dest/$name.AppImage"
  rm -f "$sq"
  BUILT+=("$dest/$name.deb" "$dest/$name.AppImage")
}

# --- Windows -----------------------------------------------------------------
build_windows() { # arch-dir rust-target
  local dir="$1" target="$2"
  rust_target "$target"
  log "Windows $dir ($target)"
  case "$target" in
    *-gnullvm) zig_tools; cargo zigbuild --release -p raccoon --target "$target" ;;
    x86_64-*) command -v x86_64-w64-mingw32-gcc >/dev/null || { skip "Windows/$dir" "x86_64-w64-mingw32-gcc missing"; return; }
              cargo build --release -p raccoon --target "$target" ;;
    i686-*)   command -v i686-w64-mingw32-gcc >/dev/null || { skip "Windows/$dir" "i686-w64-mingw32-gcc missing"; return; }
              cargo build --release -p raccoon --target "$target" ;;
  esac
  local dest="$OUT/Windows/$dir"
  mkdir -p "$dest"
  cp "target/$target/release/raccoon.exe" "$dest/raccoon-$VERSION-$dir.exe"
  local strip; strip="$(command -v llvm-strip || command -v llvm-strip-18 || command -v x86_64-w64-mingw32-strip || true)"
  [ -n "$strip" ] && "$strip" --strip-debug "$dest/raccoon-$VERSION-$dir.exe"
  BUILT+=("$dest/raccoon-$VERSION-$dir.exe")
}

# --- Android -----------------------------------------------------------------
build_android() { # arch-dir rust-target abi
  local dir="$1" target="$2" abi="$3"
  local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
  local ndk="${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1)}"
  local bt; bt="$(ls -d "$sdk"/build-tools/* 2>/dev/null | sort -V | tail -1)"
  local jar; jar="$(ls -d "$sdk"/platforms/android-* 2>/dev/null | sort -V | tail -1)/android.jar"
  [ -d "$ndk" ] && [ -x "$bt/aapt" ] && [ -f "$jar" ] || { skip "Android/$dir" "Android SDK/NDK not found (set ANDROID_HOME)"; return; }
  rust_target "$target"
  log "Android $dir ($target)"
  local tc="$ndk/toolchains/llvm/prebuilt/linux-x86_64" u="${target//-/_}" U
  U="$(echo "$u" | tr a-z A-Z)"
  export "CARGO_TARGET_${U}_LINKER=$tc/bin/${target}26-clang" "CC_$u=$tc/bin/${target}26-clang" "AR_$u=$tc/bin/llvm-ar"
  cargo build --release -p raccoon --lib --target "$target"

  local w="$WORK/apk-$dir" dest="$OUT/Android/$dir" name="raccoon-$VERSION-$dir"
  rm -rf "$w"; mkdir -p "$w/lib/$abi" "$w/res/mipmap-xxxhdpi" "$dest"
  "$tc/bin/llvm-strip" -o "$w/lib/$abi/libraccoon_app.so" "target/$target/release/libraccoon_app.so"
  local code; code="$(echo "$VERSION" | awk -F. '{print $1*10000+$2*100+$3}')"
  sed -e "s/@VERSION@/$VERSION/" -e "s/@VERSION_CODE@/$code/" packaging/AndroidManifest.xml > "$w/AndroidManifest.xml"
  sed -i 's|android:label="Raccoon"|android:label="Raccoon" android:icon="@mipmap/ic_launcher"|' "$w/AndroidManifest.xml"
  cp "$(icon_png 192)" "$w/res/mipmap-xxxhdpi/ic_launcher.png"
  "$bt/aapt" package -f -M "$w/AndroidManifest.xml" -S "$w/res" -I "$jar" -F "$w/unsigned.apk" >/dev/null
  cp packaging/android/classes.dex "$w/"
  (cd "$w" && zip -q -0 unsigned.apk "lib/$abi/libraccoon_app.so" && zip -q unsigned.apk classes.dex)
  "$bt/zipalign" -f -p 4 "$w/unsigned.apk" "$w/aligned.apk"
  local ks="${RACCOON_KEYSTORE:-$HOME/.android/debug.keystore}" pass="${RACCOON_KEYSTORE_PASS:-android}"
  if [ ! -f "$ks" ]; then
    ks="$TOOLS/debug.keystore"
    [ -f "$ks" ] || keytool -genkeypair -keystore "$ks" -storepass android -keypass android -alias androiddebugkey \
      -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US" >/dev/null 2>&1
  fi
  "$bt/apksigner" sign --ks "$ks" --ks-pass "pass:$pass" --out "$dest/$name.apk" "$w/aligned.apk"
  rm -f "$dest/$name.apk.idsig"
  BUILT+=("$dest/$name.apk")
}

clean_target() { # rust-target staging-dir...
  [ -n "${KEEP_TARGETS:-}" ] && return
  rm -rf "target/${1:?}"
  shift
  local d
  for d in "$@"; do rm -rf "$WORK/${d:?}"; done
}

for j in "${JOBS[@]}"; do
  case "$j" in
    linux/x86_64)   build_linux x86_64 x86_64-unknown-linux-gnu amd64 x86_64; clean_target x86_64-unknown-linux-gnu deb-x86_64 AppDir-x86_64 ;;
    linux/x86)      build_linux x86 i686-unknown-linux-gnu i386 i686; clean_target i686-unknown-linux-gnu deb-x86 AppDir-x86 ;;
    linux/arm)      build_linux ARM aarch64-unknown-linux-gnu arm64 aarch64; clean_target aarch64-unknown-linux-gnu deb-ARM AppDir-ARM ;;
    windows/x86_64) build_windows x86_64 x86_64-pc-windows-gnu; clean_target x86_64-pc-windows-gnu ;;
    windows/x86)    build_windows x86 i686-pc-windows-gnu; clean_target i686-pc-windows-gnu ;;
    windows/arm)    build_windows ARM aarch64-pc-windows-gnullvm; clean_target aarch64-pc-windows-gnullvm ;;
    android/x86_64) build_android x86_64 x86_64-linux-android x86_64; clean_target x86_64-linux-android apk-x86_64 ;;
    android/x86)    build_android x86 i686-linux-android x86; clean_target i686-linux-android apk-x86 ;;
    android/arm)    build_android ARM aarch64-linux-android arm64-v8a; clean_target aarch64-linux-android apk-ARM ;;
  esac
done

log "Done"
# The packages of this run, one per line (read by ./build.sh).
for f in "${BUILT[@]}"; do echo "${f#$ROOT/}"; done > "$WORK/last-build.txt"
for f in "${BUILT[@]}"; do printf '  %8s  %s\n' "$(du -h "$f" | cut -f1)" "${f#$ROOT/}"; done
for s in "${SKIPPED[@]}"; do printf '  skipped  %s\n' "$s"; done
