#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-53, GL-54, GL-55. Start-up with no server (discovery from a loopback responder,
# Enter address, both failures), Quick Connect, the password form (wrong then right, Show), a
# saved server with no session, and a session that ends (a 401).
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-signin.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
ACC=$T/state/jellybean/accounts.ini
rm -f "$ACC"
touch "$FAKE/no-qc"
UDP=$(cat "$FAKE/udp-port")
export JELLYBEAN_DISCOVERY_TARGET=127.0.0.1:$UDP
fresh() { cleanup; sleep 0.5; : >"$LOGF"; LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}; }
last() { awk -v n="$1" '$2==n{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }

# 1. no server: Add server lists the discovered one (GL-53, GL-55)
fresh
wait_ev discovery; sleep 0.8
shot "$OUT/gl-signin-1-add-server.png"
check "the first screen is Add server (GL-55)" "add server" "$(last page | cut -d" " -f1-2)"
check "discovery listed the server once (GL-53)" 1 "$(last discovery)"
rm -f "$FAKE/no-qc"
gkeys -k Up; sleep 0.3
gkeys -k Return; wait_ev quick_connect; sleep 1.2
shot "$OUT/gl-signin-2-quick-connect.png"
check "the found server was saved (GL-53)" yes "$(grep -q 'name=Fake Jelly' "$ACC" && echo yes)"
check "Quick Connect was asked for (GL-54)" yes "$(grep -q 'POST /QuickConnect/Initiate' "$FAKE/log" && echo yes)"
touch "$FAKE/approve"; wait_ev signed_in; sleep 1.5
shot "$OUT/gl-signin-3-signed-in.png"
check "approval saved the session (GL-54)" yes "$(grep -q 'token=TOK' "$ACC" && echo yes)"
check "mode 0600" 600 "$(stat -c %a "$ACC")"
wait_ev home_content
check "home opened" yes "$(grep -q ' home_content ' "$LOGF" && echo yes)"
rm -f "$FAKE/approve"

# 2. Enter address, the two failures, the password form (GL-53, GL-54)
rm -f "$ACC"; touch "$FAKE/no-qc"
export JELLYBEAN_DISCOVERY_TARGET=127.0.0.1:1
fresh
wait_ev discovery; sleep 0.5
check "nothing found: Enter address has the focus" "add server 0" "$(last page)"
gkeys -k Return; sleep 0.6
check "Enter address opens a field" "address 0" "$(last page)"
gkeys 127.0.0.1:1; gkeys -k Return; sleep 3
shot "$OUT/gl-signin-4-cant-reach.png"
check "a failure keeps the text and stays (GL-53)" "address 0" "$(last page)"
gkeys -M ctrl -k a -m ctrl; gkeys "127.0.0.1:$PORT"; gkeys -k Return; wait_ev quick_connect 1 2>/dev/null; sleep 1.5
check "the typed address connected (GL-53)" yes "$(grep -q 'GET /System/Info/Public' "$FAKE/log" && echo yes)"
shot "$OUT/gl-signin-5-password.png"
check "with Quick Connect off no new code was asked for (GL-54)" 1 "$(grep -c "QuickConnect/Initiate" "$FAKE/log")"
gkeys jellyfan; gkeys -k Return; gkeys wrongpw; shot "$OUT/gl-signin-6-masked.png"
gkeys -k Down -k Return; sleep 0.4; shot "$OUT/gl-signin-7-shown.png"
gkeys -k Down -k Return; sleep 1.2
shot "$OUT/gl-signin-8-wrong.png"
check "a wrong password stays on the form (GL-54)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
gkeys -k Up -k Up; gkeys -M ctrl -k a -m ctrl; gkeys secret; gkeys -k Return; wait_ev signed_in; sleep 1.5
check "the right password signed in (GL-54)" yes "$(grep -q 'token=TOK' "$ACC" && echo yes)"
check "no password on disk (ACCT-11)" no "$(grep -qi 'secret\|wrongpw' "$ACC" && echo yes || echo no)"
check "no password in the perf log or the app's output (ACCT-11)" no "$(grep -qi 'secret\|wrongpw' "$LOGF" "$T/app.log" && echo yes || echo no)"

# 3. a saved server with no session opens its sign-in (GL-55)
sed -i '/^token=/d;/^user-id=/d;/^user-name=/d' "$ACC"
fresh; sleep 1.5
shot "$OUT/gl-signin-9-no-session.png"
check "saved without a session: its sign-in (GL-55)" "sign in" "$(last page | cut -d' ' -f1-2)"
gkeys -k Escape; sleep 0.5
shot "$OUT/gl-signin-10-quit.png"
check "back on a first screen asks to quit" "quit card 0" "$(last focus)"

# 4. a session that ends (GL-55)
printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$ACC"
touch "$FAKE/expire"
fresh; wait_ev session_ended; sleep 1.5
shot "$OUT/gl-signin-11-session-ended.png"
check "a 401 drops the token (GL-55)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
check "and opens sign-in as the only screen" "sign in" "$(last page | cut -d' ' -f1-2)"
gkeys -k Escape; sleep 0.5
check "back there is the quit card" "quit card 0" "$(last focus)"
cp "$OUT"/gl-signin-*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
