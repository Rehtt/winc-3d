#!/usr/bin/env bash
set -euo pipefail

cargo clippy --locked --release --all-targets --target "$1" -- -D warnings
cargo test --locked --release --target "$1"
cargo build --locked --release --target "$1"
