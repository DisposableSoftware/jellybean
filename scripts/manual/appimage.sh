#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim bubblewrap util-linux ffmpeg imagemagick
# Spec: PKG-1, PKG-2, PKG-4, PKG-5, PKG-6, PKG-15, PKG-16.
# Run from the repo root after `nix build .#appimage` (or with APPIMAGE=path), through
# headless.sh:  scripts/manual/headless.sh scripts/manual/appimage.sh
# Starts the AppImage with an empty environment (no Nix on PATH) in a headless sway, with
# --appimage-extract-and-run (no FUSE needed). Screenshots go to $OUT.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/home"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"

IMG=${APPIMAGE:-$(nix build .#appimage --no-link --print-out-paths)}
# NixOS with programs.appimage.binfmt hands every AppImage to appimage-run, which would
# test that instead of the image's own runtime; a copy without the AppImage magic bytes
# (offset 8) runs as the plain ELF it is.
cp "$IMG" "$T/Jellybean.AppImage"; chmod u+w "$T/Jellybean.AppImage"
printf '\0\0\0' | dd of="$T/Jellybean.AppImage" bs=1 seek=8 conv=notrunc 2>/dev/null
echo "image: $(du -h "$T/Jellybean.AppImage" | cut -f1)"

# BIN for lib.sh: the image with an empty environment, only what a session provides.
cat > "$T/run.sh" <<RUN
#!/bin/sh
exec env -i HOME=$T/home PATH=/nonexistent XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
  WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-}" DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-}" \
  XDG_CONFIG_HOME="\${XDG_CONFIG_HOME:-$T/cfg}" XDG_STATE_HOME="$T/state" \
  APPIMAGE_EXTRACT_AND_RUN=1 "$T/Jellybean.AppImage" "\$@"
RUN
chmod +x "$T/run.sh"; BIN=$T/run.sh

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")

LOG=$T/log launch "$T/cfg"
sleep 2
shot "$OUT/window.png"
check "one window (PKG-1)" 1 "$(win_count)"
check "app ID (PKG-5)" "$APP" "$(active .class)"
check "title (PKG-5)" "Jellybean" "$(active .title)"
check "config.ini on the host (PKG-5)" yes "$([ -f "$T/cfg/jellybean/config.ini" ] && echo yes)"
check "keybindings.ini on the host (PKG-5)" yes "$([ -f "$T/cfg/jellybean/keybindings.ini" ] && echo yes)"

# The app reaches the network and keeps its state on the host (PKG-5): add the fake server.
keys -k Return; sleep 0.5
keys -k Return; sleep 0.5
keys "127.0.0.1:$PORT"; keys -k Return; sleep 2
shot "$OUT/sign-in.png"
check "the server answered (PKG-1)" yes "$(grep -q 'GET /System/Info/Public' "$FAKE/log" 2>/dev/null && echo yes)"
ACC=$T/state/jellybean/accounts.ini
check "accounts.ini on the host, mode 0600 (PKG-5)" 600 "$(stat -c %a "$ACC" 2>/dev/null)"

echo "--- app output"; head -20 "$T/log"

# User namespaces off (PKG-4): bwrap --disable-userns makes unshare(CLONE_NEWUSER) fail.
out=$(env -i PATH=/nonexistent APPIMAGE_EXTRACT_AND_RUN=1 "$(command -v bwrap)" --dev-bind / / --unshare-user --disable-userns "$T/Jellybean.AppImage" 2>&1); rc=$?
check "no user namespaces: a non-zero status (PKG-4)" yes "$([ "$rc" != 0 ] && echo yes)"
check "no user namespaces: the message says what to do (PKG-4)" yes "$(grep -q "turn on unprivileged user namespaces" <<<"$out" && echo yes)"
check "no user namespaces: one line (PKG-4)" 1 "$(wc -l <<<"$out" | tr -d ' ')"

# A host with no Nix store, like SteamOS (PKG-1): /nix is hidden under a tmpfs, so the
# image's overlay mount cannot find a lower /nix/store and must fall back to a bind mount.
out=$(unshare --user --map-root-user --mount sh -c "mount -t tmpfs none /nix && APPIMAGE_EXTRACT_AND_RUN=1 exec \"$T/Jellybean.AppImage\" --version" 2>&1)
check "starts on a host with no /nix/store (PKG-1)" "jellybean $VERSION" "$out"

# Steam starts a shortcut with its overlay in LD_PRELOAD and its runtime libraries in
# LD_LIBRARY_PATH (PKG-15); the image must not load them. A broken libz.so.1 in
# LD_LIBRARY_PATH stands in for the runtime, and the real overlay is used when Steam is here.
mkdir -p "$T/badlibs"; echo "not a library" >"$T/badlibs/libz.so.1"
out=$(LD_LIBRARY_PATH="$T/badlibs" APPIMAGE_EXTRACT_AND_RUN=1 "$T/Jellybean.AppImage" --version 2>&1)
check "ignores the host's LD_LIBRARY_PATH (PKG-15)" "jellybean $VERSION" "$out"
OVERLAY=$HOME/.local/share/Steam/ubuntu12_64/gameoverlayrenderer.so
if [ -f "$OVERLAY" ]; then
  out=$(LD_PRELOAD="$OVERLAY" APPIMAGE_EXTRACT_AND_RUN=1 "$T/Jellybean.AppImage" --version 2>&1)
  check "ignores Steam's overlay in LD_PRELOAD (PKG-15)" "jellybean $VERSION" "$out"
fi


# A video plays from the image on a host with no /nix/store (PKG-16): libmpv and FFmpeg come
# from the image, over the fake server's generated clip, with software decoding and no sound
# (the headless session has no sound server, so mpv's audio goes to its null output).
kill "$PID" 2>/dev/null; sleep 1
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -t 60 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -shortest "$FAKE/video.mkv"
mkdir -p "$T/state/jellybean"
printf '[device]\nid=appimage-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$T/state/jellybean/accounts.ini"
sed -i 's|^exec env -i |exec env -i JELLYBEAN_MPV_AO=null |' "$T/run.sh"
# Hide /nix after everything that lives in it has started: unshare and sh run first, then the
# AppImage, a static ELF with its own runtime.
cat > "$T/run-nonix.sh" <<RUN
#!/bin/sh
export JELLYBEAN_MPV_AO=null HOME=$T/home XDG_CONFIG_HOME="$T/cfg3" XDG_STATE_HOME="$T/state" APPIMAGE_EXTRACT_AND_RUN=1
exec $(command -v unshare) --user --map-root-user --mount $(command -v sh) -c '$(command -v mount) -t tmpfs none /nix && exec "\$0" "\$@"' "$T/Jellybean.AppImage" "\$@"
RUN
chmod +x "$T/run-nonix.sh"
BIN=$T/run-nonix.sh LOG=$T/log-play launch "$T/cfg3"; sleep 3
keys -k Return                                       # the saved server: home
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
keys -k Return; sleep 1.5                            # the first Continue Watching card
keys -k Return                                       # Play
for _ in $(seq 100); do grep -q "GET /Videos/t0/stream" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
for _ in $(seq 15); do sleep 3; shot "$OUT/play.png"; [ "$(magick "$OUT/play.png" -format %k info:)" -gt 200 ] && break; done
check "the title was streamed from the image (PKG-16)" yes "$(grep -q 'GET /Videos/t0/stream' "$FAKE/log" && echo yes)"
colors=$(magick "$OUT/play.png" -format %k info:)
check "the video is drawn: many colours on screen (PKG-16)" yes "$([ "${colors:-0}" -gt 200 ] && echo yes)"
tail -3 "$T/log-play"
kill "$PID" 2>/dev/null; sleep 1
BIN=$T/run.sh

# Through the FUSE mount instead of extract-and-run (PKG-1, PKG-6).
kill "$PID" 2>/dev/null; sleep 1
sed -i 's/APPIMAGE_EXTRACT_AND_RUN=1 //' "$T/run.sh"
launch "$T/cfg2"; sleep 2
check "starts through the FUSE mount (PKG-1)" 1 "$(win_count)"
check "FUSE mount: app ID" "$APP" "$(active .class)"
shot "$OUT/window-fuse.png"

echo "image size: $(du -h "$T/Jellybean.AppImage" | cut -f1) (PKG-6)"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
