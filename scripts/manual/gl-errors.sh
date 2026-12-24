#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-14, GL-45. A refused token and a server that is gone each show one line on screen, and
# `back` quits. Also the HUD of GL-19 (F3) with its screenshot and the line written on exit.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-errors.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
# 1. the token is refused: the session ended, sign-in is the only screen (GL-45)
touch "$FAKE/expire"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev session_ended; sleep 1
shot "$OUT/gl-error-token.png"
check "a refused token opens sign-in (GL-45)" "sign in" "$(awk '$2=="page"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//' | cut -d' ' -f1-2)"
gkeys -k Escape; gkeys -k Right; gkeys -k Return; sleep 1.2
check "back, Quit leaves from sign-in (GL-45)" 0 "$(win_count)"
# 2. the server is gone (the ended session above dropped the token: seed it again)
printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$T/state/jellybean/accounts.ini"
rm -f "$FAKE/expire"; kill "$FPID"; wait "$FPID" 2>/dev/null; FPID=
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_error; sleep 1
shot "$OUT/gl-error-gone.png"
check "an unreachable server is named (GL-14)" yes "$(grep ' home_error ' "$LOGF" | grep -q "Can't reach Fake Jelly" && echo yes)"
gkeys -k Escape; sleep 1.2
check "back quits from the error (GL-14)" 0 "$(win_count)"
# 2b. no saved sign-in, then no saved server at all: the window opens the screen that fixes it (GL-45)
ACC=$T/state/jellybean/accounts.ini
printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:1\n' >"$ACC"
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev page; sleep 1
shot "$OUT/gl-error-nosession.png"
check "no sign-in: its sign-in screen (GL-45)" "sign in" "$(awk '$2=="page"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//' | cut -d' ' -f1-2)"
gkeys -k Escape; gkeys -k Right; gkeys -k Return; sleep 1.2
check "quit card quits (GL-45)" 0 "$(win_count)"
rm -f "$ACC"
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev page; sleep 1
check "no accounts.ini: Add server (GL-45)" "add server" "$(awk '$2=="page"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//' | cut -d' ' -f1-2)"
gkeys -k Escape; gkeys -k Right; gkeys -k Return; sleep 1.2
check "quit card quits (GL-45)" 0 "$(win_count)"
# 3. the HUD, on a working server
rm -f "$FAKE/port"; scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' \
  "$(cat "$FAKE/port")" >"$T/state/jellybean/accounts.ini"
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k F3; sleep 0.8
shot "$OUT/gl-hud.png"
gkeys -k Right -k Right -k Right -k Left -k Left; sleep 0.5
gkeys -k Escape; gkeys -k Right; gkeys -k Return; sleep 1.5
check "the quit card quit (GL-15)" 0 "$(win_count)"
LINE=$(tail -1 "$XDG_STATE_HOME/jellybean/gl-perf.log" 2>/dev/null)
echo "$LINE"
check "gl-perf.log has the session's numbers (GL-19)" yes "$(grep -q 'interval_p50=' <<<"$LINE" && grep -q 'renderer=' <<<"$LINE" && echo yes)"
cp "$OUT"/gl-error*.png "$OUT"/gl-hud.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
