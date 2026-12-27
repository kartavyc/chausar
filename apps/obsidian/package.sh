#!/bin/sh
# Obsidian loads a single CommonJS entry point. Use the tools already installed for the UI.
set -eu
cd "$(dirname "$0")"
out=../../dist/obsidian/chausar-chat
mkdir -p "$out"
../../ui/node_modules/.bin/rolldown main.js --external obsidian --platform node --format cjs --file "$out/main.js"
cp manifest.json styles.css "$out/"
node --check "$out/main.js"
