#!/bin/sh
set -eu

binary=${TOGGL_E2E_BINARY:-}
case "$binary" in ''|/*) ;; *) binary="$PWD/$binary" ;; esac
if [ -n "$binary" ] && { [ ! -f "$binary" ] || [ ! -r "$binary" ]; }; then
    printf 'TOGGL_E2E_BINARY must point to a readable file: %s\n' "$binary" >&2
    exit 1
fi

cd "$(dirname "$0")/../.."
work_dir=$(mktemp -d "${TMPDIR:-/tmp}/toggl-cli-e2e.XXXXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [ -z "$binary" ]; then
    runtime_dir=${CARGO_TARGET_DIR:-target}
    cargo build --locked --target x86_64-unknown-linux-musl --bin toggl
    binary="$runtime_dir/x86_64-unknown-linux-musl/debug/toggl"
fi
cp "$binary" "$work_dir/toggl"
cp test/e2e/cli.py "$work_dir/cli.py"
chmod 755 "$work_dir" "$work_dir/toggl"
chmod 644 "$work_dir/cli.py"
openssl req -new -x509 -newkey rsa:2048 -nodes -days 1 \
    -subj '/CN=api.track.toggl.com' \
    -addext 'subjectAltName=DNS:api.track.toggl.com' \
    -addext 'basicConstraints=critical,CA:FALSE' \
    -keyout "$work_dir/key.pem" -out "$work_dir/cert.pem" 2>"$work_dir/openssl.log" || {
        cat "$work_dir/openssl.log" >&2
        exit 1
    }
chmod 644 "$work_dir/key.pem" "$work_dir/cert.pem"

docker run --rm --platform linux/amd64 --network none \
    --add-host api.track.toggl.com:127.0.0.1 --user 65532:65532 --cap-drop ALL \
    --read-only --tmpfs /tmp:nosuid,nodev,noexec,mode=1777 \
    --mount "type=bind,src=$work_dir,dst=/e2e,readonly" \
    python:3.13-alpine python -B /e2e/cli.py
