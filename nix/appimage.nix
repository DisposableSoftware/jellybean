{
  lib,
  runCommand,
  writeShellScript,
  desktop-file-utils,
  appstream,
  mesa,
  libglvnd,
  pkgsStatic,
  nix-appimage-src,
  gtk4,
  jellybeanFull,
  mkAppImage,
  # The GL preview (spec/renderer.md, GL-20) is the same image around another binary.
  binary ? "jellybean",
  imageName ? "Jellybean",
}:
let
  # GTK's own media backend pulls GStreamer, Python, FFmpeg and more (about 300 MB) for
  # a feature Jellybean does not use: playback goes through libmpv.
  gtk4-lean = gtk4.overrideAttrs (old: {
    buildInputs = lib.filter (p: !(lib.hasPrefix "gst" (p.pname or ""))) old.buildInputs;
    propagatedBuildInputs = lib.filter (p: !(lib.hasPrefix "gst" (p.pname or ""))) (
      old.propagatedBuildInputs or [ ]
    );
    mesonFlags = (old.mesonFlags or [ ]) ++ [ "-Dmedia-gstreamer=disabled" ];
  });
  jellybean = jellybeanFull.override { gtk4 = gtk4-lean; };
  version = jellybean.version;
  id = "io.github.DisposableSoftware.Jellybean";

  # PKG-3: the build fails when the desktop entry or the metainfo does not validate.
  validated =
    runCommand "jellybean-validated"
      {
        nativeBuildInputs = [
          desktop-file-utils
          appstream
        ];
      }
      ''
        desktop-file-validate ${jellybean}/share/applications/${id}.desktop
        appstreamcli validate --no-net ${jellybean}/share/metainfo/${id}.metainfo.xml
        touch $out
      '';

  # PKG-4: the stock AppRun says only "cannot unshare" when user namespaces are off. The
  # same program, built from the same source, with a message that says what to do.
  apprun = pkgsStatic.runCommandCC "AppRun" { } ''
    mkdir -p $out/mountroot
    sed 's|"cannot unshare"|"cannot create a user namespace (turn on unprivileged user namespaces: kernel.unprivileged_userns_clone=1 and user.max_user_namespaces above 0)"|' \
      ${nix-appimage-src}/appruns/userns-chroot/main.c > main.c
    grep -q "cannot create a user namespace" main.c
    # Upstream binds $APPDIR/nix (not $APPDIR/nix/store) onto /nix/store when the overlay mount
    # fails, which it always does on a host with no /nix/store, such as SteamOS: the entry point
    # is then not found. Bind the store itself.
    sed -i 's|strprintf("%s/nix", appdir)|strprintf("%s/nix/store", appdir)|' main.c
    grep -q 'nix_from = strprintf("%s/nix/store", appdir)' main.c
    # Steam sets LD_PRELOAD (its overlay) and LD_LIBRARY_PATH (its runtime) for the games it
    # starts. The image has its own libraries, so the host's must not reach them.
    sed -i 's|^\texecv(exe, argv);|\tunsetenv("LD_PRELOAD");\n\tunsetenv("LD_LIBRARY_PATH");\n\texecv(exe, argv);|' main.c
    grep -q 'unsetenv("LD_PRELOAD")' main.c
    $CC main.c -o $out/AppRun
  '';

  # PKG-2: Mesa comes from the image, never from the host. The Nix OpenGL stack cannot
  # use the host's drivers, so every path Mesa and libglvnd search points into the store.
  launcher = writeShellScript "jellybean-appimage" ''
    export LIBGL_DRIVERS_PATH=${mesa}/lib/dri
    export __EGL_VENDOR_LIBRARY_FILENAMES=${mesa}/share/glvnd/egl_vendor.d/50_mesa.json
    export GBM_BACKENDS_PATH=${mesa}/lib/gbm
    export LIBVA_DRIVERS_PATH=${mesa}/lib/dri
    # GtkGLArea (the video) is never asked to draw under GTK's Vulkan renderer on software Vulkan
    # (lavapipe); the GL renderer shares libmpv's own GL path, on the GPU and in software.
    export GSK_RENDERER=ngl
    export VK_DRIVER_FILES=${mesa}/share/vulkan/icd.d/radeon_icd.x86_64.json:${mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json
    export LD_LIBRARY_PATH=${mesa}/lib:${libglvnd}/lib''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}
    exec ${jellybean}/bin/${binary} "$@"
  '';
in
(mkAppImage {
  program = "${launcher}";
  name = "${imageName}-${version}-x86_64.AppImage";
  inherit apprun;
  squashfsArgs = [
    "-comp"
    "zstd"
    "-Xcompression-level"
    "19"
    "-b"
    "1M"
  ];
}).overrideAttrs
  (old: {
    passthru = (old.passthru or { }) // {
      inherit validated;
    };
    buildCommand = ''
      test -e ${validated}
      ${old.buildCommand}
    '';
  })
