#!/bin/sh
# Regenerate the TypeScript contracts from the Rust operations.
set -e
cd "$(dirname "$0")/.."
cargo run -q -p chausar-cli -- contracts ui/src/contracts.ts
