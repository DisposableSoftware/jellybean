#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-106 to GL-109. The `More Like This` row of a title page. Opens a movie, goes Down
# through the buttons and the cast row to the similar row, moves along it, opens a card (its
# page and its own request), and `back` (the same card, no new request). Then an empty answer, a
# failing one, an answer with the item itself and other kinds in it, a title with no cast, a
# series page and an episode page (no row), and a slow server for the posters. Screenshots are
# for looking at.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-similar.sh
#   HEADLESS_RES=3840x2160 HEADLESS_SCALE=2 ...
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup none 0 0
rm -f "$FAKE/resume-progress"
export JELLYBEAN_GL_FRAMES=1
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
reqs() { grep -c -E "$1" "$FAKE/log"; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5; tag=$(size | tr " " x)

echo "-- a movie with twelve similar titles"
gkeys -k Return; sleep 1.5
check "accept on a Continue Watching card opens its page" "title button 0" "$(focus)"
check "the page asks for similar titles once, at open (GL-106)" 1 "$(reqs 'GET /Items/t0/Similar\?userId=U1&limit=20&fields=Overview ')"
shot "$OUT/gl-similar-title-$tag.png"
gkeys -k Down; check "down reaches the cast row (GL-101)" "title cast 0" "$(focus)"
gkeys -k Right -k Right; check "right in the cast" "title cast 2" "$(focus)"
gkeys -k Down; check "down from the cast reaches the similar row (GL-108)" "title similar 0" "$(focus)"
wait_anim; sleep 0.8
shot "$OUT/gl-similar-row-$tag.png"
gkeys -k Right -k Right -k Right; check "right moves along the row" "title similar 3" "$(focus)"
gkeys -k Left; check "left moves back" "title similar 2" "$(focus)"
for _ in $(seq 12); do gkeys -k Right; done
check "the row ends at its twelfth card" "title similar 11" "$(focus)"
wait_anim; sleep 0.5
shot "$OUT/gl-similar-end-$tag.png"
for _ in $(seq 9); do gkeys -k Left; done
check "left to the third card" "title similar 2" "$(focus)"
gkeys -k Down; check "down on the row does nothing" "title similar 2" "$(focus)"
gkeys -k Up; check "up returns to the cast card that was left (GL-108)" "title cast 2" "$(focus)"
gkeys -k Down; check "down comes back to the card that was left" "title similar 2" "$(focus)"
wait_anim

gkeys -k Return; sleep 1.5
check "accept opens the card's page, a title (GL-108)" "title button 0" "$(focus)"
check "one more request for the item" 1 "$(reqs 'GET /Items/t3\?userId')"
check "and one for its similar titles, not for the first again" 1 "$(reqs 'GET /Items/t3/Similar')"
check "the first page asked once only" 1 "$(reqs 'GET /Items/t0/Similar')"
shot "$OUT/gl-similar-opened-$tag.png"
before=$(reqs 'GET ')
gkeys -k Escape; sleep 0.6
check "back restores the same card (GL-108)" "title similar 2" "$(focus)"
check "back asks for nothing (GL-106)" "$before" "$(reqs 'GET ')"
wait_anim; shot "$OUT/gl-similar-back-$tag.png"
gkeys -k Escape; sleep 0.6
check "back to home" "home 0 0" "$(focus)"
gkeys -k Return; sleep 1.5
check "opening the page again asks again (GL-106, no cache)" 2 "$(reqs 'GET /Items/t0/Similar')"
gkeys -k Escape; sleep 0.5

echo "-- an empty answer, a failing one"
echo empty >"$FAKE/similar"
gkeys -k Return; sleep 1.5
gkeys -k Down; check "the cast row is reached" "title cast 0" "$(focus)"
gkeys -k Down; check "nothing below it when the list is empty (GL-106)" "title cast 0" "$(focus)"
wait_anim; shot "$OUT/gl-similar-empty-$tag.png"
gkeys -k Up; check "up still works" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.5
echo error >"$FAKE/similar"
gkeys -k Return; sleep 1.5
gkeys -k Down -k Down; check "a failed request shows no row and does not block the page" "title cast 0" "$(focus)"
check "the failure is logged (GL-106)" 1 "$(grep -c 'jellybean-gl: similar titles of t0' "$T/app.log")"
gkeys -k Up; gkeys -k Return; sleep 1
check "the page still plays (accept on Play leaves the page)" yes "$([ "$(focus)" != 'title button 0' ] && echo yes || echo no)"
gkeys -k Escape; sleep 0.8
[ "$(focus)" = "title button 0" ] || gkeys -k Escape
sleep 0.5
gkeys -k Escape; sleep 0.5
check "back to home" "home 0 0" "$(focus)"

echo "-- the item itself, a person, an episode, a repeat, an audio item"
echo self >"$FAKE/similar"
gkeys -k Return; sleep 1.5
gkeys -k Down -k Down; check "two good titles are left (GL-106)" "title similar 0" "$(focus)"
gkeys -k Right -k Right -k Right; check "and no more" "title similar 1" "$(focus)"
wait_anim; shot "$OUT/gl-similar-self-$tag.png"
gkeys -k Escape; sleep 0.5
rm -f "$FAKE/similar"

echo "-- a title with no people"
gkeys -k Down -k Right -k Right -k Return; sleep 1.5
check "Gattaca opens" "title button 0" "$(focus)"
gkeys -k Down; check "with no cast row, down from the button enters the similar row (GL-107)" "title similar 0" "$(focus)"
wait_anim; sleep 0.6
shot "$OUT/gl-similar-nocast-$tag.png"
gkeys -k Up; check "up returns to the button" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.5

echo "-- a series and an episode"
gkeys -k Down -k Down -k Return; wait_ev library_content; sleep 1
gkeys -k Down -k Down -k Right -k Right -k Right -k Right; sleep 0.3
gkeys -k Return; sleep 1.8
check "Severance opens its page" "title button 0" "$(focus)"
check "the series page asks for similar titles too" 1 "$(reqs 'GET /Items/s1/Similar')"
gkeys -k Down -k Down; check "seasons, then the cast" "title cast 0" "$(focus)"
gkeys -k Down; check "then the similar row (GL-108)" "title similar 0" "$(focus)"
wait_anim; sleep 0.6; shot "$OUT/gl-similar-series-$tag.png"
gkeys -k Right; gkeys -k Up -k Up; check "up twice returns to the seasons" "title season 0" "$(focus)"
gkeys -k Return; sleep 1.5
gkeys -k Down -k Return; sleep 1.5
check "an episode opens its page" "title button 0" "$(focus)"
n=$(reqs 'Similar')
gkeys -k Down; check "its cast row is reachable" "title cast 0" "$(focus)"
gkeys -k Down; check "an episode has no similar row (GL-106)" "title cast 0" "$(focus)"
check "and made no such request" "$n" "$(reqs 'Similar')"
gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5
check "back to home" "home 3 3" "$(focus)"

echo "-- posters come in without a key, with a slow server (GL-109)"
echo 700 >"$FAKE/poster-latency"
kill "$PID"; sleep 1; rm -rf "$T/cache"/*
LOG=$T/app2.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content 2; sleep 6
gkeys -k Return; sleep 1.5
gkeys -k Down -k Down
sleep 6
check "the row is focused" "title similar 0" "$(focus)"
shot "$OUT/gl-similar-slow-$tag.png"
flat=$(magick "$OUT/gl-similar-slow-$tag.png" -fuzz 0.5% -fill black -opaque "#29293a" -fill white +opaque "#29293a" -format "%[fx:(1-mean)*100]" info:)
check "no placeholder box is left in the row (GL-109)" yes "$(awk -v f="$flat" 'BEGIN{print (f<0.3)?"yes":"no"}')"
check "pictures were drawn after the page opened, with no key after Down" yes "$(awk '$2=="title_open"{o=1;c=0} o&&$2=="image_shown"{c++} END{print (c>=3)?"yes":"no"}' "$LOGF")"
f0=$(grep -c " frame " "$LOGF"); sleep 2; f1=$(grep -c " frame " "$LOGF")
check "the loop is idle again" yes "$([ $((f1 - f0)) -le 5 ] && echo yes)"
echo "shots in $OUT"
exit $FAILS
