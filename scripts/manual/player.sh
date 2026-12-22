#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg imagemagick
# shellcheck shell=bash
# Spec: PLAY-1 to PLAY-7, PLAY-9 to PLAY-11, PLAY-13, BRW-7.
# Signs in to the fake Jellyfin, plays a generated test video from the first Continue
# Watching card and drives the playback keys. Run through headless.sh:
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/player.sh
# Screenshots go to $OUT as player-*.png. Needs `nix build` first.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; [ -n "${SPID:-}" ] && kill "$SPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export JELLYBEAN_MPV_AO=null        # no sound server in the headless session
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

# One cue a second: a single long cue lives at the start of the file, and mpv would not find
# it after a track switch in the middle.
for i in $(seq 0 119); do
  printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\n%s\n\n' "$i" $((i / 60)) $((i % 60)) $((i / 60)) $((i % 60)) "English subtitle"
  printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\n%s\n\n' "$i" $((i / 60)) $((i % 60)) $((i / 60)) $((i % 60)) "Sous-titre francais" >>"$T/fr.srt"
done >"$T/en.srt"
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -f lavfi -i sine=frequency=880 -i "$T/en.srt" -i "$T/fr.srt" \
  -map 0:v -map 1:a -map 2:a -map 3 -map 4 -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p \
  -c:a aac -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra \
  -metadata:s:s:0 language=eng -metadata:s:s:1 language=fra "$FAKE/video.mkv"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
touch "$FAKE/no-qc"
if [ -n "${HEADLESS:-}" ]; then
  scripts/manual/fake-screensaver.py "$FAKE/screensaver.log" & SPID=$!
  for _ in $(seq 100); do [ -e "$FAKE/screensaver-ready" ] && break; sleep 0.2; done
fi

mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=player-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

launch "$T/cfg"; sleep 2
keys -k Return                     # the saved server: its home screen
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2

keys -k Return; sleep 1.2          # the first Continue Watching card: its title page
shot "$OUT/player-0-title.png"
keys -k Return                     # Play
for _ in $(seq 50); do grep -q "GET /Videos/t0/stream" "$FAKE/log" && break; sleep 0.2; done
sleep 3
shot "$OUT/player-1-playing.png"
check "the server was asked how to play (PLAY-2)" yes "$(grep -q 'POST /Items/t0/PlaybackInfo' "$FAKE/log" && echo yes)"
check "the stream was asked for with the token in the header only (PLAY-2)" yes \
  "$(grep -E 'GET /Videos/t0/stream\?static=true&mediaSourceId=ms-t0&playSessionId=PS1 .*Token="TOK"' "$FAKE/log" | grep -q . && echo yes)"
check "no token in any URL (PLAY-2)" 0 "$(grep -c 'api_key\|[?&]Token=' "$FAKE/log")"
colors=$(magick "$OUT/player-1-playing.png" -format %k info:)
check "video is drawn: many colours on screen (PLAY-1, PLAY-3)" yes "$([ "${colors:-0}" -gt 200 ] && echo yes)"
check "the overlay waits for a key: the letterbox below the video is black (PLAY-1)" 000000 "$(magick "$OUT/player-1-playing.png" -format "%[hex:p{640,790}]" info:)"
check "the overlay shows after a key: the letterbox is tinted (PLAY-4)" yes "$([ "$(magick "$OUT/player-2-paused.png" -format "%[hex:p{640,790}]" info:)" != 000000 ] && echo yes)"

keys -k space; sleep 0.8
shot "$OUT/player-2-paused.png"
keys -k space; sleep 0.8
keys -M ctrl -k Right -m ctrl; sleep 1
shot "$OUT/player-3-seeked.png"
keys -k Return; sleep 0.5
shot "$OUT/player-3b-accept-hides.png"
keys -k Return; sleep 0.5
shot "$OUT/player-3c-accept-shows.png"
sleep 5
shot "$OUT/player-4-overlay-gone.png"

keys -k Escape; sleep 2.5
shot "$OUT/player-5-back-resume.png"
check "back returns to the title page and the window is still there (PLAY-1)" 1 "$(win_count)"
check "the server heard the start (PLAY-7)" yes "$(grep -q '^/Sessions/Playing {' "$FAKE/bodies" && echo yes)"
check "it heard progress at the pause and the seek (PLAY-7)" yes "$([ "$(grep -c '^/Sessions/Playing/Progress {' "$FAKE/bodies")" -ge 3 ] && echo yes)"
check "it heard stopped, with a position over 20 s (PLAY-7)" yes \
  "$(grep '^/Sessions/Playing/Stopped {' "$FAKE/bodies" | grep -oE '"PositionTicks":[0-9]+' | head -1 | cut -d: -f2 | awk '$1 > 200000000 {print "yes"}')"
check "the title page offers Resume (BRW-7)" yes "$(grep -q 'GET /Items?userId=U1&ids=t0' "$FAKE/log" && echo yes)"

