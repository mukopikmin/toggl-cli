.DEFAULT_GOAL := help

VERSION ?=
TARGET ?=
ARGS ?=

.PHONY: help fmt check-fmt check-shell check-notices notices check-vuln vet test test-e2e check-build check build run release

help:
	@printf '%s\n' \
	  'make check          Run all CI checks' \
	  'make fmt            Format Rust source files' \
	  'make build          Build out/toggl' \
	  'make run ARGS="..."  Run the CLI from source' \
	  'make test           Run Rust tests' \
	  'make test-e2e       Test the release binary in Docker' \
	  'make vet            Run Clippy' \
	  'make notices        Generate THIRD_PARTY_NOTICES.md for local inspection' \
	  'make check-vuln     Audit Cargo.lock with RustSec' \
	  'make release VERSION=0.1.0 [TARGET=linux-x64]' \
	  '                    Build release archives in dist/'

fmt:
	cargo fmt --all

check-fmt:
	cargo fmt --all -- --check

check-shell:
	sh -n install.sh
	sh -n scripts/build_release.sh
	sh -n scripts/generate_third_party_notices.sh
	sh -n scripts/install-completions.sh
	sh -n test/e2e/run.sh
	bash -n src/command/completions/bash

check-notices:
	sh scripts/generate_third_party_notices.sh > /dev/null

notices:
	sh scripts/generate_third_party_notices.sh THIRD_PARTY_NOTICES.md

vet:
	cargo clippy --locked --all-targets -- -D warnings

test:
	cargo test --locked

test-e2e:
	sh test/e2e/run.sh

check-build:
	cargo build --locked --bins

check-vuln:
	cargo audit

check: check-fmt check-shell check-notices vet test check-build check-vuln

build:
	cargo build --locked --bin toggl
	mkdir -p out
	@if [ -f "$${CARGO_TARGET_DIR:-target}/debug/toggl.exe" ]; then \
	  cp "$${CARGO_TARGET_DIR:-target}/debug/toggl.exe" out/toggl.exe; \
	else \
	  cp "$${CARGO_TARGET_DIR:-target}/debug/toggl" out/toggl; \
	fi

run:
	cargo run --locked --bin toggl -- $(ARGS)

release:
	@test -n "$(VERSION)" || { echo 'Usage: make release VERSION=0.1.0 [TARGET=linux-x64]' >&2; exit 1; }
	./scripts/build_release.sh --version "$(VERSION)" $(if $(TARGET),--target "$(TARGET)")
