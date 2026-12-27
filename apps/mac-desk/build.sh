#!/bin/sh
set -eu
cd "$(dirname "$0")"
out="$(cd ../.. && pwd)/dist/mac-desk"
app="$out/Chausar Mac Desk.app"
exe="$app/Contents/MacOS/MacDesk"
mkdir -p "$app/Contents/MacOS"
mkdir -p "$app/Contents/Resources"
for helper in Mail Notes; do
  osacompile -o "$app/Contents/Resources/$helper.scpt" "$helper.applescript"
done
cp Info.plist "$app/Contents/"
plutil -lint "$app/Contents/Info.plist"
swiftc -module-cache-path "${SWIFT_MODULE_CACHE_PATH:-$out/Modules}" -swift-version 5 -target "$(uname -m)-apple-macos14" -O Desk.swift Events.swift Personal.swift Messages.swift Location.swift Mac.swift -o "$exe"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
node -e 'const fs = require("node:fs")
const server = {command: process.argv[1],args:[]}
fs.writeFileSync(process.argv[2], JSON.stringify({mcpServers: {"Mac Desk":server}}, null, 2))' "$exe" "$out/desk.json"
echo "In Connections → MCP tools, import $out/desk.json"
