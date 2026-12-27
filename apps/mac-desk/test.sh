#!/bin/sh
set -eu
cd "$(dirname "$0")"
out="$(cd ../.. && pwd)/dist/mac-desk"
mkdir -p "$out"
swiftc -module-cache-path "${SWIFT_MODULE_CACHE_PATH:-$out/Modules}" -swift-version 5 -target "$(uname -m)-apple-macos14" Desk.swift Events.swift Personal.swift Tests.swift PersonalTests.swift -o "$out/desk-tests"
"$out/desk-tests"