keys -k Return                     # Resume is the focused button
for _ in $(seq 50); do [ "$(grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log")" -ge 2 ] && break; sleep 0.2; done
sleep 3
keys -k space; sleep 0.6           # pause, so the overlay shows the position
shot "$OUT/player-6-resumed.png"
check "resuming asks the server from the saved position (PLAY-5)" yes \
  "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -oE '"StartTimeTicks":[0-9]+' | cut -d: -f2 | awk '$1 > 200000000 {print "yes"}')"
keys -k Escape; sleep 2.5
shot "$OUT/player-7-back-again.png"


# tracks (PLAY-6), idle inhibit (PLAY-9), hints (PLAY-11)
inhibited() { swaymsg -t get_tree | jq -r '[recurse(.nodes[]?, .floating_nodes[]?) | select(.app_id=="'"$APP"'")] | .[0].inhibit_idle'; }
open_holds() { echo $(( $(grep -c "^Inhibit Jellybean" "$FAKE/screensaver.log") - $(grep -c "^UnInhibit" "$FAKE/screensaver.log") )); }
keys -k Return                     # Resume
for _ in $(seq 50); do [ "$(grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log")" -ge 3 ] && break; sleep 0.2; done
sleep 3
if [ -n "${HEADLESS:-}" ]; then
  wait_for "the session is asked not to idle while the video runs (PLAY-9)" inhibited true
  check "one Inhibit is open on org.freedesktop.ScreenSaver while the video runs (PLAY-13)" 1 "$(open_holds)"
fi
keys o; sleep 0.8
shot "$OUT/player-8-picker.png"
keys -k Down; keys -k Return; sleep 1                # the second audio track
check "choosing audio reaches the server at once (PLAY-6, PLAY-7)" yes "$(grep -q '"AudioStreamIndex":2' "$FAKE/bodies" && echo yes)"
keys o; sleep 0.5
keys -k Down; keys -k Down; keys -k Return; sleep 1.2  # Off, then the English subtitles
shot "$OUT/player-9-english-subtitles.png"
check "choosing subtitles reaches the server (PLAY-6)" yes "$(grep -q '"SubtitleStreamIndex":3' "$FAKE/bodies" && echo yes)"
keys o; sleep 0.5
keys -k Down; keys -k Return; sleep 1.2              # the French subtitles
shot "$OUT/player-10-french-subtitles.png"
check "the other subtitle track is reported (PLAY-6)" yes "$(grep -q '"SubtitleStreamIndex":4' "$FAKE/bodies" && echo yes)"
keys o; sleep 0.5
keys -k Up; keys -k Up; keys -k Return; sleep 1.2    # Off
shot "$OUT/player-11-subtitles-off.png"
keys o; sleep 0.5
keys -k Escape; sleep 0.5                            # back closes the list, not the player
shot "$OUT/player-12-list-closed.png"
check "back from the list stays on the player (PLAY-6)" 1 "$(win_count)"
keys -k space; sleep 0.8
shot "$OUT/player-13-hints.png"
if [ -n "${HEADLESS:-}" ]; then
  wait_for "a paused video lets the session idle (PLAY-9)" inhibited false
  sleep 0.5
  check "pausing calls UnInhibit and none is left open (PLAY-13)" 0 "$(open_holds)"
  check "UnInhibit carries the cookie Inhibit returned (PLAY-13)" "$(sed -n 's/.*-> //p' "$FAKE/screensaver.log" | tail -1)" "$(sed -n 's/^UnInhibit //p' "$FAKE/screensaver.log" | tail -1)"
fi
keys -k Escape; sleep 2.5

# an error, and trying again (PLAY-10)
touch "$FAKE/fail-playback"
keys -k Return; sleep 2.5
shot "$OUT/player-14-error.png"
check "a refusal from the server shows the error screen (PLAY-10)" 4 "$(grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log")"
rm "$FAKE/fail-playback"
streams=$(grep -c 'GET /Videos/t0/stream' "$FAKE/log")
keys -k Return; sleep 4                              # Try again is focused
check "Try again plays (PLAY-10)" yes "$([ "$(grep -c 'GET /Videos/t0/stream' "$FAKE/log")" -gt "$streams" ] && echo yes)"
shot "$OUT/player-15-retried.png"
keys -k Escape; sleep 2


# a file the server then can't serve (PLAY-10)
touch "$FAKE/hide-video"
keys -k Return; sleep 4
shot "$OUT/player-16-file-error.png"
check "a file that won't open shows the error screen with Back (PLAY-10)" 1 "$(win_count)"
rm "$FAKE/hide-video"
keys -k Down; keys -k Return; sleep 2.5               # Back
shot "$OUT/player-17-after-error-back.png"

cp "$FAKE/log" "$OUT/server.log"; cp "$FAKE/bodies" "$OUT/bodies.log" 2>/dev/null
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
