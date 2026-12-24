#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-43, GL-44, GL-45, PLAY-6, PLAY-12, PLAY-14 to PLAY-17, PLAY-8. The player's track
# lists (audio, subtitles, Off), the subtitle finder and a download, and next and previous
# episode, against fake-jellyfin.py and a clip with two audio and two subtitle tracks.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-tracks.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup none 0 0
touch "$FAKE/boxset"; rm -f "$FAKE/resume-progress"
export JELLYBEAN_MPV_AO=null
for i in $(seq 0 119); do
  printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nEmbedded English\n\n' "$i" $((i / 60)) $((i % 60)) $((i / 60)) $((i % 60))
done >"$T/en.srt"
sed 's/English/French/' "$T/en.srt" >"$T/fr.srt"
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -f lavfi -i sine=frequency=880 -i "$T/en.srt" -i "$T/fr.srt" \
  -map 0:v -map 1:a -map 2:a -map 3 -map 4 -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p \
  -c:a aac -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra \
  -metadata:s:s:0 language=eng -metadata:s:s:1 language=fra "$FAKE/video.mkv"
# wtype cannot send a shifted letter in the headless session: bind plain n and p
printf '[keybindings]\nnext = n\nprevious = p\n' >"$T/cfg/jellybean/keybindings.ini"
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
asks() { grep -c "$1" "$FAKE/log"; }
starts() { grep -c "POST /Sessions/Playing M" "$FAKE/log"; }
bodies() { grep -c "$1" "$FAKE/bodies"; }
play_first() { local n; n=$(starts); gkeys -k Return; sleep 1; gkeys -k Return; for _ in $(seq 100); do [ "$(starts)" -gt "$n" ] && break; sleep 0.2; done; sleep 2.5; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5

echo "== the track list (GL-43)"
play_first
gkeys o; sleep 0.8
shot "$OUT/gl-tracks-1-list.png"
gkeys -k Down; gkeys -k Return; sleep 1.2        # French audio
check "the French audio is reported (GL-43)" yes "$(bodies '"AudioStreamIndex":2' | awk '$1>0{print "yes"}')"
gkeys o; sleep 0.5; gkeys -k Down -k Down -k Down; gkeys -k Return; sleep 2.5   # English subtitles
shot "$OUT/gl-tracks-2-subtitle.png"
check "the English subtitles are reported (GL-43)" yes "$(bodies '"SubtitleStreamIndex":3' | awk '$1>0{print "yes"}')"
check "the player is still open after both choices (no pause, no close)" 1 "$(win_count)"

echo "== the finder (GL-44)"
gkeys o; sleep 0.5; gkeys -k Down -k Down -k Down -k Down -k Down; gkeys -k Return; sleep 1.5
shot "$OUT/gl-tracks-3-results.png"
check "the search asks for English (PLAY-15)" 1 "$(asks 'GET /Items/t0/RemoteSearch/Subtitles/eng')"
check "the account was read for its rights (PLAY-14)" yes "$(grep -q 'GET /Users/Me' "$FAKE/log" && echo yes)"
check "an administrator's library list was read (PLAY-17)" yes "$(grep -q 'GET /Library/VirtualFolders' "$FAKE/log" && echo yes)"
gkeys -k Return; sleep 1.5                        # Language: next is French
shot "$OUT/gl-tracks-4-french.png"
check "the language row steps to French and searches again (PLAY-15)" 1 "$(asks 'GET /Items/t0/RemoteSearch/Subtitles/fra')"
gkeys -k Escape; sleep 0.5
check "back closes the finder and stays on the player" 1 "$(win_count)"
s=$(starts); touch "$FAKE/slow-refresh"
gkeys o; sleep 0.5; gkeys -k Down -k Down -k Down -k Down -k Down; gkeys -k Return; sleep 1.5
gkeys -k Down; gkeys -k Return; sleep 0.8
shot "$OUT/gl-tracks-5-downloading.png"
for _ in $(seq 40); do [ "$(starts)" -gt "$s" ] && break; sleep 0.5; done
sleep 3
shot "$OUT/gl-tracks-6-playing.png"
check "the result was downloaded (PLAY-16)" 1 "$(asks 'POST /Items/t0/RemoteSearch/Subtitles/os-eng-1')"
check "the new file is asked for until it is listed (PLAY-16)" yes "$([ "$(asks 'POST /Items/t0/PlaybackInfo')" -ge 4 ] && echo yes)"
check "playback restarted with a new session and the new track chosen (PLAY-16)" yes "$(bodies '"SubtitleStreamIndex":5' | awk '$1>0{print "yes"}')"
check "the old session was reported stopped" yes "$(grep -q 'POST /Sessions/Playing/Stopped' "$FAKE/log" && echo yes)"
gkeys -k Escape; sleep 1.5
check "back from the player returns to the title page" "title button 0" "$(focus)"
gkeys -k Escape; sleep 1
check "back from the page returns to home" "home 0 0" "$(focus)"

echo "== next and previous (GL-45)"
gkeys -k Down -k Down -k Down -k Return; wait_ev library_content; sleep 1
check "the first library is open" "library card 0 top 0" "$(focus)"
gkeys -k Down -k Down; gkeys -k Right -k Right -k Right -k Right -k Right
check "Severance is focused" "library card 19 top 1" "$(focus)"
gkeys -k Return; sleep 1.2; gkeys -k Return; sleep 1.2
check "season 1 is open" "library card 0 top 0" "$(focus)"
          # Severance, season 1
gkeys -k Right -k Right -k Return; sleep 1.2                     # E3, its page
check "the episode page is open" "title button 0" "$(focus)"
n=$(starts); gkeys -k Return
for _ in $(seq 100); do grep -q "GET /Videos/e13/stream" "$FAKE/log" && break; sleep 0.2; done; sleep 2
check "the third episode plays" yes "$(grep -q 'GET /Videos/e13/stream' "$FAKE/log" && echo yes)"
gkeys n; sleep 3
shot "$OUT/gl-tracks-7-next.png"
check "next plays the first episode of the next season (GL-45)" yes "$(grep -q 'GET /Videos/e21/stream' "$FAKE/log" && echo yes)"
check "the episode left was reported stopped" yes "$(grep -q 'POST /Sessions/Playing/Stopped' "$FAKE/log" && echo yes)"
gkeys p; sleep 3
check "previous goes back across the season (GL-45)" 2 "$(asks 'GET /Videos/e13/stream')"
gkeys n; sleep 2.5
for _ in $(seq 14); do gkeys -k Right; done; sleep 4
shot "$OUT/gl-tracks-8-eof.png"
check "the end of an episode plays the next one (PLAY-8)" yes "$([ "$(asks 'GET /Videos/e22/stream')" -ge 1 ] && echo yes)"
c=$(asks 'GET /Videos/')
gkeys n; sleep 2
check "next on the last episode does nothing (GL-45)" "$c" "$(asks 'GET /Videos/')"
check "and the player stays open" 1 "$(win_count)"
cp "$OUT"/gl-tracks*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
