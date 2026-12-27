#!/bin/sh
# Assemble local Linux release candidates from a committed UI and the checksummed Linux engines.
# Does not connect to any server. Usage: scripts/server-pack.sh path/to/built/ui
set -eu
cd "$(dirname "$0")/.."
ui=${1:-ui/dist}
test -s "$ui/index.html" || { echo "Build the web interface first." >&2; exit 1; }
test -d "$ui/assets"
test -z "$(find "$ui" -type l -print -quit)" || { echo "Unexpected link in built app." >&2; exit 1; }
(cd dist && shasum -a 256 -c SHA256SUMS)
rev=$(git rev-parse --short HEAD)
out="dist/server-$rev"
test ! -e "$out" || { echo "$out already exists" >&2; exit 1; }
stage=$(mktemp -d "dist/.server.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/out" "$stage/source"
git archive HEAD -- deploy playbooks LICENSE THIRD_PARTY.md | tar -xf - -C "$stage/source"
for arch in x86_64 aarch64; do
  name="chausar-$rev-$arch"
  folder="$stage/$name"
  case "$arch" in x86_64) kind=x86-64;; aarch64) kind=aarch64;; esac
  file "dist/chausar-$arch-linux-musl" | grep -Eq "ELF 64-bit.*$kind.*statically linked"
  mkdir "$folder"
  cp "dist/chausar-$arch-linux-musl" "$folder/chausar"
  cp "$stage/source/deploy/"* "$stage/source/LICENSE" "$stage/source/THIRD_PARTY.md" "$folder/"
  cp -R "$stage/source/playbooks" "$folder/playbooks"
  cp -R "$ui" "$folder/ui"
  printf '%s\n' "$rev" >"$folder/source.txt"
  (cd "$folder" && find . -type f ! -name files.sha256 -print0 | xargs -0 shasum -a 256 > files.sha256 && shasum -a 256 -c files.sha256 >/dev/null)
  COPYFILE_DISABLE=1 tar -czf "$stage/out/$name.tar.gz" -C "$stage" "$name"
done
(cd "$stage/out" && shasum -a 256 ./*.tar.gz > SHA256SUMS)
mv "$stage/out" "$out"
echo "$out"
