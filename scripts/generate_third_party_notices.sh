#!/bin/sh
set -eu

if [ "$#" -gt 1 ]; then
  echo "usage: generate_third_party_notices.sh [OUTPUT]" >&2
  exit 1
fi

tmp="$(mktemp -d)"
trap 'rm -f "$tmp/raw.md" "$tmp/notices.md"; rmdir "$tmp"' EXIT HUP INT TERM

cargo fetch --locked
cargo about generate --locked --offline --fail scripts/notices.hbs -o "$tmp/raw.md"
# Normalize line endings and trailing whitespace in upstream license files.
awk '{
  sub(/[[:space:]]+$/, "")
  if ($0 == "") {
    blank++
    next
  }
  for (; blank > 0; blank--) print ""
  print
}' "$tmp/raw.md" > "$tmp/notices.md"

if [ "$#" -eq 1 ]; then
  cp "$tmp/notices.md" "$1"
else
  cat "$tmp/notices.md"
fi
