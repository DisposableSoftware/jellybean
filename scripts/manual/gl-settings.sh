#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-60 to GL-63 (SET-1 to SET-10, KEY-5, WIN-5, ACCT-1 to ACCT-4, ACCT-20, ACCT-21).
# menu opens settings, changes are written to config.ini, the help screen, home's options, the
# server list (open, sign out, remove), the error panel buttons, a read-only config.ini.
#   nix develop -c cargo build --release --features gl --bin jellybean-gl
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-settings.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 40 0 0
CONF=$T/cfg/jellybean/config.ini
ACC=$T/state/jellybean/accounts.ini
printf '# my own notes\n[window]\nwidth = 1280\nheight = 720\n\n[playback]\n# keep this comment\nmystery = 42\n' >"$CONF"
printf '[device]\nid=gldevice\nlast=s1\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n\n[server s2]\nname=Second Jelly\naddress=http://127.0.0.1:%s\nuser-name=other\nuser-id=U1\ntoken=TOK\n\n[server s3]\nname=Third Jelly\naddress=http://127.0.0.1:1\n' "$PORT" "$PORT" >"$ACC"
focus() { awk '$2=="focus"' "$LOGF" | tail -1 | cut -d' ' -f3-; }
last() { awk -v n="$1" '$2==n{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
wait_focus() { for _ in $(seq 30); do [ "$(focus)" = "$1" ] && return 0; sleep 0.2; done; return 1; }
checkf() { wait_focus "$2"; check "$1" "$2" "$(focus)"; }

LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
shot "$OUT/gls-0-home.png"
gkeys -k F10; checkf "menu opens settings (SET-1)" "settings Max bitrate=Auto"
shot "$OUT/gls-1-settings.png"
gkeys -k F10; checkf "menu again does nothing (SET-1)" "settings Max bitrate=Auto"
gkeys -k Right; sleep 0.6
check "bitrate written (SET-3, SET-6)" 1 "$(grep -c '^max_bitrate = 40$' "$CONF")"
check "comments and unknown keys kept (SET-6)" 3 "$(grep -c '# my own notes\|# keep this comment\|mystery = 42' "$CONF")"
shot "$OUT/gls-2-bitrate.png"
gkeys -k Left -k Left; sleep 0.5
checkf "a list wraps (SET-2)" "settings Max bitrate=2 Mbps"
check "wrapped value written (SET-3)" 1 "$(grep -c '^max_bitrate = 2$' "$CONF")"
gkeys -k Down -k Right -k Right; sleep 0.5
check "audio language written (SET-4)" 1 "$(grep -c '^audio_language = fra$' "$CONF")"
gkeys -k Down -k Down -k Return; sleep 0.5
check "accept cycles a row (SET-2, SET-4)" 1 "$(grep -c '^subtitles = always$' "$CONF")"
gkeys -k Down -k Return; sleep 0.6
check "fullscreen written (SET-5)" 1 "$(grep -c '^fullscreen = true$' "$CONF")"
gkeys -k Return -k Return; sleep 0.5
check "fullscreen back to auto (SET-5)" 1 "$(grep -c '^fullscreen = auto$' "$CONF")"
gkeys -k Down -k Return; sleep 0.5
check "animations written, live (GL-80, CONF-14)" 1 "$(grep -c '^animations = off$' "$CONF")"
gkeys -k Down -k Return; sleep 0.5
check "check for updates written (SET-5)" 1 "$(grep -c '^check = false$' "$CONF")"
shot "$OUT/gls-3-updates.png"
gkeys -k Down -k Down -k Down -k Down; sleep 0.5
checkf "the About rows are reached, scrolled (SET-7, SET-10)" "settings Keyboard shortcuts"
shot "$OUT/gls-4-about.png"
gkeys -k Return; checkf "Keyboard shortcuts row opens help (SET-9)" "help top 0"
shot "$OUT/gls-5-help.png"
gkeys -k Down -k Down -k Down; sleep 0.4
shot "$OUT/gls-6-help-scrolled.png"
gkeys -k Escape -k Escape; sleep 0.8
check "back leaves settings for home (SET-1)" "home 0 0" "$(focus)"
gkeys -M shift -k slash -m shift; checkf "? opens help from home (KEY-5)" "help top 0"
gkeys -k Escape; sleep 0.4

# home options (SET-9) and the server list (ACCT-1)
gkeys -k o; checkf "options on home: Settings first (SET-9)" "card Options Settings"
shot "$OUT/gls-7-options.png"
gkeys -k Down -k Down -k Return; checkf "options -> Switch server opens the list (ACCT-1)" "servers Fake Jelly"
shot "$OUT/gls-8-servers.png"
gkeys -k Down -k Return; sleep 1.5
check "accept on a server with a session opens it (ACCT-2)" yes "$(grep -q ' server_open Second Jelly' "$LOGF" && echo yes)"
check "last= remembered (ACCT-20)" 1 "$(grep -c '^last=s2$' "$ACC")"
wait_ev home_content 2
gkeys -k Escape; checkf "back on that home is the quit card (ACCT-2)" "quit card 0"
gkeys -k Escape; sleep 0.3
# a server without a session, and Add server
gkeys -k o -k Down -k Down -k Return; sleep 0.4
gkeys -k Down -k Down -k Return; sleep 0.5
check "accept on a signed-out server opens its sign-in over the list (ACCT-2, GL-70)" "sign in" "$(last page | cut -d' ' -f1-2)"
shot "$OUT/gls-9-sign-in.png"
gkeys -k Escape; sleep 0.5
checkf "back returns to the list (ACCT-1)" "servers Third Jelly"
gkeys -k Down -k Return; sleep 0.6
check "Add server opens Add server over the list (GL-70)" "add server" "$(last page | cut -d' ' -f1-2)"
shot "$OUT/gls-10-add-server.png"
gkeys -k Escape; sleep 0.5
checkf "back returns to the list (ACCT-1)" "servers Add server"
gkeys -k Up -k Up -k o; checkf "options on a server (ACCT-3)" "card Server Sign out"
shot "$OUT/gls-11-server-options.png"
gkeys -k Down -k Return; checkf "Remove asks with Keep focused (ACCT-3)" "card Remove Second Jelly? Keep"
shot "$OUT/gls-12-remove.png"
gkeys -k Return; sleep 0.4
check "Keep keeps the server (ACCT-3)" 1 "$(grep -c 'name=Second Jelly' "$ACC")"
gkeys -k o -k Down -k Return -k Right -k Return; sleep 1
check "Remove drops the server (ACCT-3)" 0 "$(grep -c 'name=Second Jelly' "$ACC")"
check "removing the server in use opens Add server as the only screen (GL-70)" "add server" "$(last page | cut -d' ' -f1-2)"
gkeys -k Down -k Return; checkf "Switch server on that first screen opens the list (ACCT-22)" "servers Fake Jelly"
gkeys -k o -k Return; sleep 1
check "Sign out calls the server (ACCT-3)" yes "$(grep -q 'POST /Sessions/Logout' "$FAKE/log" && echo yes)"
check "and drops the token (ACCT-3, ACCT-4)" 0 "$(grep -c 'token=TOK' "$ACC")"
shot "$OUT/gls-13-after.png"
check "signing out of the server in use opens its sign-in as the only screen (GL-70)" "sign in" "$(last page | cut -d' ' -f1-2)"
gkeys -k Escape; sleep 0.5
checkf "back there is the quit card (ACCT-12)" "quit card 0"
gkeys -k Right -k Return; sleep 1.2
check "Quit quits" 0 "$(win_count)"

# the error panel (ACCT-21): the server is gone
kill "$FPID"; wait "$FPID" 2>/dev/null; FPID=
printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:1\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' >"$ACC"
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_error; sleep 1
shot "$OUT/gls-14-unreachable.png"
gkeys -k Return; sleep 1.2
check "Try again asks again (ACCT-21)" 2 "$(grep -c ' home_error ' "$LOGF" | head -1 | awk '{print ($1>=2)?2:$1}')"
gkeys -k Right -k Return; checkf "Switch server opens the list (ACCT-21)" "servers Fake Jelly"
gkeys -k Escape; sleep 0.3
gkeys -k Right -k Right -k Return; checkf "Settings opens settings (ACCT-21)" "settings Max bitrate=2 Mbps"
shot "$OUT/gls-15-settings-from-panel.png"
gkeys -k Escape; sleep 0.3; gkeys -k Escape; sleep 1
check "back on the panel quits (GL-14)" 0 "$(win_count)"

# a read-only config.ini (SET-6)
mv "$CONF" "$T/real.ini"; ln -s "$T/real.ini" "$CONF"
: >"$LOGF"
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_error; sleep 0.5
gkeys -k F10; sleep 0.5
gkeys -k Right; sleep 0.5
shot "$OUT/gls-16-readonly.png"
check "a symlinked config.ini is not written (SET-6)" 1 "$(grep -c '^max_bitrate = 2$' "$T/real.ini")"
gkeys -k Escape; gkeys -k Escape; sleep 1
exit $FAILS
