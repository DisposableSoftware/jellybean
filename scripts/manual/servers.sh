#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim imagemagick
# shellcheck shell=bash
# Spec: LOOK-11, LOOK-21, ACCT-1, ACCT-19, ACCT-20, ACCT-22. The server list with more servers than fit: focus down the list
# and back up must leave the screen as it was. HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/servers.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance
T=$(mktemp -d); mkdir -p "$T/cfg/jellybean" "$T/state/jellybean"
trap 'cleanup; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
{ printf '[device]\nid=servers\n\n'; for i in $(seq 12); do printf '[server s%d]\nname=Server number %d\naddress=http://127.0.0.1:%d\n\n' "$i" "$i" "$((9000 + i))"; done; } >"$T/state/jellybean/accounts.ini"
# Twelve servers, none signed in, no `last`: start-up opens the first one's sign-in, never the list
# (ACCT-19, ACCT-20); Switch server shows the list (ACCT-22, ACCT-1).
launch "$T/cfg"; sleep 3
shot "$OUT/servers-start-first.png"
switch_from_sign_in
shot "$OUT/servers-0.png"
for _ in $(seq 11); do keys -k Down; done; sleep 0.8
shot "$OUT/servers-1-bottom.png"
for _ in $(seq 11); do keys -k Up; done; sleep 0.8
shot "$OUT/servers-2-back.png"
diff=$(compare -metric RMSE "$OUT/servers-0.png" "$OUT/servers-2-back.png" null: 2>&1 | grep -o "^[0-9.]*" | head -1)
check "down the list and back leaves the screen as it was (LOOK-21): RMSE under 600" yes "$([ "${diff%.*}" -lt 600 ] && echo yes)"

# `last` names the seventh: start-up opens its sign-in, and the list has the focus on it.
cleanup; sleep 1
sed -i 's/^id=servers$/id=servers\nlast=s7/' "$T/state/jellybean/accounts.ini"
launch "$T/cfg"; sleep 3
shot "$OUT/servers-start-seventh.png"
switch_from_sign_in
shot "$OUT/servers-3-focus-on-used.png"
check "the server in use stays last=s7 (ACCT-20)" 1 "$(grep -c '^last=s7$' "$T/state/jellybean/accounts.ini")"
[ "$FAILS" = 0 ]
