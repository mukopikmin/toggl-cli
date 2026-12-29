# toggl-cli

A Rust command-line tool for summarizing Toggl Track time by project and date.

## Install

On Linux (x64 or arm64) or macOS (arm64), run:

```sh
curl -fsSL https://raw.githubusercontent.com/mukopikmin/toggl-cli/main/install.sh | sh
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

GitHub Actions builds all release archives on Ubuntu. Linux x64 and arm64 use musl,
macOS arm64 uses `cargo-zigbuild` with Zig 0.16.0 and the macOS 15.5 SDK, and
Windows x64 uses MinGW-w64 with the `x86_64-pc-windows-gnu` Rust target. To build
the macOS archive locally from Linux, set `SDKROOT` to the macOS SDK directory.
On Linux arm64, install the `aarch64-unknown-linux-musl` Rust target and a musl C
toolchain, then run `make release VERSION=0.1.0 TARGET=linux-arm64`.

Release archives include a `THIRD_PARTY_NOTICES.md` generated from the locked
dependencies. Run `make notices` to generate a local copy.
