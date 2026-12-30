{
  description = "Chausar desktop packaging for Linux";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  outputs = { self, nixpkgs }:
    let
      linux = [ "x86_64-linux" "aarch64-linux" ];
      forLinux = nixpkgs.lib.genAttrs linux;
    in {
      # Caller supplies the reviewed release. The package identity includes
      # the file contents and the architecture check lives in one derivation.
      lib.desktop = { system, deb }: import ./deploy/nix {
        inherit deb;
        pkgs = nixpkgs.legacyPackages.${system};
      };
      devShells = forLinux (system: {
        default = with nixpkgs.legacyPackages.${system}; mkShell {
          packages = [ cargo rustc rustfmt clippy nodejs_24 pkg-config openssl
            sqlite gtk3 webkitgtk_4_1 libayatana-appindicator librsvg dpkg ];
        };
      });
    };
}
