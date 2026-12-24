#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-40, GL-41, BRW-4, BRW-7, BRW-9, BRW-15. The title page: Resume and Play from the
# start, the options list (Mark as watched / unwatched, a failure), a poster page for an item
# with no backdrop, `back`.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-title.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Return; sleep 1.2
shot "$OUT/gl-title-resume.png"
check "accept on a Continue Watching card opens its page (GL-40)" "title button 0" "$(focus)"
check "no request to play yet" 0 "$(grep -c 'PlaybackInfo' "$FAKE/log")"
gkeys -k Down; check "down reaches Play from the start" "title button 1" "$(focus)"
gkeys -k Down; check "down at the last button reaches the cast row (GL-101)" "title cast 0" "$(focus)"
gkeys -k Up; check "up leaves it for the last button" "title button 1" "$(focus)"
gkeys -k Up
gkeys -k o; sleep 0.5
check "options opens the list (GL-41)" "title menu 0" "$(focus)"
shot "$OUT/gl-title-options.png"
gkeys -k Down; check "down reaches Cancel" "title menu 1" "$(focus)"
gkeys -k Escape; sleep 0.4
check "back closes the list and stays on the page" "title button 0" "$(focus)"
gkeys -k o; gkeys -k Return; sleep 1
check "Mark as watched is a POST (BRW-9)" yes "$(grep -q 'POST /UserPlayedItems/t0' "$FAKE/log" && echo yes)"
shot "$OUT/gl-title-watched.png"
gkeys -k o; gkeys -k Return; sleep 1
check "Mark as unwatched is a DELETE (BRW-9)" yes "$(grep -q 'DELETE /UserPlayedItems/t0' "$FAKE/log" && echo yes)"
touch "$FAKE/fail-played"
gkeys -k o; gkeys -k Return; sleep 1
shot "$OUT/gl-title-failed.png"
check "a failure leaves the page where it was" "title button 0" "$(focus)"
rm -f "$FAKE/fail-played"
gkeys -k Escape; sleep 0.6
check "back returns to home" "home 0 0" "$(focus)"
gkeys -k Down -k Right; sleep 0.4
check "the second Next Up card is Fargo, which has no backdrop" "home 1 1" "$(focus)"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-title-poster.png"
gkeys -k Return; wait_ev play_requested; sleep 3
shot "$OUT/gl-title-play.png"
check "Play starts the player (GL-40)" yes "$(grep -q 'POST /Items/t5/PlaybackInfo' "$FAKE/log" && echo yes)"
gkeys -k Escape; sleep 1.5
check "back from the player returns to the page" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.6
check "and back to home" "home 1 1" "$(focus)"
exit $FAILS
