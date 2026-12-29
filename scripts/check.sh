#!/bin/bash
# Runs all quality gates (server, cli, gui), stops on first failure.

set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --quiet

# the gui crate needs gui/dist, so the frontend is built first
if [ ! -d gui/node_modules ]; then
    npm --prefix gui ci
fi
npm --prefix gui run check
npm --prefix gui run test
npm --prefix gui run build
cargo clippy -p spt-gui --all-targets -- -D warnings
cargo test -p spt-gui --quiet
