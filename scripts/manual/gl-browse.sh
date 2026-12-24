#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-6, GL-7, GL-8, GL-9, GL-10. Real key presses (wtype) into jellybean-gl: focus moves
# along and between the home rows, opens a library, moves down through it (whole-row
# snapping, read from the app's own focus log), up into the Sort/Order/Show bar, changes the
# sort, and prints the key-to-frame time of each press.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-browse.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 20 10
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
check "home starts on the first Continue Watching card" "" "$(focus)"
gkeys -k Right; check "right moves along the row (GL-7)" "home 0 1" "$(focus)"
gkeys -k Left -k Left; check "left at the start of a row stays (focus is never lost)" "home 0 0" "$(focus)"
gkeys -k Down; check "down goes to the next row (GL-7)" "home 1 0" "$(focus)"
gkeys -k Right -k Right; gkeys -k Up; check "up from the third card of Next Up lands on the card above it" "home 0 2" "$(focus)"
gkeys -k Down -k Down -k Down -k Down; check "down past the last row stays on the last row" "home 3 3" "$(focus)"
shot "$OUT/gl-browse-home-libs.png"
gkeys -k Return; wait_ev library_content; sleep 1.5
check "a library opens on its first card" "library card 0 top 0" "$(focus)"
shot "$OUT/gl-browse-library.png"
cols=7
for i in 1 2 3; do gkeys -k Down; done
check "three downs: card 21 and the view scrolled so row 3 is the last whole row (BRW-17)" "library card 21 top 2" "$(focus)"
shot "$OUT/gl-browse-library-row3.png"
gkeys -k Up; check "up: row 2 is still in view, no scroll" "library card 14 top 2" "$(focus)"
gkeys -k Up; check "up to the first visible row: top stays" "library card 7 top 1" "$(focus)"
gkeys -k Up -k Up; check "up from row 0 reaches the bar" "library bar 0 top 0" "$(focus)"
gkeys -k Right -k Right; check "the bar moves along its three buttons" "library bar 2 top 0" "$(focus)"
shot "$OUT/gl-browse-bar.png"
gkeys -k Return; sleep 1
shot "$OUT/gl-browse-show.png"
gkeys -k Left -k Left -k Return; sleep 1
shot "$OUT/gl-browse-sort.png"
check "the sort reached the server" yes "$(grep -q 'sortBy=DateCreated' "$FAKE/log" && echo yes)"
gkeys -k Down; check "down from the bar lands in the first row, under the button (GL-7)" yes "$(focus | grep -qE "^library card [0-6] top 0$" && echo yes)"
for _ in $(seq 40); do wtype -d 30 -k Shift_L -k Down; done; sleep 1
echo "last: $(focus)"
for _ in $(seq 40); do wtype -d 30 -k Shift_L -k Up; done; sleep 1
shot "$OUT/gl-browse-after.png"
awk '$2=="key_to_frame"{print $3}' "$LOGF" | sort -n >"$T/k2f"; n=$(wc -l <"$T/k2f")
echo "key_to_frame n=$n median=$(awk -v n=$n 'NR==int((n+1)/2){print}' "$T/k2f") p95=$(awk -v n=$n 'NR==int(n*0.95)+1{print}' "$T/k2f") max=$(tail -1 "$T/k2f")"
gkeys -k Escape; check "back returns to home, to the library it came from" "home 3 3" "$(focus)"
cp "$OUT"/gl-browse*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
