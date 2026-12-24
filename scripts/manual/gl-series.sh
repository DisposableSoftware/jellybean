#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-16, GL-15, GL-42. A collection opens as a grid, a series opens its page and a season its episodes as a grid
# (no sort bar), an episode opens its page and plays, `back` goes one step at a time, and the quit card quits.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-series.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup none 0 0
touch "$FAKE/boxset"; rm -f "$FAKE/resume-progress"
export JELLYBEAN_MPV_AO=null
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -map 0:v -map 1:a -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac "$FAKE/video.mkv"
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Down -k Down -k Down -k Right -k Return; wait_ev library_content; sleep 1
shot "$OUT/gl-series-library.png"
check "the first item is the collection" "library card 0 top 0" "$(focus)"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-series-collection.png"
check "the collection was read from its own parent (GL-16)" yes "$(grep -q 'parentId=box1' "$FAKE/log" && echo yes)"
gkeys -k Escape; sleep 0.8
check "back returns to the library grid" "library card 0 top 0" "$(focus)"
gkeys -k Down -k Down; gkeys -k Right -k Right -k Right -k Right -k Right
check "Severance is the nineteenth card, in the third row" "library card 19 top 1" "$(focus)"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-series-page.png"
check "a series opens its page with the seasons (GL-42)" "title season 0" "$(focus)"
check "the seasons were read" yes "$(grep -q 'GET /Shows/s1/Seasons' "$FAKE/log" && echo yes)"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-series-episodes.png"
check "a season opens its episodes (GL-16)" yes "$(grep -q 'GET /Shows/s1/Episodes' "$FAKE/log" && echo yes)"
gkeys -k Down; check "five episodes in one row of seven: down stays" "library card 0 top 0" "$(focus)"
gkeys -k Right -k Right -k Return; sleep 1.2
check "an episode opens its title page (GL-40)" "title button 0" "$(focus)"
shot "$OUT/gl-series-episode-page.png"
gkeys -k Return
for _ in $(seq 60); do grep -q "GET /Videos/" "$FAKE/log" && break; sleep 0.2; done
sleep 3
shot "$OUT/gl-series-play.png"
check "the episode streamed (GL-16)" yes "$(grep -q 'GET /Videos/e13/stream' "$FAKE/log" && echo yes)"
gkeys -k Escape; sleep 1
check "back from the player returns to the title page" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back from the page returns to the episodes" "library card 2 top 0" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back from the episodes returns to the series page (GL-42)" "title season 0" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back from the series page returns to the library" "library card 19 top 1" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back from the library returns to home" "home 3 1" "$(focus)"
gkeys -k Escape; sleep 0.5
check "back on home opens the quit card (GL-15)" "quit card 0" "$(focus)"
gkeys -k Right; check "right picks Quit" "quit card 1" "$(focus)"
shot "$OUT/gl-series-quit.png"
gkeys -k Return; sleep 1.5
check "Quit closes the window (GL-15)" 0 "$(win_count)"
cp "$OUT"/gl-series*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
