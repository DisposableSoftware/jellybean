#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim
# Spec: ACCT-1, ACCT-3, ACCT-19, ACCT-20, ACCT-22, ACCT-12, ACCT-7, ACCT-9, ACCT-10, ACCT-11, ACCT-12, ACCT-13, ACCT-15, KEY-12.
# Run from the repo root after `nix build`, through headless.sh:
#   scripts/manual/headless.sh scripts/manual/signin.sh
# A fake Jellyfin (fake-jellyfin.py) stands in for the server. Screenshots go to $OUT.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export SteamGameId=1 # ACCT-18: the hint bar adds the Steam keyboard hint on a text field
ACC=$XDG_STATE_HOME/jellybean/accounts.ini

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")

launch "$T/cfg"
sleep 1
shot "$OUT/1-first-run.png"
check "one window" 1 "$(win_count)"

# First run: no server saved, so the first screen is Add server (ACCT-19), focus on Enter address.
# Digits, dots and a colon type into the field (ACCT-5, ACCT-7).
shot "$OUT/2-add-server.png"
keys -k Return; sleep 0.5
keys "127.0.0.1:$PORT"
shot "$OUT/3-address.png"
keys -k Return; sleep 1.5
check "the server answered (ACCT-7)" yes "$(grep -q 'GET /System/Info/Public' "$FAKE/log" && echo yes)"
shot "$OUT/4-quick-connect.png"
check "Quick Connect started (ACCT-10)" yes "$(grep -q 'POST /QuickConnect/Initiate' "$FAKE/log" && echo yes)"
check "the server is saved (ACCT-15)" yes "$(grep -q 'name=Fake Jelly' "$ACC" && echo yes)"
check "the added server is the one in use (ACCT-20)" yes "$(grep -q '^last=' "$ACC" && echo yes)"

# Approve on "another device" (ACCT-10).
touch "$FAKE/approve"; sleep 5
shot "$OUT/5-signed-in.png"
check "signed in with a token (ACCT-10, ACCT-15)" yes "$(grep -q 'token=TOK' "$ACC" && echo yes)"
check "file mode 0600 (ACCT-15)" 600 "$(stat -c %a "$ACC")"
check "folder mode 0700 (ACCT-15)" 700 "$(stat -c %a "$(dirname "$ACC")")"
check "the header names the app (ACCT-14)" yes "$(grep -q 'MediaBrowser Client="Jellybean"' "$FAKE/log" && echo yes)"

# Home (BRW-1): the focus starts on the first card; down twice reaches "Sign out" (ACCT-13).
sleep 2
keys -k Down; keys -k Down; keys -k Return; sleep 1.5
check "logout sent (ACCT-13)" yes "$(grep -q 'POST /Sessions/Logout' "$FAKE/log" && echo yes)"
check "token dropped (ACCT-13)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
shot "$OUT/6-list-signed-out.png"

# Sign in again with the password (ACCT-11, KEY-12): letters, 'o' and Backspace type.
rm -f "$FAKE/approve"
keys -k Return; sleep 1.5
shot "$OUT/7-quick-connect-again.png"
keys -k Return; sleep 0.5
keys "jellyfan"
keys -k Return
keys "secrex"; keys -k BackSpace; keys -k t
shot "$OUT/8-password.png"
keys -k Return; sleep 2
check "password sign-in worked (ACCT-11, KEY-12)" yes "$(grep -q 'token=TOK' "$ACC" && echo yes)"
check "no password on disk (ACCT-11)" no "$(grep -qi secret "$ACC" && echo yes || echo no)"
shot "$OUT/9-signed-in-password.png"

# Home is the first screen, so back asks to quit (KEY-6, ACCT-2). Stay, then Switch server and
# pick the server again: the session is checked (ACCT-12).
sleep 1
keys -k Escape; sleep 0.6
shot "$OUT/9b-quit-card.png"
check "back on home asks, it does not leave (KEY-6)" 1 "$(win_count)"
keys -k Escape; sleep 0.5
switch_from_home
shot "$OUT/10-switch-server.png"
keys -k Return; sleep 1.5
check "session checked (ACCT-12)" yes "$(grep -q 'GET /Users/Me' "$FAKE/log" && echo yes)"
shot "$OUT/10b-reopened.png"

# Start-up with an ended session (ACCT-12, ACCT-19): the server answers 401 to /Users/Me. No
# server list: the sign-in screen is the first screen, with the line and Switch server (ACCT-22).
cleanup; sleep 1
touch "$FAKE/expire"
launch "$T/cfg"; sleep 3
shot "$OUT/11-session-ended.png"
check "an ended session drops the token (ACCT-12)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
keys -k Escape; sleep 0.6
shot "$OUT/11b-quit-card.png"
check "back on the first screen asks to quit (KEY-6)" 1 "$(win_count)"
keys -k Escape; sleep 0.5
switch_from_sign_in
shot "$OUT/11c-list.png"

# Remove (ACCT-3): options asks, Cancel keeps, Remove drops the server.
keys o; sleep 0.6
shot "$OUT/12-options.png"
keys -k Escape; sleep 0.5
check "cancel keeps the server (ACCT-3)" yes "$(grep -q 'name=Fake Jelly' "$ACC" && echo yes)"
keys o; sleep 0.5
keys -k Right; keys -k Return; sleep 0.6
shot "$OUT/12b-confirm-remove.png"
keys -k Right; keys -k Return; sleep 0.8
shot "$OUT/13-removed.png"
check "remove drops the server (ACCT-3)" no "$(grep -q 'name=Fake Jelly' "$ACC" && echo yes || echo no)"

# Quick Connect off on the server: the password form shows at once (ACCT-9).
touch "$FAKE/no-qc"
inits=$(grep -c 'POST /QuickConnect/Initiate' "$FAKE/log")
keys -k Return; sleep 0.5
keys -k Return; sleep 0.5
keys "127.0.0.1:$PORT"; keys -k Return; sleep 2
shot "$OUT/14-no-quick-connect.png"
check "no code is asked for when Quick Connect is off (ACCT-9)" "$inits" "$(grep -c 'POST /QuickConnect/Initiate' "$FAKE/log")"

echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
