#!/bin/sh
# Fetch the filter lists that come with Raccoon (assets/adblock/lists.gz).
# The phishing list is not among them: its sources do not allow it.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
date +%s > "$tmp/all"
sed -n 's/^    ("\([a-z-]*\)", "\(https[^"]*\)", .*/\1 \2/p' app/src/adblock/mod.rs | grep -v '^phishing ' | while read -r id url; do
    echo "$id"
    curl -fsSL --compressed -A Mozilla/5.0 -o "$tmp/list" "$url"
    [ "$(wc -l < "$tmp/list")" -gt 100 ]
    printf '\036%s\n' "$id" >> "$tmp/all"
    # Comments go, except title and licence (and conditions).
    grep -E '^[^!]|^!#|^! (Title|Last modified|Licen[cs]e)' "$tmp/list" >> "$tmp/all"
done
gzip -9 -n -c "$tmp/all" > assets/adblock/lists.gz
ls -l assets/adblock/lists.gz
