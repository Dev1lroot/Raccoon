#!/usr/bin/env bash
# Interactive build: pick a platform, then an architecture ("All" builds
# every one), build the packages into ./builds, then run one or open its
# folder. The work is done by scripts/build-packages.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

# ask "Question" option... -> sets REPLY to the chosen option text
ask() {
  local q="$1"; shift
  local opts=("$@") i
  while true; do
    echo
    echo "$q"
    for i in "${!opts[@]}"; do printf '  %d) %s\n' $((i + 1)) "${opts[$i]}"; done
    read -rp "> " ans || exit 1
    if [[ "$ans" =~ ^[0-9]+$ ]] && (( ans >= 1 && ans <= ${#opts[@]} )); then
      REPLY="${opts[$((ans - 1))]}"
      return
    fi
    # Also accept the option's name.
    for i in "${opts[@]}"; do
      if [[ "${ans,,}" == "${i,,}" ]]; then REPLY="$i"; return; fi
    done
    echo "Please enter a number from 1 to ${#opts[@]}."
  done
}

ask "Which platform?" Linux Windows Android All
platform="$REPLY"
if [ "$platform" = All ]; then
  jobs=()
else
  ask "Which architecture for $platform?" x86 ARM x86_64 All
  arch="$REPLY"
  if [ "$arch" = All ]; then jobs=("${platform,,}"); else jobs=("${platform,,}/${arch,,}"); fi
fi

echo
scripts/build-packages.sh "${jobs[@]}"

list="$ROOT/builds/.work/last-build.txt"
mapfile -t built < <(grep -v '^$' "$list" 2>/dev/null || true)
if [ ${#built[@]} -eq 0 ]; then
  echo "Nothing was built."
  exit 1
fi

echo
echo "Built:"
for f in "${built[@]}"; do echo "  $f"; done

host_arch() {
  case "$(uname -m)" in
    x86_64) echo x86_64 ;; i?86) echo x86 ;; aarch64|arm64) echo ARM ;; *) uname -m ;;
  esac
}

# Run one package on this machine (or on a connected Android device).
run_pkg() {
  local f="$1" dir arch
  dir="$(basename "$(dirname "$f")")"
  case "$f" in
    *.AppImage)
      arch="$(host_arch)"
      if [ "$dir" != "$arch" ] && ! { [ "$arch" = x86_64 ] && [ "$dir" = x86 ]; }; then
        echo "This is a $dir build; this machine is $arch."; return 1
      fi
      "$f" --appimage-extract-and-run & disown ;;
    *.deb)
      echo "Install it with: sudo apt install \"$f\"" ;;
    *.exe)
      if command -v wine >/dev/null; then wine "$f" >/dev/null 2>&1 & disown
      else echo "Wine is not installed; copy the .exe to a Windows machine."; return 1; fi ;;
    *.apk)
      local adb="${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools/adb"
      command -v adb >/dev/null && adb="$(command -v adb)"
      if [ ! -x "$adb" ] || [ -z "$("$adb" devices | sed -n '2,$p' | grep -w device)" ]; then
        echo "No Android device or emulator is connected (adb devices)."; return 1
      fi
      "$adb" install -r "$f" && "$adb" shell am start -n org.raccoon.browser/android.app.NativeActivity ;;
  esac
}

open_dir() {
  local d; d="$(dirname "$1")"
  if command -v xdg-open >/dev/null; then xdg-open "$d" >/dev/null 2>&1 & disown
  else echo "$d"; fi
}

# Pick one package when several were built.
pick() {
  if [ ${#built[@]} -eq 1 ]; then REPLY="${built[0]}"; return; fi
  local names=() f
  for f in "${built[@]}"; do names+=("${f#builds/}"); done
  ask "Which one?" "${names[@]}"
  REPLY="builds/$REPLY"
}

ask "What next?" "Run it" "Open folder" "Skip"
case "$REPLY" in
  "Run it") pick; run_pkg "$ROOT/$REPLY" ;;
  "Open folder")
    mapfile -t dirs < <(for f in "${built[@]}"; do dirname "$f"; done | sort -u)
    if [ ${#dirs[@]} -gt 1 ]; then
      ask "Which folder?" "${dirs[@]#builds/}"
      d="builds/$REPLY"
    else
      d="${dirs[0]}"
    fi
    open_dir "$ROOT/$d/." ;;
  *) ;;
esac
