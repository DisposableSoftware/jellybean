{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  installShellFiles,
  gtk4,
  libsoup_3,
  mpv-unwrapped,
  libglvnd,
  glib-networking,
  sdl3,
  # The experiment (spec/renderer.md): also builds and installs jellybean-gl.
  withGl ? false,
}:
let
  manifest = (lib.importTOML ../Cargo.toml).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../src
      ../data
      ../spec
      ../tools/steam-art/fonts/InterVariable.ttf
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
    installShellFiles
  ];
  buildInputs = [
    gtk4
    libsoup_3
    mpv-unwrapped
    libglvnd
    glib-networking
  ]
  ++ lib.optional withGl sdl3;
  buildFeatures = lib.optional withGl "gl";

  postInstall = ''
    install -Dm644 data/io.github.DisposableSoftware.Jellybean.desktop -t $out/share/applications
    install -Dm644 data/io.github.DisposableSoftware.Jellybean.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 data/io.github.DisposableSoftware.Jellybean.metainfo.xml -t $out/share/metainfo
    install -Dm644 data/config.example.ini data/keybindings.example.ini -t $out/share/doc/jellybean
    installManPage data/jellybean.1
  '';

  meta = {
    description = "A starting point for GTK 4 apps";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = if withGl then "jellybean-gl" else "jellybean";
  };
}
