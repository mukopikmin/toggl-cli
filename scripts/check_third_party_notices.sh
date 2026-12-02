#!/bin/sh
set -eu

case "${1:-}" in
  ""|--write) ;;
  *) echo "usage: check_third_party_notices.sh [--write]" >&2; exit 1 ;;
esac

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

if [ "${1:-}" = --write ]; then
  cp "$tmp/notices.md" THIRD_PARTY_NOTICES.md
elif ! diff -u THIRD_PARTY_NOTICES.md "$tmp/notices.md"; then
  echo "Third-party notices have changed. Run make notices and review the result." >&2
  exit 1
fi
