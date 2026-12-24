#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg
# shellcheck shell=bash
# Spec: GL-70, GL-71, GL-72, GL-73, GL-74. The seams between the GL screens: sign out and sign in
# again, Switch server on a first screen, `?` and menu in a text field, a search result opening
# its title page, the settings reaching the next title (tracks) and fullscreen applying at once,
# and the update row of settings (a local release server and a dummy AppImage path).
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-integrate.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
export JELLYBEAN_MPV_AO=null
CONF=$T/cfg/jellybean/config.ini
ACC=$T/state/jellybean/accounts.ini
for i in $(seq 0 119); do
  printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nEmbedded English\n\n' "$i" $((i / 60)) $((i % 60)) $((i / 60)) $((i % 60))
done >"$T/en.srt"
sed 's/English/French/' "$T/en.srt" >"$T/fr.srt"
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -f lavfi -i sine=frequency=880 -i "$T/en.srt" -i "$T/fr.srt" \
  -map 0:v -map 1:a -map 2:a -map 3 -map 4 -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p \
  -c:a aac -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra \
  -metadata:s:s:0 language=eng -metadata:s:s:1 language=fra "$FAKE/video.mkv"
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
last() { awk -v n="$1" '$2==n{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
fs_mode() { swaymsg -t get_tree | jq -r "[recurse(.nodes[]?, .floating_nodes[]?) | select(.app_id == \"$APP\") | .fullscreen_mode] | first"; }
sleep_f() { sleep "${1:-0.4}"; }

LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5

echo "== search: ? and menu in the field (GL-71), a result opens its title page (GL-74)"
gkeys -k Down -k Down -k Down -k Return; wait_ev text_input; sleep 0.5
gkeys ali; sleep 1.5; wait_ev search_results
gkeys '?'; sleep 1.5
check "a typed ? is text (GL-71)" 1 "$(grep -c 'searchTerm=ali%3F' "$FAKE/log")"
check "and did not open help" "search field" "$(focus)"
gkeys -k F10; sleep 0.5
check "menu in a text field is ignored (GL-71)" "search field" "$(focus)"
shot "$OUT/gl-integrate-1-search.png"
gkeys -k BackSpace; sleep 1.5
gkeys -k Down; sleep 0.4
check "down reaches the results" "search card 0 top 0" "$(focus)"
gkeys -k F10; sleep 0.5
check "menu on the results opens settings over the page (GL-71)" "settings Max bitrate=Auto" "$(focus)"
gkeys -k Escape; sleep 0.5
check "back returns to the results" "search card 0 top 0" "$(focus)"
gkeys -M shift -k slash -m shift; sleep 0.5
check "? on the results opens help (GL-71)" "help top 0" "$(focus)"
gkeys -k Escape; sleep 0.5
gkeys -k Return; sleep 1.2
shot "$OUT/gl-integrate-2-title.png"
check "accept on a result opens its title page (GL-74)" "title button 0" "$(focus)"
check "and plays nothing yet" 0 "$(grep -c 'PlaybackInfo' "$FAKE/log")"

echo "== settings drive the next title and fullscreen applies at once (GL-73)"
gkeys -k F10; sleep 0.5
gkeys -k Down -k Right -k Right; sleep 0.4
gkeys -k Down -k Right -k Right; sleep 0.4
gkeys -k Down -k Return; sleep 0.6
check "audio language written" 1 "$(grep -c '^audio_language = fra$' "$CONF")"
check "subtitle language written" 1 "$(grep -c '^subtitle_language = fra$' "$CONF")"
check "subtitles written" 1 "$(grep -c '^subtitles = always$' "$CONF")"
gkeys -k Down -k Return; sleep 1
check "fullscreen was applied at once: the window is fullscreen (GL-13, GL-73)" 1 "$(fs_mode)"
shot "$OUT/gl-integrate-3-fullscreen.png"
gkeys -k Return; sleep 1
check "and false takes it back" 0 "$(fs_mode)"
gkeys -k Escape; sleep 0.6
check "back from settings returns to the title page" "title button 0" "$(focus)"
gkeys -k Return; wait_ev play_requested; sleep 3
gkeys -k Escape; sleep 2
check "the next title chose the French audio from settings (GL-73)" yes "$(grep -q '"AudioStreamIndex":2' "$FAKE/bodies" && echo yes)"
check "and the French subtitles" yes "$(grep -q '"SubtitleStreamIndex":4' "$FAKE/bodies" && echo yes)"
check "back from the player returns to the title page" "title button 0" "$(focus)"
gkeys -k Escape; sleep 0.6
gkeys -k Escape; sleep 0.6
check "back reaches home" "home 3 0" "$(focus)"

echo "== sign out, Switch server on the first screen, sign in again (GL-70)"
gkeys -k F10; sleep 0.5
gkeys -k Down -k Down -k Down -k Down -k Down -k Down -k Down; sleep 0.4
check "Sign out is in settings" "settings Sign out" "$(focus)"
gkeys -k Return; sleep 2
shot "$OUT/gl-integrate-4-signed-out.png"
check "the server saw the logout (ACCT-3)" yes "$(grep -q 'POST /Sessions/Logout' "$FAKE/log" && echo yes)"
check "the token is dropped (ACCT-4)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
check "its sign-in is the only screen (GL-70)" "sign in" "$(last page | cut -d' ' -f1-2)"
gkeys -k Down -k Down -k Down -k Down -k Down; sleep 0.4
gkeys -k Return; sleep 0.6
check "Switch server opens the list over it (ACCT-22)" "servers Fake Jelly" "$(focus)"
shot "$OUT/gl-integrate-5-switch.png"
gkeys -k Escape; sleep 0.5
check "back returns to the sign-in (ACCT-1)" "sign in" "$(last focus | cut -d' ' -f1-2)"
gkeys -k Up -k Up -k Up -k Up; sleep 0.3
gkeys jellyfan; gkeys -k Return; gkeys secret; gkeys -k Return; wait_ev signed_in; sleep 1
check "signing in again saved the session (GL-70)" yes "$(grep -q 'token=TOK' "$ACC" && echo yes)"
wait_ev home_content 2
check "and opened home (GL-70)" yes "$(awk '$2=="home_content"' "$LOGF" | wc -l | awk '{print ($1>=2)?"yes":"no"}')"
gkeys -k Down; sleep 0.3
# the server list: a server without a session opens its sign-in on top, back returns to the list
printf '\n[server s2]\nname=Second Jelly\naddress=http://127.0.0.1:%s\n' "$PORT" >>"$ACC"
gkeys -k o; sleep 0.4; gkeys -k Down -k Down -k Return; sleep 0.5
gkeys -k Down -k Return; sleep 1
check "accept on a server without a session opens its sign-in over the list (ACCT-2)" "sign in" "$(last page | cut -d' ' -f1-2)"
gkeys -k Escape; sleep 0.5
check "back returns to the list" "servers Second Jelly" "$(focus)"
gkeys -k Down -k Return; sleep 1
check "Add server opens Add server over the list (GL-70)" "add server" "$(last page | cut -d' ' -f1-2)"
gkeys -k Escape; sleep 0.5
check "back returns to the list" "servers Add server" "$(focus)"
cleanup; sleep 0.5

echo "== the update row of settings (GL-72)"
SP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
U=http://127.0.0.1:$SP
mkdir -p "$T/srv/api"
jq -n --arg v 9.9.9 --arg u "$U" '{tag_name: ("v" + $v), draft: false, prerelease: false, assets: [
  {name: ("Jellybean-" + $v + "-x86_64.AppImage"), size: 100, digest: null, browser_download_url: ($u + "/a")},
  {name: "SHA256SUMS", size: 100, digest: null, browser_download_url: ($u + "/s")}]}' >"$T/srv/api/latest"
(cd "$T/srv" && exec python3 -I -m http.server "$SP" --bind 127.0.0.1 >"$T/srv.log" 2>&1) & SPID=$!
trap 'kill $SPID 2>/dev/null; gl_cleanup' EXIT
sleep 1
touch "$T/Jellybean.AppImage"; chmod 755 "$T/Jellybean.AppImage"
printf '[device]\nid=gldevice\nlast=s1\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$ACC"
: >"$LOGF"
export JELLYBEAN_RELEASES_URL=$U/api/latest APPIMAGE=$T/Jellybean.AppImage
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 3
gkeys -k F10; sleep 0.5
gkeys -k Down -k Down -k Down -k Down -k Down -k Down -k Down; sleep 0.4
check "settings has the update row under Updates (GL-72)" "settings Update to 9.9.9" "$(focus)"
shot "$OUT/gl-integrate-6-update-row.png"
gkeys -k Return; sleep 1.5
shot "$OUT/gl-integrate-7-update-screen.png"
check "accept opens the update screen and asks for the download (GL-72, UPD-4)" yes "$(grep -q 'GET /a' "$T/srv.log" && echo yes)"
exit $FAILS
