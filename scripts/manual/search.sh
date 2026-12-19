#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim
# shellcheck shell=bash
# Spec: BRW-10.
# The Search card on the home screen, typing into the field, the one request that follows the
# last keystroke, the results as cards, and opening one. Run through headless.sh:
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/search.sh
# Screenshots go to $OUT as search-*.png. Needs `nix build` first.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export SteamGameId=1        # BRW-10: the hint bar adds the Steam keyboard hint on a text field
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=search-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

asked() { grep -c "$1" "$FAKE/log"; }

launch "$T/cfg"; sleep 2
keys -k Return                      # the saved server: home
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
shot "$OUT/search-0-home.png"
keys -k Down; sleep 0.4             # the Libraries row starts with the Search card
shot "$OUT/search-1-card.png"
keys -k Return; sleep 1.5
shot "$OUT/search-2-empty.png"
check "an empty field asks nothing (BRW-10)" 0 "$(asked 'searchTerm=')"

keys sev; sleep 2.5                 # three keys, each inside 400 ms of the last
shot "$OUT/search-3-results.png"
check "one request follows the last keystroke (BRW-10)" 1 "$(asked 'searchTerm=')"
check "it carries the term, the types and the limit (BRW-10)" 1 \
  "$(asked 'GET /Items?userId=U1&searchTerm=sev&recursive=true&includeItemTypes=Movie,Series,Episode&limit=60')"
keys -k Down; sleep 0.5
shot "$OUT/search-4-focus-on-results.png"
keys -k Return; sleep 2.5           # the first result: the series Severance, so its seasons
shot "$OUT/search-5-opened.png"
check "a result opens like a card elsewhere (BRW-10)" 1 "$(asked 'GET /Shows/s1/Seasons')"
keys -k Escape; sleep 1

keys -k BackSpace; keys -k BackSpace; keys -k BackSpace; sleep 1.5
shot "$OUT/search-6-cleared.png"
keys zzzz; sleep 2.5
shot "$OUT/search-7-nothing.png"

cp "$FAKE/log" "$OUT/server.log"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
