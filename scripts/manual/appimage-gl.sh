#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim bubblewrap util-linux ffmpeg imagemagick
# shellcheck shell=bash
# Spec: GL-20 (and GL-11, GL-17, GL-19 through the image). Run from the repo root after
# `nix build .#appimage -o result-appimage-gl` (or with APPIMAGE=path):
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 scripts/manual/headless.sh scripts/manual/appimage-gl.sh
# Runs the preview AppImage with an empty environment (bwrap --clearenv) and /nix hidden (a tmpfs over it,
# so nothing of the host's store can be used), in a headless sway, with
# --appimage-extract-and-run (no FUSE). It must start, draw home, play the test clip with the
# overlay, report to the server, and write its numbers on exit.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
rm -f "$FAKE/resume-progress"
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -map 0:v -map 1:a -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac "$FAKE/video.mkv"

IMG=${APPIMAGE:-./result-appimage-gl}
cp -L "$IMG" "$T/Jellybean-GL.AppImage"; chmod u+w "$T/Jellybean-GL.AppImage"
# NixOS hands AppImages to appimage-run; a copy without the magic bytes runs as the plain ELF.
printf '\0\0\0' | dd of="$T/Jellybean-GL.AppImage" bs=1 seek=8 conv=notrunc 2>/dev/null
echo "image: $(du -h "$T/Jellybean-GL.AppImage" | cut -f1)  sha256 $(sha256sum "$IMG" | cut -c1-16)"

cat > "$T/run.sh" <<RUN
#!/bin/sh
exec bwrap --dev-bind / / --tmpfs /nix --clearenv --setenv HOME /home --setenv PATH /nonexistent \
  --setenv XDG_RUNTIME_DIR "$XDG_RUNTIME_DIR" --setenv WAYLAND_DISPLAY "$WAYLAND_DISPLAY" \
  --setenv XDG_CONFIG_HOME "\${XDG_CONFIG_HOME}" --setenv XDG_STATE_HOME "$XDG_STATE_HOME" \
  --setenv XDG_CACHE_HOME "$XDG_CACHE_HOME" --setenv JELLYBEAN_PERF "$JELLYBEAN_PERF" \
  --setenv JELLYBEAN_MPV_AO null --setenv JELLYBEAN_MPV_LOG "${MPVLOG:-}" --setenv APPIMAGE_EXTRACT_AND_RUN 1 "$T/Jellybean-GL.AppImage" "\$@"
RUN
chmod +x "$T/run.sh"; mkdir -p "$T/home"; BIN=$T/run.sh
LOG=$T/app.log launch "$T/cfg"
wait_ev home_content || { cat "$T/app.log"; exit 1; }
sleep 2
shot "$OUT/gl-appimage-home.png"
check "one window, the app ID of the GTK build (GL-20)" "io.github.DisposableSoftware.Jellybean" "$(active .class)"
check "the same accounts.ini was used (home loaded from the saved server)" yes "$(grep -q 'GET /UserViews' "$FAKE/log" && echo yes)"
check "the GL renderer was named in the log" yes "$(grep -q ' gl ' "$LOGF" && echo yes)"
gkeys -k F3; sleep 0.6; shot "$OUT/gl-appimage-hud.png"
gkeys -k F3
gkeys -k Return; sleep 1; gkeys -k Return; wait_ev play_requested   # the title page, then Play
for _ in $(seq 60); do grep -q "GET /Videos/t0/stream" "$FAKE/log" && break; sleep 0.2; done
sleep 2   # under llvmpipe with vsync the picture goes black after about 4 s (known, see docs/release-0.8.0.md)
shot "$OUT/gl-appimage-play.png"
colors=$(magick "$OUT/gl-appimage-play.png" -format %k info:)
check "video is drawn (GL-11)" yes "$([ "${colors:-0}" -gt 300 ] && echo yes)"
check "the server was told playback began (GL-17)" yes "$(grep -q 'POST /Sessions/Playing ' "$FAKE/log" && echo yes)"
sleep 1
gkeys -k Escape; sleep 1
check "the server was told playback stopped (GL-17)" yes "$(grep -q 'POST /Sessions/Playing/Stopped' "$FAKE/log" && echo yes)"
gkeys -k Escape; sleep 1; gkeys -k Escape; sleep 0.5; gkeys -k Right; gkeys -k Return; sleep 2   # the title page, home, the quit card
check "the quit card quits (GL-15)" 0 "$(win_count)"
check "the numbers were written on exit (GL-19)" yes "$(grep -q 'frames=' "$XDG_STATE_HOME/jellybean/gl-perf.log" 2>/dev/null && echo yes)"
tail -1 "$XDG_STATE_HOME/jellybean/gl-perf.log" 2>/dev/null
echo "--- app output"; grep -vE "MESA|pci id" "$T/app.log" | tail -60; echo "--- perf"; grep -v " frame \| sample \| focus " "$LOGF" | tail -15; tail -5 "$FAKE/log" | cut -c1-120
cp "$OUT"/gl-appimage*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
