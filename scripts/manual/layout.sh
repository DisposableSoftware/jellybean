#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: LOOK-1, LOOK-11. Home at the current output size with focus moved along the first row,
# and down a row: for edge and padding problems. OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/layout.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance
T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
touch "$FAKE/extra-rows"
[ -n "${LONG:-}" ] && touch "$FAKE/long-overview"
scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port"); mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=layout\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"
launch "$T/cfg"; sleep 2; keys -k Return
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 3; shot "$OUT/layout-0.png"
keys -k Right; keys -k Right; keys -k Right; sleep 1; shot "$OUT/layout-1-right3.png"
keys -k Down; sleep 1; shot "$OUT/layout-2-down.png"
keys -k Down; keys -k Right; sleep 1; shot "$OUT/layout-3.png"
keys -k Left; keys -k Left; keys -k Left; keys -k Left; keys -k Up; keys -k Up; sleep 1.5
shot "$OUT/layout-4-back.png"
diff=$(compare -metric RMSE "$OUT/layout-0.png" "$OUT/layout-4-back.png" null: 2>&1 | grep -o "^[0-9.]*" | head -1)
check "scrolling away and back leaves the page as it was (LOOK-11): RMSE under 600 of 65535" yes "$([ "${diff%.*}" -lt 600 ] && echo yes)"
[ "$FAILS" = 0 ]
