#!/bin/sh
set -eu
usage() { echo "usage: build_release.sh [--version] VERSION [--target linux-x64|linux-arm64|darwin-arm64|windows-x64]" >&2; }
sha256_file() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | awk '{print $1}'; else echo "required command not found: sha256sum or shasum" >&2; exit 1; fi; }
requested_version=""
selected_targets=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || { echo "Missing value for --version." >&2; exit 1; }
      requested_version=$2; shift 2 ;;
    --target)
      [ "$#" -ge 2 ] || { echo "Missing value for --target." >&2; exit 1; }
      case "$2" in linux-x64|linux-arm64|darwin-arm64|windows-x64) ;; *) echo "Unknown target: $2. Expected one of: linux-x64, linux-arm64, darwin-arm64, windows-x64" >&2; exit 1;; esac
      selected_targets="$selected_targets $2"; shift 2 ;;
    --*) echo "Unknown option: $1" >&2; usage; exit 1 ;;
    *) [ -z "$requested_version" ] || { echo "Unexpected argument: $1" >&2; usage; exit 1; }; requested_version=$1; shift ;;
  esac
done
[ -n "$requested_version" ] || { echo "Missing --version <version> for release archive names." >&2; exit 1; }
version="$requested_version"
if [ "$requested_version" = nightly ]; then
  commit_timestamp="$(git show -s --format=%ct HEAD)"
  commit_sha="$(git rev-parse --verify HEAD)"
  if commit_day="$(date -u -d "@$commit_timestamp" +%Y%m%d 2>/dev/null)"; then :; else commit_day="$(date -u -r "$commit_timestamp" +%Y%m%d)"; fi
  version="nightly-${commit_day}-$(printf '%s' "$commit_sha" | cut -c1-7)"
fi
if ! printf '%s\n' "$version" | grep -Eq '^([0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?|nightly-[0-9]{8}-[0-9a-f]{7})$'; then echo "Invalid version: $version" >&2; exit 1; fi
case " $selected_targets " in "  "|*" linux-x64 "*|*" linux-arm64 "*|*" darwin-arm64 "*) command -v tar >/dev/null 2>&1 || { echo "Missing required archive command: tar" >&2; exit 1; };; esac

mkdir -p dist
dist_dir="$(pwd)/dist"
work_dir="$(mktemp -d "${TMPDIR:-/tmp}/toggl-cli-release.XXXXXX")"
trap 'rm -rf "$work_dir"' EXIT HUP INT TERM
sh scripts/generate_third_party_notices.sh "$work_dir/THIRD_PARTY_NOTICES.md"
stage="$work_dir/stage"
: > dist/checksums.txt
host="$(rustc -vV | sed -n 's/^host: //p')"
build_dir="${CARGO_TARGET_DIR:-target}"
for spec in darwin-arm64:aarch64-apple-darwin linux-x64:x86_64-unknown-linux-musl linux-arm64:aarch64-unknown-linux-musl windows-x64:x86_64-pc-windows-msvc; do
  target=${spec%%:*}
  if [ -n "$selected_targets" ]; then case " $selected_targets " in *" $target "*) ;; *) continue;; esac; fi
  triple=${spec#*:}
  cargo_command=build
  emulator=""
  case "$target:$host" in
    linux-arm64:x86_64-*-linux-*)
      cargo_command=zigbuild
      emulator="$(command -v qemu-aarch64 || true)"
      ;;
    darwin-arm64:*-linux-*)
      cargo_command=zigbuild
      export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
      ;;
    windows-x64:*-linux-*)
      triple=x86_64-pc-windows-gnu
      export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER:-x86_64-w64-mingw32-gcc}"
      if ! command -v zip >/dev/null 2>&1; then
        echo 'Missing required archive command: zip' >&2
        exit 1
      fi
      ;;
  esac
  root="toggl-cli-v${version}-${target}"; [ "$requested_version" = nightly ] && root="toggl-cli-nightly-${target}"
  rm -f "dist/$root.tar.gz" "dist/$root.tar.gz.sha256" "dist/$root.zip" "dist/$root.zip.sha256"
  mkdir -p "$stage/$root"
  binary=toggl; [ "$target" = windows-x64 ] && binary=toggl.exe
  TOGGL_VERSION=$version cargo "$cargo_command" --locked --release --target "$triple" --target-dir "$build_dir" --bin toggl
  cp "$build_dir/$triple/release/$binary" "$stage/$root/$binary"
  cp README.md "$work_dir/THIRD_PARTY_NOTICES.md" scripts/install-completions.sh "$stage/$root/"
  mkdir -p "$stage/$root/completions"
  cp src/command/completions/* "$stage/$root/completions/"
  [ ! -f LICENSE ] || cp LICENSE "$stage/$root/LICENSE"
  if [ -n "$emulator" ] || [ "$triple" = "$host" ] || { [ "$target" = linux-x64 ] && [ "$host" = x86_64-unknown-linux-gnu ]; } || { [ "$target" = linux-arm64 ] && [ "$host" = aarch64-unknown-linux-gnu ]; }; then
    set -- "$stage/$root/$binary"
    if [ -n "$emulator" ]; then set -- "$emulator" "$@"; fi
    test "$("$@" --version)" = "$version"
    for shell in bash zsh fish; do
      "$@" completion "$shell" > "$stage/completion"
      cmp "$stage/completion" "$stage/$root/completions/$shell"
    done
  fi
  if [ "$target" = windows-x64 ]; then
    archive="$root.zip"
    if command -v zip >/dev/null 2>&1; then
      (cd "$stage" && zip -qr "$dist_dir/$archive" "$root")
    else
      TOGGL_ARCHIVE_ROOT="$(cygpath -w "$stage/$root")" \
      TOGGL_ARCHIVE_PATH="$(cygpath -w "$dist_dir/$archive")" \
        powershell.exe -NoProfile -NonInteractive -Command \
        '$ErrorActionPreference = "Stop"; Compress-Archive -LiteralPath $env:TOGGL_ARCHIVE_ROOT -DestinationPath $env:TOGGL_ARCHIVE_PATH'
    fi
  else
    archive="$root.tar.gz"
    tar -C "$stage" -czf "dist/$archive" "$root"
  fi
  rm -rf "$stage"
  checksum="$(sha256_file "dist/$archive")"
  printf '%s\n' "$checksum" > "dist/$archive.sha256"
  printf '%s  %s\n' "$checksum" "$archive" >> dist/checksums.txt
done
