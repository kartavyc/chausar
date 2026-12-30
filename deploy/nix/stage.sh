#!/bin/sh
# Tauri places the sidecar beside the native executable. Retain the same
# relative layout when the package moves from /usr into the Nix store.
set -eu
src=$1
out=$2
for part in bin/chausar bin/chausar-desktop lib/Chausar/ui/index.html; do
  test -s "$src/$part" && test ! -L "$src/$part" || {
    echo "Incomplete Chausar package. Missing regular $part" >&2
    exit 1
  }
done
test -x "$src/bin/chausar" && test -x "$src/bin/chausar-desktop" || exit 1
test -d "$src/lib/Chausar/playbooks"
mkdir -p "$out/bin" "$out/lib" "$out/share/applications"
cp "$src/bin/chausar" "$src/bin/chausar-desktop" "$out/bin/"
cp -R "$src/lib/Chausar" "$out/lib/"
cp -R "$src/share/icons" "$out/share/"
cat >"$out/share/applications/dev.chausar.desktop.desktop" <<DESKTOP
[Desktop Entry]
Name=Chausar
Type=Application
Exec=$out/bin/chausar-desktop %u
Icon=chausar-desktop
Terminal=false
Categories=Office;
MimeType=x-scheme-handler/chausar;
DESKTOP
