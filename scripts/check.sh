#!/bin/sh
# The one check command. Runs every gate; stops at the first failure.
set -eu
cd "$(dirname "$0")/.."
command -v cargo >/dev/null 2>&1 || . "$HOME/.cargo/env"
step() { printf '\n== %s ==\n' "$*"; "$@"; }
step cargo fmt --all --check
step cargo clippy --workspace --all-targets -- -D warnings
# cargo-nextest runs all test binaries at once (101 s -> ~20 s); plain cargo test if it isn't installed.
if cargo nextest --version >/dev/null 2>&1; then
  # bosun-proto's ts-rs exports write shared files and are only safe in one process: plain cargo test.
  step cargo test -p bosun-proto
  step cargo nextest run --workspace --exclude bosun-proto --no-fail-fast
  step cargo test --workspace --doc
else
  step cargo test --workspace
fi
step pnpm -r typecheck
step pnpm -r test
step pnpm --filter mobile build
printf '\ncheck: all passed\n'
