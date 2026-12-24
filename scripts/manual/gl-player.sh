#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-11. Plays a generated clip from the fake server through libmpv's OpenGL render API
# in the SDL window's own GL context, with the UI overlay drawn over the same frame.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-player.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
rm -f "$FAKE/resume-progress"
export JELLYBEAN_MPV_AO=null
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -map 0:v -map 1:a -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac "$FAKE/video.mkv"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Return; sleep 1                # the first Continue Watching card: its page
shot "$OUT/gl-player-0-title.png"
gkeys -k Return                        # Play
wait_ev play_requested
for _ in $(seq 50); do grep -q "GET /Videos/t0/stream" "$FAKE/log" && break; sleep 0.2; done
sleep 3
shot "$OUT/gl-player-1.png"
colors=$(magick "$OUT/gl-player-1.png" -format %k info:)
check "the server was asked to stream the title" yes "$(grep -q 'GET /Videos/t0/stream' "$FAKE/log" && echo yes)"
check "the token went in a header, not the URL" 0 "$(grep -c 'api_key\|[?&]Token=' "$FAKE/log")"
check "video is drawn: many colours on screen (GL-11)" yes "$([ "${colors:-0}" -gt 300 ] && echo yes)"
sleep 5
shot "$OUT/gl-player-2.png"
gkeys -k space; sleep 0.6
check "a pause is reported as progress (GL-17)" yes "$(grep -q "POST /Sessions/Playing/Progress" "$FAKE/log" && echo yes)"
shot "$OUT/gl-player-paused.png"
gkeys -k Escape; sleep 1
shot "$OUT/gl-player-back.png"
cp "$OUT"/gl-player*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
echo "renderer: $(grep " gl " "$LOGF" | cut -d" " -f3-)"
echo "--- app.log"; grep -vE "^AV:|MESA|pci id" "$T/app.log" | sed -n "100,400p"; echo "--- perf"; grep -v " frame \| sample " "$LOGF" | tail -30; cat "$FAKE/log" | tail -8
exit $FAILS
