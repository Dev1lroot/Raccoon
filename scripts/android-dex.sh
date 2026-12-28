#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Compiles packaging/android/RaccoonActivity.java into classes.dex, which is
# checked in so that packaging needs no Java compiler. Needs a JDK and the
# Android SDK.
set -euo pipefail
cd "$(dirname "$0")/../packaging/android"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
bt="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)"
jar="$sdk/platforms/android-34/android.jar"
[ -f "$jar" ] || jar="$(ls -d "$sdk"/platforms/android-* | sort -V | tail -1)/android.jar"
w="$(mktemp -d)"
trap 'rm -rf "$w"' EXIT
javac -Xlint:-options -source 11 -target 11 -classpath "$jar" -d "$w" RaccoonActivity.java
"$bt/d8" --release --min-api 26 --lib "$jar" --output "$w" $(find "$w" -name '*.class')
cp "$w/classes.dex" classes.dex
ls -l classes.dex
