#!/bin/sh
set -eu
cd "$(dirname "$0")"
out="$(cd ../.. && pwd)/dist/mac-planner"
app="$out/Chausar Mac Planner.app"
exe="$app/Contents/MacOS/MacPlanner"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
plutil -lint "$app/Contents/Info.plist"
swiftc -module-cache-path "${SWIFT_MODULE_CACHE_PATH:-$out/Modules}" -swift-version 5 -target "$(uname -m)-apple-macos14" -O Planner.swift Mac.swift -o "$exe"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
node -e 'const fs = require("node:fs")
const server = {command: process.argv[1],args:[]}
fs.writeFileSync(process.argv[2], JSON.stringify({mcpServers: {"Mac Planner":server}}, null, 2))' "$exe" "$out/planner.json"
echo "In Connections → MCP tools, import $out/planner.json"
