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
        jellybean-gl = pkgs.callPackage ./nix/package.nix { withGl = true; };
      })) {
        # PKG-17: the release image is the SDL3 and OpenGL build; the GTK one is kept as Jellybean-GTK.
        x86_64-linux.appimage = nixpkgs.legacyPackages.x86_64-linux.callPackage ./nix/appimage.nix {
          jellybeanFull = self.packages.x86_64-linux.jellybean-gl;
          mkAppImage = nix-appimage.lib.x86_64-linux.mkAppImage;
          nix-appimage-src = nix-appimage;
          binary = "jellybean-gl";
        };
        x86_64-linux.appimage-gtk = nixpkgs.legacyPackages.x86_64-linux.callPackage ./nix/appimage.nix {
          jellybeanFull = self.packages.x86_64-linux.default;
          mkAppImage = nix-appimage.lib.x86_64-linux.mkAppImage;
          nix-appimage-src = nix-appimage;
          imageName = "Jellybean-GTK";
        };
      };

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
          packages = with pkgs; [
            clippy
            rustfmt
            rust-analyzer
            sdl3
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
        # PKG-8 to PKG-14: the SteamOS installer against fake Steam folders, a fake Steam
        # client and a fake GitHub on 127.0.0.1. The installer refuses anything but x86_64.
        // nixpkgs.lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "x86_64-linux") {
          steam-install =
            pkgs.runCommand "jellybean-steam-install"
              {
                nativeBuildInputs = with pkgs; [
                  (python3.withPackages (ps: [ ps.vdf ]))
                  shellcheck
                  curl
                  desktop-file-utils
                  util-linux
                ];
              }
              ''
                cp -r ${./scripts} scripts && cp -r ${./data} data
                chmod -R u+w scripts data
                bash scripts/manual/steam-install.sh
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
