#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim
# shellcheck shell=bash
# Spec: SET-1 to SET-10, KEY-5, WIN-5, ACCT-1.
# menu opens settings, a change is written to config.ini with comments and unknown keys kept,
# the help screen, and a read-only config.ini (a symlink). Run through headless.sh:
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/settings.sh
# Screenshots go to $OUT as settings-*.png. Needs `nix build` first.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake
mkdir -p "$FAKE" "$T/cfg/jellybean" "$T/cfg2/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
CONF=$T/cfg/jellybean/config.ini
printf '# my own notes\n[window]\nwidth = 1280\nheight = 720\n\n[playback]\n# keep this comment\nmystery = 42\n' >"$CONF"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=settings-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

launch "$T/cfg"; sleep 2
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
shot "$OUT/settings-0-home.png"
keys -k F10; sleep 1
shot "$OUT/settings-1-open.png"
keys -k F10; sleep 0.5
keys -k Right; sleep 0.8                 # Max bitrate: Auto -> 40
shot "$OUT/settings-2-bitrate.png"
check "bitrate written (SET-3, SET-6)" 1 "$(grep -c '^max_bitrate = 40$' "$CONF")"
check "comments and unknown keys kept (SET-6)" 3 "$(grep -c '# my own notes\|# keep this comment\|mystery = 42' "$CONF")"
keys -k Down; keys -k Right; keys -k Right; sleep 0.5
check "audio language written (SET-4)" 1 "$(grep -c '^audio_language = fra$' "$CONF")"
keys -k Down; keys -k Down; keys -k Return; sleep 0.5   # Subtitles: Auto -> Always (accept cycles)
check "accept cycles a row (SET-2)" 1 "$(grep -c '^subtitles = always$' "$CONF")"
keys -k Down; keys -k Return; sleep 0.8                 # Fullscreen: Auto -> On
check "fullscreen written (SET-5)" 1 "$(grep -c '^fullscreen = true$' "$CONF")"
shot "$OUT/settings-3-fullscreen.png"
keys -k Return; keys -k Return; sleep 0.5                # On -> Off -> Auto again (not left fullscreen)
for _ in 1 2 3 4; do keys -k Down; done; sleep 0.5
shot "$OUT/settings-4-scrolled.png"
keys -k Down; keys -k Down; keys -k Down; sleep 0.5
shot "$OUT/settings-5-about.png"
keys -k Escape; sleep 1
keys -k F10; sleep 0.5
for _ in 1 2 3 4 5; do keys -k Down; done
keys -k Return; sleep 1                                  # Keyboard shortcuts row
shot "$OUT/settings-6-help.png"
keys -k Down; keys -k Down; keys -k Down; sleep 0.5
shot "$OUT/settings-7-help-scrolled.png"
keys -k Escape; sleep 0.5; keys -k Escape; sleep 1
keys -k F10; sleep 0.3; keys -k Escape; sleep 0.5
keys '?'; sleep 1
shot "$OUT/settings-8-help-key.png"
keys -k Escape; sleep 0.5

# The Account rows (SET-8, ACCT-1): Switch server shows the list on top of settings, back returns;
# Sign out signs out and shows the list (ACCT-13).
keys -k F10; sleep 0.5
for _ in 1 2 3 4 5 6; do keys -k Down; done
shot "$OUT/settings-9a-account.png"
keys -k Return; sleep 1
shot "$OUT/settings-9b-switch-server.png"
keys -k Escape; sleep 0.8
shot "$OUT/settings-9c-back-in-settings.png"
for _ in 1 2 3 4 5 6 7; do keys -k Down; done; keys -k Return; sleep 1.5   # back puts the focus on the first row
check "Sign out in settings signs out (SET-8, ACCT-13)" no "$(grep -q 'token=' "$XDG_STATE_HOME/jellybean/accounts.ini" && echo yes || echo no)"
shot "$OUT/settings-9d-signed-out.png"

# A read-only config.ini: a symlink, as home-manager makes it.
cleanup; sleep 1
printf '[window]\nwidth = 1280\n' >"$T/target.ini"
ln -s "$T/target.ini" "$T/cfg2/jellybean/config.ini"
launch "$T/cfg2"; sleep 2
sleep 3
keys -k F10; sleep 1
keys -k Right; sleep 0.5
shot "$OUT/settings-9-readonly.png"
check "a symlinked config.ini is untouched (SET-6)" "[window]
width = 1280" "$(cat "$T/target.ini")"

echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
