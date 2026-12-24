#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick wl-clipboard
# shellcheck shell=bash
# Spec: GL-40, GL-41, GL-42. The Search card, typing with wtype (SDL text input events), editing
# keys, paste, one request for three keystrokes, a result opened, the Steam hint.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-text.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Down -k Down -k Down; sleep 0.4
shot "$OUT/gl-text-home-search-card.png"
check "the Search card is first in the Libraries row" "home 3 0" "$(focus)"
gkeys -k Return; wait_ev text_input; sleep 0.5
check "the page asks for text input (GL-41)" on "$(awk '$2=="text_input"{print $3}' "$LOGF" | tail -1)"
shot "$OUT/gl-text-empty.png"
# letters type: 'o' and space are shortcuts elsewhere (GL-41)
gkeys ali
sleep 1.5
check "three keystrokes made one request (GL-42)" 1 "$(awk '$2=="search"' "$LOGF" | wc -l)"
check "the request carries the term" 1 "$(grep -c 'searchTerm=ali&' "$FAKE/log")"
wait_ev search_results; sleep 0.8
shot "$OUT/gl-text-results.png"
check "results arrived" yes "$(grep -q ' search_results ' "$LOGF" && echo yes)"
# editing: Left, Backspace, Home/Delete, select all, replace
gkeys -k Left -k BackSpace; sleep 0.3
gkeys -k Home -k Delete; sleep 1.2
check "editing keys changed the term: 'ai'->'i' asked as one more request" 1 "$(grep -c 'searchTerm=i&' "$FAKE/log")"
gkeys -M ctrl -k a -m ctrl; gkeys sev; sleep 1.5
check "select all then typing replaces the text (GL-40)" 1 "$(grep -c 'searchTerm=sev&' "$FAKE/log")"
shot "$OUT/gl-text-sev.png"
# paste from the SDL clipboard
printf 'alien' | wl-copy; sleep 0.3
gkeys -M ctrl -k a -m ctrl; gkeys -M ctrl -k v -m ctrl; sleep 1.5
check "paste inserts the clipboard (GL-40)" 1 "$(grep -c 'searchTerm=alien&' "$FAKE/log")"
shot "$OUT/gl-text-paste.png"
# down to the results, a series opens
gkeys -M ctrl -k a -m ctrl; gkeys sev; sleep 1.5; wait_ev search_results 4
gkeys -k Down; sleep 0.4
check "down from the field moves to the results (GL-42)" "search card 0 top 0" "$(focus)"
shot "$OUT/gl-text-grid.png"
gkeys -k Up; sleep 0.3
check "up from the first row returns to the field" "search field" "$(focus)"
gkeys -k Down -k Return; sleep 1.5
check "accept on a result opens it (a series opens its episodes)" yes "$(grep -q 'GET /Shows/s1/Episodes' "$FAKE/log" && echo yes)"
shot "$OUT/gl-text-opened.png"
gkeys -k Escape; sleep 0.8
check "back from it returns to the results" "search card 0 top 0" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back from the results returns to home" "home 3 0" "$(focus)"
gkeys -k Return; sleep 0.8
gkeys -k Escape; sleep 0.6
check "back from the field returns to home (GL-42)" "home 3 0" "$(focus)"
check "text input is off again (GL-41)" off "$(awk '$2=="text_input"{print $3}' "$LOGF" | tail -1)"
cleanup; sleep 0.5
# Game Mode: the Steam hint under the field
: >"$LOGF"
SteamGameId=1 LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Down -k Down -k Down -k Return; wait_ev text_input; sleep 0.8
shot "$OUT/gl-text-steam-hint.png"
cp "$OUT"/gl-text-*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
