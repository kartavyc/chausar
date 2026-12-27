#!/bin/sh
# Static Linux engines for servers: x86_64 and aarch64, musl, through cargo-zigbuild and zig.
# Output: dist/chausar-<arch>-linux-musl. Tools: tools-local/bin/cargo-zigbuild (see justfile `tools`).
set -eu
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/target-linux}
export PATH="$PWD/tools-local/bin:$PATH"
command -v zig >/dev/null || { echo "zig is needed (brew install zig, or put it on PATH)"; exit 1; }
command -v cargo-zigbuild >/dev/null || { echo "run: just tools"; exit 1; }
mkdir -p dist
for arch in ${ARCHES:-x86_64 aarch64}; do
  t="$arch-unknown-linux-musl"
  rustup target add "$t" >/dev/null 2>&1 || true
  cargo zigbuild --release --locked -p chausar-cli --target "$t"
  cp "$CARGO_TARGET_DIR/$t/release/chausar" "dist/chausar-$arch-linux-musl"
  file "dist/chausar-$arch-linux-musl" 2>/dev/null || true
done
(cd dist && shasum -a 256 chausar-*-linux-musl > SHA256SUMS)
