#!/usr/bin/env bash
# Free the disk space taken by build output. Finished packages in builds/ and
# the tools in builds/.tools are kept.
#
#   scripts/clean.sh         cross targets, debug builds, scratch files and
#                            artifacts of crates that are no longer current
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
  fi
fi
find builds/.work -mindepth 1 -maxdepth 1 -type d -exec rm -rf {} + 2>/dev/null || true
after="$(du -sm . | cut -f1)"
echo "Freed $((before - after)) MB; the project now takes $after MB."
