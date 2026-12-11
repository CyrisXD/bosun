#!/bin/sh
# The one check command. Runs every gate; stops at the first failure.
set -eu
cd "$(dirname "$0")/.."
command -v cargo >/dev/null 2>&1 || . "$HOME/.cargo/env"
step() { printf '\n== %s ==\n' "$*"; "$@"; }
step cargo fmt --all --check
step cargo clippy --workspace --all-targets -- -D warnings
step cargo test --workspace
step pnpm -r typecheck
step pnpm -r test
step pnpm --filter mobile build
printf '\ncheck: all passed\n'
