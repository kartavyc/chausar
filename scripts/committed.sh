#!/bin/sh
# Builds exactly what is committed, in a folder of its own. Several people share this checkout, so a
# file someone forgot to add still builds here and nowhere else. One run at a time; others wait.
#   scripts/committed.sh                            does it build, and do the screens type-check
#   scripts/committed.sh contracts                  also refresh ui/src/contracts.ts from it
#   scripts/committed.sh test -p chausar-engine     also run these tests on it
set -eu
root=$(git rev-parse --show-toplevel)
into="$root/target/committed"
lock="$into/lock"
mkdir -p "$into"
until mkdir "$lock" 2>/dev/null; do
  pid=$(cat "$lock/pid" 2>/dev/null || true)
  if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then rm -rf "$lock"; continue; fi
  echo "Waiting for another run to finish (process ${pid:-unknown})." >&2
  sleep 10
done
echo $$ > "$lock/pid"
trap 'rm -rf "$lock"' EXIT
trap 'exit 1' INT TERM

# Others commit while this builds, so hold on to the commit it started from.
commit=$(git -C "$root" rev-parse HEAD)
# Extract from scratch, even after a failed build. A commit timestamp can
# move backwards, or make a docs-only change invalidate the whole workspace.
incoming="$lock/incoming"
mkdir "$incoming"
git -C "$root" archive "$commit" > "$lock/source.tar"
tar -xm -C "$incoming" < "$lock/source.tar"
if [ -d "$into/src" ] && [ ! -L "$into/src" ] && [ -f "$incoming/scripts/reuse-build-times.py" ] &&
   command -v python3 >/dev/null; then
  (cd "$incoming" && python3 -IB scripts/reuse-build-times.py "$into/src" .)
fi
rm -rf "$into/src"
mv "$incoming" "$into/src"
rm "$lock/source.tar"
cd "$into/src"
export CARGO_TARGET_DIR="$into/target"
cargo check --workspace --all-targets --locked --quiet
if [ "${1:-}" = contracts ]; then
  cargo run --quiet --locked -p chausar-cli -- contracts ui/src/contracts.ts
  # Only over the version this commit had: someone may have refreshed it meanwhile.
  if git -C "$root" diff --quiet "$commit" -- ui/src/contracts.ts; then
    cp ui/src/contracts.ts "$root/ui/src/contracts.ts"
  else
    echo "ui/src/contracts.ts changed while this ran, so it was left alone. Run this again." >&2
  fi
fi
if [ -d "$root/ui/node_modules" ]; then
  ln -s "$root/ui/node_modules" ui/node_modules
  (cd ui && npx tsc --noEmit)
  screens="and its screens type-check"
else
  screens="(screens not checked: run npm ci in ui)"
fi
if [ "${1:-}" = test ]; then shift; cargo test --locked "$@"; fi
echo "The committed code builds $screens: $(git -C "$root" log -1 --format='%h %s' "$commit")"
