#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: BRW-11 to BRW-15, PERF-5 (Couldn't load more), PERF-10 (open from Next Up and Recently Added).
# Drives the library bar (sort, order, filter), letter jumps, a collection, options on Continue
# Watching and Next Up cards, a page without a backdrop, and a failing next page.
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/library.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
echo 250 >"$FAKE/count"
touch "$FAKE/no-qc" "$FAKE/resume-progress" "$FAKE/extra-rows" "$FAKE/boxset"
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=library-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"
LOGF=$FAKE/log
last() { grep -E 'GET /Items\?userId=U1&parentId=lib0' "$LOGF" | tail -1; }
has() { last | grep -q -- "$1" && echo yes || echo no; }
waitlog() { for _ in $(seq 40); do [ "$(grep -cE "GET /Items\?userId=U1&parentId=lib0" "$LOGF")" -gt "$1" ] && return; sleep 0.2; done; }
nreq() { grep -cE 'GET /Items\?userId=U1&parentId=lib0' "$LOGF"; }
open_movies() { keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return; sleep 2; }

launch "$T/cfg"; sleep 2
keys -k Return; sleep 3
shot "$OUT/library-0-home.png"

# options on a Continue Watching card (BRW-14)
keys o; sleep 1
shot "$OUT/library-1-options-resume.png"
keys -k Tab -k Tab -k Return; sleep 1.5
shot "$OUT/library-2-removed.png"
check "Remove from Continue Watching posts a position of 0 (BRW-14)" yes "$(grep -q 'POST /UserItems/t0/UserData' "$LOGF" && echo yes)"
check "the removed title is out of the saved bodies (BRW-14)" yes "$(grep -q 'PlaybackPositionTicks":0' "$FAKE/bodies" && echo yes)"

# open an item from Recently Added (two rows down), then from Next Up (one row down) (PERF-10)
keys -k Down; keys -k Down; keys -k Return; sleep 1.2
shot "$OUT/library-3-from-recently-added.png"
keys -k Escape; sleep 0.8

keys -k Down; keys -k Return; sleep 1.2
shot "$OUT/library-3b-from-next-up.png"
keys -k Escape; sleep 0.8

# a page with no backdrop shows its poster (BRW-15): Casablanca (t2) has none
keys -k Up; keys -k Up; keys -k Up; keys -k Right; keys -k Return; sleep 1.5
shot "$OUT/library-4-poster-fallback.png"
keys -k Escape; sleep 0.8

# the library bar (BRW-11)
cd_libs() { keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return; sleep 2; }
cd_libs
shot "$OUT/library-5-movies.png"
check "the library is asked for by name, ascending (BRW-11)" yes "$(has 'sortBy=SortName&sortOrder=Ascending')"

# letter jumps (BRW-12)
keys -k XF86AudioNext
shot "$OUT/library-6-letter-b.png"
check "next asks for the names from B (BRW-12)" yes "$(has 'nameStartsWithOrGreater=B')"
sleep 1.5
keys -k XF86AudioPrev; sleep 1
check "previous asks for the names from A (BRW-12)" yes "$(has 'nameStartsWithOrGreater=A')"
for _ in $(seq 20); do keys -k XF86AudioNext; done
sleep 1
check "a jump past the last letter was tried (BRW-12)" yes "$(grep -q 'nameStartsWithOrGreater=S' "$LOGF" && echo yes)"
shot "$OUT/library-7-past-the-end.png"

# the bar (BRW-11)
keys -k Up
shot "$OUT/library-8-bar.png"
n=$(nreq)
keys -k Right; keys -k Right; keys -k Return; waitlog "$n"
check "Show: Unwatched asks for filters=IsUnplayed (BRW-11)" yes "$(has 'filters=IsUnplayed')"
shot "$OUT/library-9-unwatched.png"
keys -k Left; keys -k Left; n=$(nreq); keys -k Return; waitlog "$n"
check "Sort: Date added asks for DateCreated, newest first (BRW-11)" yes "$(has 'sortBy=DateCreated,SortName&sortOrder=Descending')"
n=$(nreq); keys -k Right; keys -k Return; waitlog "$n"
check "Order flips to oldest first (BRW-11)" yes "$(has 'sortOrder=Ascending')"
shot "$OUT/library-10-sorted.png"
keys -k Escape; sleep 0.8
cd_libs
check "the library remembers its sort and filter (BRW-11)" yes "$(has 'sortBy=DateCreated,SortName')"
keys -k Escape; sleep 0.8

# a failing next page (PERF-5): the first page loads, then the server refuses
rm "$FAKE/count"; echo 400 >"$FAKE/count"
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return; sleep 2
touch "$FAKE/fail-items"
keys -k Down; keys -k Down; wtype -d 25 -k Shift_L $(for _ in $(seq 60); do printf -- "-k Down "; done); sleep 1.5
shot "$OUT/library-11-couldnt-load-more.png"
rm "$FAKE/fail-items"; sleep 3.5
shot "$OUT/library-12-recovered.png"
keys -k Escape; sleep 0.8

# a collection (BRW-13): the plain list has box1 first
rm "$FAKE/count"
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Right; keys -k Return; sleep 2
keys -k Return; sleep 2
shot "$OUT/library-13-boxset.png"
check "the collection is read as a library of its items (BRW-13)" yes "$(grep -q 'parentId=box1' "$LOGF" && echo yes)"

echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
