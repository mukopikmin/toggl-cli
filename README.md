# toggl-cli

A Rust command-line tool for summarizing Toggl Track time by project and date.

## Install

Use the installer to download the latest stable release on Linux (x64 or arm64)
or macOS (arm64).

```sh
curl -fsSL https://raw.githubusercontent.com/mukopikmin/toggl-cli/main/install.sh | sh
```

If the latest stable release does not include a Linux arm64 archive, use the
nightly build once its Linux arm64 archive is available.

```sh
curl -fsSL https://raw.githubusercontent.com/mukopikmin/toggl-cli/main/install.sh | sh -s -- --nightly
```

Add `$HOME/.local/bin` to your `PATH` if needed. On Windows x64, download the
archive from [GitHub Releases](https://github.com/mukopikmin/toggl-cli/releases).

The installer also sets up completion for Bash, Zsh, and Fish. Run
`toggl completion <shell>` to print a completion script. Completion includes template
subcommands and summary options. When completing a comma-separated `--fields`
list, the shell suggests only fields you have not selected yet.

## Quick start

Run `toggl init` to enter your Toggl Track workspace ID, API token, and time
zone. This creates `~/.config/toggl-cli/config.toml`.

To view a summary for the last seven days, including today, run:

```sh
toggl summary --days 7 --format table
```

Use `toggl summary --month this` to summarize the current month from its first
through its last day. The configured time zone determines which month is
current, with the system time zone as the default. Use
`toggl summary --month 2026-05` to select a specific month.

Run `toggl --help` to list commands. Add `--help` to a command to see its
arguments, options, and accepted values, such as `toggl summary --help` or
`toggl project list --help`. Run `toggl update` to update a release binary.

## Development

Install Make, a C compiler, and Rustup. The toolchain is pinned in
[`rust-toolchain.toml`](rust-toolchain.toml). Run `make build` to build `out/toggl`.

```sh
cargo install --locked cargo-about --version 0.9.3 --features cli
cargo install --locked cargo-audit --version 0.23.0
make check
```

`make test-e2e` uses Docker and OpenSSL to test a Linux x64 release binary
against a local mock API. Install the `x86_64-unknown-linux-musl` Rust target and
a musl C toolchain to build it locally, or set `TOGGL_E2E_BINARY` to a prebuilt
binary.

GitHub Actions builds all release archives on Ubuntu x64. Linux x64 and arm64
use musl. Linux arm64 and macOS arm64 use `cargo-zigbuild` with Zig 0.16.0.
Windows x64 uses MinGW-w64 with the `x86_64-pc-windows-gnu` Rust target. To build
the macOS archive locally from Linux, set `SDKROOT` to the macOS 15.5 SDK directory.

To build the Linux arm64 archive, install the `aarch64-unknown-linux-musl` Rust
target. On Linux x64, install Zig and `cargo-zigbuild`. On Linux arm64, install
a musl C toolchain. Then run `make release VERSION=0.1.0 TARGET=linux-arm64`.

Release archives include a `THIRD_PARTY_NOTICES.md` generated from the locked
dependencies. Run `make notices` to generate a local copy.
