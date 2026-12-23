#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: BRW-2, BRW-16, LOOK-21, PERF-5.
# A library of COUNT titles is a grid that scrolls down through all of it: Down from the first
# row reaches later rows and paging asks for more, End-of-library is reachable, and the
# focus outline stays whole.
#   HEADLESS_RES=1600x900 HEADLESS_SCALE=2 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/library-scroll.sh
# COUNT=60 END_DOWNS=20 also walks to the end of a small library. 1600x900 at scale 2 shows less than two rows.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
COUNT=${COUNT:-250}

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
echo "$COUNT" >"$FAKE/count"
touch "$FAKE/no-qc" "$FAKE/resume-progress" "$FAKE/extra-rows"
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=scroll-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"
LOGF=$FAKE/log
nreq() { grep -cE 'GET /Items\?userId=U1&parentId=lib0' "$LOGF"; }
lastreq() { grep -E 'GET /Items\?userId=U1&parentId=lib0' "$LOGF" | tail -1; }

PERFLOG=$T/perf.log; [ -n "${NOPERF:-}" ] || export JELLYBEAN_PERF=$PERFLOG; : >"$PERFLOG"
focused() { grep -c " library_focus " "$PERFLOG"; }
last_focus() { grep " library_focus " "$PERFLOG" | tail -1 | cut -d" " -f3-; }
launch "$T/cfg"; sleep 4
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return; sleep 3
shot "$OUT/scroll-0-open.png"
check "the library opened" yes "$([ "$(nreq)" -ge 1 ] && echo yes)"

# Down N rows, then Up one row at a time: every Up must land on the item the Down passed on the
# way (so exactly one row above), never on the sort and filter bar, until the first row; one
# more Up then reaches the bar.
ROWS=${ROWS:-9}
F0=$(last_focus)
D=("$F0")
for i in $(seq "$ROWS"); do keys -k Down; sleep 0.4; D[i]=$(last_focus); done
BAD=0
for i in $(seq "$ROWS"); do
  keys -k Up; sleep 0.45
  want=${D[$((ROWS - i))]}
  if [ "$(last_focus)" != "$want" ]; then BAD=$((BAD + 1)); echo "up $i: expected '$want', got '$(last_focus)'"; fi
  [ "$i" = $((ROWS / 2)) ] && shot "$OUT/scroll-up-middle.png"
done
shot "$OUT/scroll-up-top.png"
check "each of $ROWS Up presses landed one row above, on a card, not on the bar (BRW-16)" 0 "$BAD"
check "the Ups came back to the first item (BRW-16)" "$F0" "$(last_focus)"
sleep 0.6; keys -k Up; sleep 0.6; shot "$OUT/scroll-up-bar.png"
keys -k Down; sleep 0.5
check "one more Up from the first row reached the bar and Down from it returns to the first item (BRW-11)" "$F0" "$(last_focus)"
for i in $(seq 1 12); do keys -k Down; done
sleep 1
shot "$OUT/scroll-1-after-12-down.png"
check "twelve Down presses moved the focus off the first item (BRW-2, BRW-16)" yes "$([ -n "$(last_focus)" ] && [ "$(last_focus)" != "$F0" ] && echo yes)"
A=$(last_focus)
[ "$COUNT" -le 100 ] || check "paging asked for more after scrolling down (PERF-5)" yes "$([ "$(nreq)" -ge 2 ] && echo yes)"
for i in $(seq 1 20); do keys -k Down; done
sleep 1
shot "$OUT/scroll-2-after-32-down.png"
check "more Down presses reached later items (BRW-2, BRW-16)" yes "$([ "$(last_focus)" != "$A" ] && echo yes)"
if [ "${END_DOWNS:-0}" -gt 0 ]; then
  for _ in $(seq "$END_DOWNS"); do keys -k Down; done; sleep 1; shot "$OUT/scroll-3-end.png"
  L=$(last_focus); keys -k Down; keys -k Down; sleep 0.5
  check "the last item is reached and Down stops there (BRW-16)" "$L" "$(last_focus)"
fi
check "every page was read (PERF-5)" yes "$([ "$(nreq)" -ge $(( (COUNT + 99) / 100 )) ] && echo yes)"
echo "focus marks: $(focused); steps: $(grep -c " library_step " "$PERFLOG"); last: $(last_focus)"
echo "requests: $(nreq); last: $(lastreq)"
exit $FAILS
