#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-42, GL-46, GL-47, GL-48, GL-49. A series always opens its page, whatever its seasons: one season
# (episodes as rows on the page), no overview and no backdrop, no seasons; an episode opens its page, `Go to series`
# is `back` from the series page and a series page from home; a season of ten episodes has the hero of the focused
# episode, which changes after each `down`; a mid-fade screenshot with JELLYBEAN_GL_ANIM_SLOW.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-series-page.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup none 0 0
touch "$FAKE/more-series"; rm -f "$FAKE/resume-progress"
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
hero() { awk '$2=="hero_episode"{print $3}' "$LOGF" | tail -1; }
open_series() { # open_series TERM: home -> Search -> the first result
  gkeys -k Down -k Down -k Down; gkeys -k Return; sleep 0.8
  gkeys "$1"; wait_ev search_results "$2"; sleep 0.8
  gkeys -k Down; gkeys -k Return; sleep 1.5
}
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5

echo "-- one season, with overview and people"
open_series bear 1
shot "$OUT/gl-sp-one-season.png"
check "a one-season series opens its page, not the episode grid (GL-46)" "title button 0" "$(focus)"
check "the episodes were asked for" yes "$(grep -q 'GET /Shows/s3/Episodes' "$FAKE/log" && echo yes)"
gkeys -k Down; check "down reaches the first episode" "title episode 0" "$(focus)"
gkeys -k Down -k Down; check "and the others" "title episode 2" "$(focus)"
shot "$OUT/gl-sp-one-season-episode.png"
gkeys -k Down; check "down from the last episode reaches the cast (GL-101)" "title cast 0" "$(focus)"
shot "$OUT/gl-sp-one-season-cast.png"
gkeys -k Up; check "up returns to the last episode" "title episode 2" "$(focus)"
gkeys -k Up -k Up -k Up; check "up from the first episode reaches the button" "title button 0" "$(focus)"
gkeys -k Down -k Down; gkeys -k Return; sleep 1.2
check "accept on an episode opens its page (GL-40)" "title button 0" "$(focus)"
shot "$OUT/gl-sp-episode-page.png"
gkeys -k o; sleep 0.5
check "the episode's options start with Go to series (GL-47)" "title menu 0" "$(focus)"
shot "$OUT/gl-sp-episode-options.png"
gkeys -k Return; sleep 1
check "Go to series from the series page is back, with no second copy (GL-47)" "title episode 1" "$(focus)"
gkeys -k Return; sleep 1; gkeys -k Escape; sleep 0.8
check "back from the episode returns to the same row" "title episode 1" "$(focus)"
gkeys -k Escape; sleep 0.8; gkeys -k Escape; sleep 0.8
check "back to home" "home 3 0" "$(focus)"

echo "-- no overview, no backdrop"
open_series quiet 2
shot "$OUT/gl-sp-no-info.png"
check "the page opens" "title button 0" "$(focus)"
gkeys -k Down; check "its one episode is reachable" "title episode 0" "$(focus)"
gkeys -k Escape; sleep 0.8; gkeys -k Escape; sleep 0.8

echo "-- no seasons"
echo empty >"$FAKE/similar"  # a series with no cast has its similar row to Down into (GL-108)
open_series empty 3
shot "$OUT/gl-sp-no-seasons.png"
check "the page opens with no button and no crash" "title button 0" "$(focus)"
gkeys -k Down -k Right -k Return; sleep 0.5
check "keys do nothing on it" "title button 0" "$(focus)"
check "the window is still there" 1 "$(win_count)"
gkeys -k Escape; sleep 0.8; gkeys -k Escape; sleep 0.8
rm -f "$FAKE/similar"

echo "-- two seasons, ten episodes"
open_series "ten ep" 4
shot "$OUT/gl-sp-seasons.png"
check "the series page has the seasons row after the button" "title button 0" "$(focus)"
gkeys -k Down; check "e65 is in progress: Resume and Play from the start" "title button 1" "$(focus)"
gkeys -k Down; check "down reaches the seasons" "title season 0" "$(focus)"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-sp-season-hero-1.png"
check "a season opens its episodes" "library card 0 top 0" "$(focus)"
check "the hero shows the first episode (GL-49)" e61 "$(hero)"
for n in 2 3 4 5 6 7 8 9 10; do
  gkeys -k Down; sleep 0.5
  check "down: the hero follows to episode $n" "$(printf 'e%d' $((60 + n)))" "$(hero)"
  [ "$n" = 3 ] && shot "$OUT/gl-sp-season-hero-3.png"
done
shot "$OUT/gl-sp-season-hero-10.png"
check "ten episodes: the last card is focused" "library card 9 top 6" "$(focus)"
gkeys -k Down; check "down at the end stays" "library card 9 top 6" "$(focus)"
gkeys -k Up -k Up -k Up -k Up -k Up -k Up -k Up -k Up -k Up -k Up; sleep 0.6
check "up to the first and stop (no sort bar)" "library card 0 top 0" "$(focus)"
check "the hero is back on the first" e61 "$(hero)"
gkeys -k Down -k Down; gkeys -k Return; sleep 1.2
check "accept on an episode opens its page" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back returns to the same row" "library card 2 top 0" "$(focus)"
gkeys -k Escape; sleep 0.8
check "back to the series page" "title season 0" "$(focus)"
cleanup; sleep 1

echo "-- mid-fade (animations at one tenth speed)"
JELLYBEAN_GL_ANIM_SLOW=10 LOG=$T/app2.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content 2; sleep 2
open_series "ten ep" 5
gkeys -k Down -k Down; gkeys -k Return; sleep 3
gkeys -k Down; sleep 0.35
shot "$OUT/gl-sp-midfade.png"
sleep 2.5
shot "$OUT/gl-sp-after-fade.png"
check "the hero ended on the second episode" e62 "$(hero)"
exit $FAILS
