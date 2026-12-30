#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
src="$d/reviewed desktop"
mkdir -p "$src/bin" "$src/lib/Chausar/ui" "$src/lib/Chausar/playbooks" "$src/share/icons"
for bin in chausar chausar-desktop; do
  echo "synthetic fixture $bin" >"$src/bin/$bin"
  chmod +x "$src/bin/$bin"
done
echo "synthetic ui" >"$src/lib/Chausar/ui/index.html"
sh "$here/stage.sh" "$src" "$d/out"
cmp "$src/bin/chausar" "$d/out/bin/chausar"
test -x "$d/out/bin/chausar-desktop"
cmp "$src/lib/Chausar/ui/index.html" "$d/out/bin/../lib/Chausar/ui/index.html"
grep -Fqx "Exec=$d/out/bin/chausar-desktop %u" "$d/out/share/applications/dev.chausar.desktop.desktop"
rm "$src/bin/chausar"
if sh "$here/stage.sh" "$src" "$d/missing" 2>/dev/null; then exit 1; fi
ln -s chausar-desktop "$src/bin/chausar"
if sh "$here/stage.sh" "$src" "$d/link" 2>/dev/null; then exit 1; fi
echo 'Nix desktop staging passed'
