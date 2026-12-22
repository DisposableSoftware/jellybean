#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: ACCT-12, ACCT-21, BRW-5. A server that stops answering after home was shown once: the cached
# rows stay and the screen says `Can't reach <name>` with `Try again`; with no cache the panel has
# Try again, Switch server and Settings.
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/unreachable.sh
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
touch "$FAKE/no-qc" "$FAKE/resume-progress"
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=unreach-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

launch "$T/cfg"; sleep 3
shot "$OUT/unreachable-1-online.png"
kill "$PID"; sleep 1; PID=
kill "$FPID"; wait "$FPID" 2>/dev/null; FPID=

# Start-up with the server gone and rows cached: no picker, home at once with the cache (ACCT-21, PERF-9).
launch "$T/cfg"; sleep 4
shot "$OUT/unreachable-2-offline.png"
check "the token is kept (ACCT-21)" yes "$(grep -q 'token=TOK' "$XDG_STATE_HOME/jellybean/accounts.ini" && echo yes)"
kill "$PID"; sleep 1; PID=

# No cache either: a clear state with Try again, Switch server and Settings, focus on Try again.
CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/jellybean
rm -f "$CACHE"/home-*.json
launch "$T/cfg"; sleep 4
shot "$OUT/unreachable-3-no-cache.png"
check "the token is kept without a cache (ACCT-21)" yes "$(grep -q 'token=TOK' "$XDG_STATE_HOME/jellybean/accounts.ini" && echo yes)"
keys -k Down; keys -k Return; sleep 1      # Switch server
shot "$OUT/unreachable-4-switch-server.png"
keys -k Escape; sleep 0.8
keys -k Down; keys -k Right; keys -k Return; sleep 1   # Settings
shot "$OUT/unreachable-5-settings.png"
keys -k Escape; sleep 0.8
keys -k Escape; sleep 0.5
shot "$OUT/unreachable-6-quit-card.png"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
