# Package the desktop and engine from one reviewed Debian build. Nix copies
# the supplied local file into the store and includes it in derivation identity.
{ deb, pkgs ? import <nixpkgs> {} }:
let
  inherit (pkgs) lib stdenv;
  architecture = if stdenv.hostPlatform.isAarch64 then "arm64" else "amd64";
in
assert stdenv.hostPlatform.isLinux;
assert stdenv.hostPlatform.isAarch64 || stdenv.hostPlatform.isx86_64;
stdenv.mkDerivation {
  pname = "chausar-desktop";
  version = (builtins.fromJSON (builtins.readFile ../../apps/desktop/src-tauri/tauri.conf.json)).version;
  src = builtins.path { path = deb; name = "chausar.deb"; };
  nativeBuildInputs = with pkgs; [ dpkg autoPatchelfHook wrapGAppsHook3 ];
  buildInputs = with pkgs; [
    gtk3 glib glib-networking webkitgtk_4_1 libsoup_3 libayatana-appindicator
    librsvg openssl alsa-lib libxdo stdenv.cc.cc.lib
  ];
  dontWrapGApps = true;
  dontStrip = true;
  dontBuild = true;
  unpackPhase = ''
    test "$(dpkg-deb --field "$src" Architecture)" = "${architecture}"
    test "$(dpkg-deb --field "$src" Version)" = "$version"
    dpkg-deb --extract "$src" unpacked
  '';
  installPhase = ''
    runHook preInstall
    sh ${./stage.sh} "$PWD/unpacked/usr" "$out"
    runHook postInstall
  '';
  preFixup = ''
    wrapGApp "$out/bin/chausar-desktop" \
      --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ pkgs.libayatana-appindicator ]}
  '';
  meta = {
    description = "Chausar desktop with its matching local engine";
    mainProgram = "chausar-desktop";
    license = lib.licenses.agpl3Only;
    platforms = [ "x86_64-linux" "aarch64-linux" ];
  };
}
