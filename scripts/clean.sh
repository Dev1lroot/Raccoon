#!/usr/bin/env bash
# Free the disk space taken by build output. Finished packages in builds/ and
# the tools in builds/.tools are kept.
#
#   scripts/clean.sh         cross targets, debug builds, scratch files and
#                            old copies of artifacts
#   scripts/clean.sh --all   all of target/ (the next build starts from zero)
#
# Cargo never deletes old artifacts: every changed dependency or feature set
# leaves another copy behind, so target/ grows for as long as it is used.
set -euo pipefail
cd "$(dirname "$0")/.."
before="$(du -sm . | cut -f1)"
if [ "${1:-}" = "--all" ]; then
  rm -rf target
else
  rm -rf target/debug target/alt-* target/*-linux-* target/*-windows-*
  # Not used by any build for a week.
  if [ -d target/release ]; then
    find target/release/deps target/release/examples -maxdepth 1 -type f -mtime +7 -atime +7 -delete 2>/dev/null || true
    # Raccoon's own crates and tests leave a copy with every change. Of each
    # name the newest two stay (a program and its unit tests share a name).
    find target/release/deps -maxdepth 1 -type f \( -name '*raccoon*' -o ! -name '*.*' \) -printf '%T@ %f\n' | sort -rn |
      awk '{ name = $2; sub(/-[0-9a-f]{16}/, "", name); if (++n[name] > 2) print $2 }' |
      while read -r f; do rm -f "target/release/deps/$f"; done
  fi
fi
find builds/.work -mindepth 1 -maxdepth 1 -type d -exec rm -rf {} + 2>/dev/null || true
after="$(du -sm . | cut -f1)"
echo "Freed $((before - after)) MB; the project now takes $after MB."
