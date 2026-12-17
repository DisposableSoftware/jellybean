{
  description = "Jellybean — a starting point for GTK 4 apps";

  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";

  # PKG-3: bundles the package and its closure into an AppImage.
  inputs.nix-appimage = {
    url = "github:ralismark/nix-appimage";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    {
      self,
      nixpkgs,
      nix-appimage,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = nixpkgs.lib.recursiveUpdate (forAll (pkgs: {
        default = pkgs.callPackage ./nix/package.nix { };
      })) {
        x86_64-linux.appimage = nixpkgs.legacyPackages.x86_64-linux.callPackage ./nix/appimage.nix {
          jellybeanFull = self.packages.x86_64-linux.default;
          mkAppImage = nix-appimage.lib.x86_64-linux.mkAppImage;
          nix-appimage-src = nix-appimage;
        };
      };

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
          packages = with pkgs; [
            clippy
            rustfmt
            rust-analyzer
          ];
          shellHook = ''
            export GIO_EXTRA_MODULES=${pkgs.glib-networking}/lib/gio/modules
          '';
        };
      });

      # INT-24: `nix flake check` runs the tests (by building the package), clippy and rustfmt.
      checks = forAll (
        pkgs:
        let
          pkg = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        in
        {
          tests = pkg;
          clippy = pkg.overrideAttrs (old: {
            pname = "jellybean-clippy";
            nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.clippy ];
            buildPhase = "cargo clippy --all-targets --offline -- -D warnings";
            doCheck = false;
            installPhase = "touch $out";
            postInstall = "";
            dontFixup = true;
          });
          fmt = pkgs.runCommand "jellybean-fmt" { nativeBuildInputs = [ pkgs.rustfmt ]; } ''
            cd ${./.}
            rustfmt --check --edition 2024 src/main.rs
            touch $out
          '';
        }
      );

      formatter = forAll (pkgs: pkgs.nixfmt);

      overlays.default = final: _: { jellybean = final.callPackage ./nix/package.nix { }; };

      nixosModules.default = import ./nix/nixos-module.nix self;
      homeManagerModules.default = import ./nix/hm-module.nix self;
    };
}
