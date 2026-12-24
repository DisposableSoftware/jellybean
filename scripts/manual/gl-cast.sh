#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-100 to GL-103. Cast & Crew on a title page and a person page. Opens a title, goes
# Down to the cast row, moves along it, opens a person, checks the requests, the grid and its
# second page, opens a title from the grid, a second person from that, and walks `back` all
# the way (the cast card is focused again, no request repeats). Then a person with no titles,
# a title with no people, a series page and an episode page, a cast of 40 and a very long
# biography. Screenshots are for looking at.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-cast.sh
#   HEADLESS_RES=3840x2160 HEADLESS_SCALE=2 ...
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup none 0 0
rm -f "$FAKE/resume-progress"
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
reqs() { grep -c -E "$1" "$FAKE/log"; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5; tag=$(size | tr " " x)

gkeys -k Return; sleep 1.5
check "accept on a Continue Watching card opens its page (GL-40)" "title button 0" "$(focus)"
check "the page asks for the item once, for its People (GL-100)" 1 "$(reqs 'GET /Items/t0\?userId')"
shot "$OUT/gl-cast-title-$tag.png"
gkeys -k Down; check "down from the last button reaches the cast row (GL-101)" "title cast 0" "$(focus)"
wait_anim; sleep 0.6
shot "$OUT/gl-cast-row-$tag.png"
gkeys -k Right -k Right; check "right moves along the row" "title cast 2" "$(focus)"
gkeys -k Right -k Right -k Right -k Right -k Right; check "the row ends at its last card (director, writer, three actors, producer)" "title cast 5" "$(focus)"
gkeys -k Left -k Left -k Left; check "left moves back" "title cast 2" "$(focus)"
gkeys -k Up; check "up returns to the button (GL-101)" "title button 0" "$(focus)"
gkeys -k Down; check "down comes back to the card that was left" "title cast 2" "$(focus)"
check "no request for the photos was wider than the cards need (GL-100)" 0 "$(grep -c 'Images/Primary?maxWidth=[0-9]\{4,\}' "$FAKE/log")"

gkeys -k Return; sleep 1.5
check "accept on a card opens the person's page (GL-102)" "person card 0" "$(focus)"
check "the person is one request (GL-102)" 1 "$(reqs 'GET /Items/pa1\?userId')"
check "the titles are one paged request, newest first (GL-102)" 1 "$(reqs 'GET /Items\?userId=U1&personIds=pa1&recursive=true&includeItemTypes=Movie,Series&sortBy=PremiereDate,SortName&sortOrder=Descending&startIndex=0&limit=100&fields=Overview')"
wait_ev person_content; sleep 1.2
check "the person page counted the titles (130)" 130 "$(awk '$2=="person_content"{print $3}' "$LOGF" | tail -1)"
shot "$OUT/gl-cast-person-$tag.png"
gkeys -k Down; check "down moves a row in the grid" "person card 7" "$(focus)"
gkeys -k Down; wait_anim; shot "$OUT/gl-cast-person-scrolled-$tag.png"
check "a second row down" "person card 14" "$(focus)"
check "the second page is not asked for yet" 0 "$(reqs 'startIndex=100')"
for _ in $(seq 11); do gkeys -k Down; done
sleep 1
check "near the end of what was loaded, the next page is asked for (GL-102)" 1 "$(reqs 'personIds=pa1.*startIndex=100')"
for _ in $(seq 13); do gkeys -k Up; done
wait_anim
check "up returns to the first card" "person card 0" "$(focus)"
gkeys -k Right -k Right -k Right
check "right along the first row" "person card 3" "$(focus)"
gkeys -k Return; sleep 1.5
check "accept on a title opens its page (GL-103)" "title button 0" "$(focus)"
check "which asks for its People too" 2 "$(reqs 'GET /Items/t[0-9]+\?userId')"
gkeys -k Down; check "its cast row is reachable" "title cast 0" "$(focus)"
gkeys -k Return; sleep 1.2
check "a second person, four pages deep" "person card 0" "$(focus)"
check "Ridley Scott has 18 titles" 18 "$(awk '$2=="person_content"{print $3}' "$LOGF" | tail -1)"
shot "$OUT/gl-cast-person2-$tag.png"
before=$(reqs 'GET ')
gkeys -k Escape; sleep 0.6
check "back returns to the second title with its cast card focused (GL-103)" "title cast 0" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back returns to the first person with the grid card as it was" "person card 3" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back returns to the first page with its cast card focused (GL-103)" "title cast 2" "$(focus)"
check "going back asks for nothing again (BRW-6, GL-103)" "$before" "$(reqs 'GET ')"
wait_anim; shot "$OUT/gl-cast-back-$tag.png"
gkeys -k Escape; sleep 0.6
check "and back to home" "home 0 0" "$(focus)"

echo "-- a person with no titles, and a title with no people"
gkeys -k Return; sleep 1.2
gkeys -k Down -k Right -k Right -k Right -k Right -k Right; check "the producer is last" "title cast 5" "$(focus)"
gkeys -k Return; sleep 1.5
check "a person with no titles opens" "person card 0" "$(focus)"
wait_ev person_content 3
check "the answer says none" 0 "$(awk '$2=="person_content"{print $3}' "$LOGF" | tail -1)"
shot "$OUT/gl-cast-none-$tag.png"
gkeys -k Down -k Right -k Return; sleep 0.4
check "keys do nothing with no grid" "person card 0" "$(focus)"
gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5
check "back to home" "home 0 0" "$(focus)"
gkeys -k Down -k Right -k Right -k Return; sleep 1.5
check "Next Up's third card, Gattaca, has no people and opens" "title button 0" "$(focus)"
shot "$OUT/gl-cast-nopeople-$tag.png"
gkeys -k Down; check "down finds no cast row, the similar row is next (GL-108)" "title similar 0" "$(focus)"
gkeys -k Up; check "up returns to the button" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.5

echo "-- a series and an episode"
gkeys -k Down -k Down -k Return; wait_ev library_content; sleep 1
gkeys -k Down -k Down -k Right -k Right -k Right -k Right; sleep 0.3
gkeys -k Return; sleep 1.8
check "Severance opens its page (GL-42)" "title button 0" "$(focus)"
gkeys -k Down; check "down from the button reaches the seasons" "title season 0" "$(focus)"
gkeys -k Down; check "down from the seasons reaches the cast row" "title cast 0" "$(focus)"
wait_anim; shot "$OUT/gl-cast-series-$tag.png"
gkeys -k Up; check "up returns to the seasons" "title season 0" "$(focus)"
gkeys -k Return; sleep 1.5
gkeys -k Down -k Return; sleep 1.5
check "an episode opens its page" "title button 0" "$(focus)"
gkeys -k Down; check "an episode has a cast row too" "title cast 0" "$(focus)"
gkeys -k Return; sleep 1.2
check "a person from an episode" "person card 0" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back to the episode's cast card" "title cast 0" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back to the episodes" "library card 1 top 0" "$(focus)"

echo "-- a cast of 40, a long biography"
gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5; gkeys -k Escape; sleep 0.5
check "back to home" "home 3 3" "$(focus)"
gkeys -k Up -k Up -k Up; sleep 0.3
touch "$FAKE/many-cast" "$FAKE/long-bio"
gkeys -k Return; sleep 1.5
gkeys -k Down; check "forty people: the row is reachable" "title cast 0" "$(focus)"
for _ in $(seq 39); do gkeys -k Right; done
check "and ends at the fortieth" "title cast 39" "$(focus)"
wait_anim; shot "$OUT/gl-cast-many-$tag.png"
for _ in $(seq 10); do gkeys -k Left; done
wait_anim; shot "$OUT/gl-cast-many-mid-$tag.png"
gkeys -k Return; sleep 1.5
check "Cast Member 29" "person card 0" "$(focus)"
shot "$OUT/gl-cast-bio-$tag.png"
exit $FAILS
