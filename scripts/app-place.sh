#!/bin/sh
# Which build the launcher opens. A new one waits in dist/desktop/next until somebody has checked it
# (the engine's tests on that commit, and the app opened once on a throwaway home), and it is never
# put under an app that is open: then it takes its place when Chausar is opened next.
#   scripts/app-place.sh <Chausar.app> <commit>    a new build: waits, not checked
#   scripts/app-place.sh --checked                 it is good: use it, now or at the next start
#   scripts/app-place.sh                           what the launcher calls: a checked one that waits
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
dist="$root/dist/desktop"
next="$dist/next"
if [ $# -ge 2 ]; then
  rm -rf "$next"
  mkdir -p "$next"
  cp -R "$1" "$next/Chausar.app"
  echo "$2" > "$next/built-from.txt"
  echo "The build $2 waits in dist/desktop/next. After checking it: scripts/app-place.sh --checked"
  [ -d "$dist/Chausar.app" ] || touch "$next/checked" # the first build on this computer
fi
[ "${1:-}" != --checked ] || [ ! -f "$next/built-from.txt" ] || touch "$next/checked"
[ -f "$next/checked" ] || exit 0
if pgrep -f "^$dist/Chausar.app/Contents/MacOS/chausar-desktop" >/dev/null; then
  echo "Chausar is open, so the new build $(cat "$next/built-from.txt") is used when it is opened next."
  exit 0
fi
rm -rf "$dist/Chausar.app"
mv "$next/Chausar.app" "$dist/Chausar.app"
mv "$next/built-from.txt" "$dist/built-from.txt"
rm -rf "$next"
echo "dist/desktop/Chausar.app is built from $(cat "$dist/built-from.txt")"
