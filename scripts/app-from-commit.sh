#!/bin/sh
# Builds the desktop app from exactly what is committed, whatever is open in the working folder, and
# puts it in dist/desktop. Uses the packages already installed here; installs nothing.
#   scripts/app-from-commit.sh           the .app
#   BUNDLES=app,dmg scripts/app-from-commit.sh
set -eu
root=$(git rev-parse --show-toplevel)
commit=$(git -C "$root" rev-parse --short HEAD)
src="$root/target/app/src"
for d in ui apps/desktop; do
  [ -d "$root/$d/node_modules" ] || { echo "Run npm ci in $d first." >&2; exit 1; }
done
rm -rf "$src"
mkdir -p "$src" "$root/target-desktop"
git -C "$root" archive HEAD | tar -x -C "$src"
ln -s "$root/ui/node_modules" "$src/ui/node_modules"
ln -s "$root/apps/desktop/node_modules" "$src/apps/desktop/node_modules"
ln -s "$root/target-desktop" "$src/target-desktop"
if [ -d "$root/tools-local/ffmpeg" ]; then
  export CHAUSAR_VIDEO_DIR="${CHAUSAR_VIDEO_DIR:-$root/tools-local/ffmpeg}"
fi
CHAUSAR_WHISPER="${CHAUSAR_WHISPER:-$root/tools-local/whisper}" CHAUSAR_COMMIT="$commit" CARGO_TARGET_DIR="$root/target-desktop" BUNDLES="${BUNDLES:-app}" "$src/scripts/desktop.sh"
"$root/scripts/app-place.sh" "$src/dist/desktop/Chausar.app" "$commit"
cp "$src"/dist/desktop/*.dmg "$root/dist/desktop/" 2>/dev/null || true
