#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: WIN-7, LOOK-9, LOOK-10, LOOK-11, BRW-1 to BRW-6.
# Signs in to the fake Jellyfin (fake-jellyfin.py) and walks home, a library and a title, with
# [window] fullscreen = true. Run through headless.sh at the size to look at:
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/browse.sh
# Screenshots go to $OUT as browse-*.png.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
res=$(swaymsg -t get_outputs | jq -r '.[0].rect | "\(.width) \(.height)"')

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
touch "$FAKE/no-qc" "$FAKE/resume-progress"

mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=browse-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

launch "$T/cfg"; sleep 2
check "a fullscreen window takes the whole output (WIN-7)" "$res" "$(active '"\(.size[0]) \(.size[1])"')"
shot "$OUT/browse-0-servers.png"

keys -k Return                     # the saved server: its home screen
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
shot "$OUT/browse-1-home.png"
check "Continue Watching and the libraries were asked for (BRW-1)" 2 "$(grep -cE 'GET /(UserItems/Resume|UserViews)\?userId=U1' "$FAKE/log")"
check "posters were fetched with the token (BRW-3)" yes "$(grep -E 'GET /Items/t[0-9]+/Images/Primary\?maxWidth=[0-9]+&tag=tag .*Token="TOK"' "$FAKE/log" | head -1 | grep -q . && echo yes)"

keys -k Right; keys -k Right
shot "$OUT/browse-2-focus.png"
keys -k Return; sleep 1.2
shot "$OUT/browse-3-title.png"
keys -k Return; sleep 2.5          # Play: the fake has no video here, so the error screen
shot "$OUT/browse-4-play.png"
keys -k Escape; sleep 0.8          # back from the player
keys -k Escape; sleep 0.8          # back from the title
keys -k Return; sleep 1.5          # Continue Watching, first card: a title with a backdrop
shot "$OUT/browse-4b-title-art.png"
keys -k Escape; sleep 0.8

keys -k Down; sleep 0.4
keys -k Right                       # the Search card comes first in the row; Movies is next
touch "$FAKE/slow-items"
keys -k Return; sleep 0.8
shot "$OUT/browse-5a-skeleton.png"
sleep 3
rm "$FAKE/slow-items"
shot "$OUT/browse-5-library.png"
check "the library was asked for sorted, in pages (BRW-2)" yes "$(grep -E 'GET /Items\?userId=U1&parentId=lib0&recursive=true.*sortBy=SortName&sortOrder=Ascending&startIndex=0&limit=100' "$FAKE/log" | head -1 | grep -q . && echo yes)"
keys -k Down; keys -k Right
shot "$OUT/browse-6-library-focus.png"
keys -k Escape; sleep 0.8

touch "$FAKE/fail-items"
keys -k Down; keys -k Right; keys -k Return; sleep 2
shot "$OUT/browse-7-error.png"
keys -k Escape; sleep 0.5

rm "$FAKE/fail-items"; touch "$FAKE/empty-items"
keys -k Down; keys -k Right; keys -k Return; sleep 2
shot "$OUT/browse-8-empty.png"
keys -k Escape; sleep 0.5

echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
