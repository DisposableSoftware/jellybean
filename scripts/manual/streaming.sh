#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg imagemagick
# shellcheck shell=bash
# Spec: STRM-1 to STRM-8 (PLAY-10 for the error screen).
# Plays a generated video from the fake Jellyfin under fault injection: a clean LAN, a slow
# first byte, a throttled stream, a dropped connection, a transcode. Run through headless.sh:
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/streaming.sh
# ONLY="clean throttle" runs some of the scenarios. Needs `nix build` first (BIN= points at
# another build). The app prints `timing <event> <ms>` with JELLYBEAN_TIMING=1.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE/hls" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export JELLYBEAN_MPV_AO=null JELLYBEAN_TIMING=1
LOG=$T/app.log
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
ONLY=${ONLY:-"clean slow throttle seek drop transcode cap"}
want() { case " $ONLY " in *" $1 "*) return 0 ;; esac; return 1; }

# 120 s of noisy 640x360 video (about 2 Mbit/s), so a throttled link cannot keep up.
ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -f lavfi -i sine=frequency=880 -vf noise=alls=30:allf=t \
  -map 0:v -map 1:a -map 2:a -t 120 -c:v libx264 -preset ultrafast -b:v 2M -pix_fmt yuv420p \
  -g 48 -c:a aac -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra "$FAKE/video.mkv"
ffmpeg -loglevel error -i "$FAKE/video.mkv" -map 0:v -map 0:a:0 -c copy -f hls -hls_time 4 \
  -hls_playlist_type vod -hls_segment_filename "$FAKE/hls/seg%d.ts" "$FAKE/hls/master.m3u8"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
touch "$FAKE/no-qc"
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=streaming-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

# timing EVENT [FROM_LINE]: the milliseconds of the last `timing EVENT` line in the app's log.
timing() { grep "^timing $1 " "$LOG" | tail -1 | cut -d' ' -f3; }
wait_timing() { # EVENT COUNT SECONDS: waits until the log holds COUNT lines of the event
  for _ in $(seq $(($3 * 5))); do [ "$(grep -c "^timing $1 " "$LOG")" -ge "$2" ] && return 0; sleep 0.2; done
  return 1
}
plays=0
# play_title: from the home screen (or the title page's Back), opens the first card and plays.
play_title() {
  keys -k Return; sleep 1.2          # the first Continue Watching card: its title page
  keys -k Return                     # Play (or Resume)
  plays=$((plays + 1))
}
leave() { keys -k Escape; sleep 1.5; keys -k Escape; sleep 1.5; }

launch "$T/cfg"; sleep 2
keys -k Return                       # the saved server: its home screen
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2

if want clean; then
  echo "== clean LAN (STRM-1)"
  for n in 1 2 3; do
    play_title
    wait_timing first-frame "$n" 12
    echo "   run $n: info $(timing info) ms, loadfile $(timing loadfile) ms, loaded $(timing loaded) ms, first frame $(timing first-frame) ms"
    [ "$n" = 1 ] && shot "$OUT/streaming-clean.png"
    leave
  done
  check "the first frame is on screen within 3000 ms (STRM-1)" yes \
    "$([ "$(timing first-frame)" -lt 3000 ] 2>/dev/null && echo yes)"
fi

if want slow; then
  echo "== slow first byte: the stream waits 2 s (STRM-1, STRM-2)"
  touch "$FAKE/slow-first-byte"
  n=$(grep -c '^timing first-frame' "$LOG"); play_title
  sleep 1; shot "$OUT/streaming-slow-starting.png"
  wait_timing first-frame $((n + 1)) 15
  echo "   first frame $(timing first-frame) ms"
  rm "$FAKE/slow-first-byte"; leave
  check "a slow server still starts within 5 s (STRM-1)" yes "$([ "$(timing first-frame)" -lt 5000 ] 2>/dev/null && echo yes)"
fi

if want throttle; then
  echo "== throttled stream, about 300 KB/s (STRM-1, STRM-2)"
  touch "$FAKE/throttle"
  n=$(grep -c '^timing first-frame' "$LOG"); play_title
  sleep 1.5; shot "$OUT/streaming-throttle-starting.png"
  wait_timing first-frame $((n + 1)) 20
  echo "   first frame $(timing first-frame) ms"
  sleep 6; shot "$OUT/streaming-throttle-later.png"
  rm "$FAKE/throttle"; leave
fi

# moving NAME: two screenshots 1.5 s apart differ (the test clip has a running counter).
moving() {
  shot "$OUT/$1-a.png"; sleep 1.5; shot "$OUT/$1-b.png"
  [ "$(compare -metric AE "$OUT/$1-a.png" "$OUT/$1-b.png" null: 2>&1 | awk '{print int($1)}')" -gt 1000 ] && echo yes
}
lines() { grep -c "^timing $1" "$LOG"; }   # lines() EVENT-PREFIX: how many times it was logged

if want seek; then
  echo "== a seek into what is not buffered, on a throttled stream (STRM-2, STRM-5)"
  touch "$FAKE/throttle"
  n=$(grep -c '^timing first-frame' "$LOG"); play_title
  wait_timing first-frame $((n + 1)) 20; sleep 3
  b=$(grep -cE "^timing line:Buffering [0-9]+$" "$LOG")
  prog=$(grep -c "^/Sessions/Playing/Progress {" "$FAKE/bodies")
  keys -M ctrl -k Right -k Right -k Right -k Right -k Right -k Right -m ctrl
  sleep 1.2; shot "$OUT/streaming-seek-buffering.png"
  check "a seek past the buffer shows the buffering line (STRM-2, STRM-5)" yes \
    "$([ "$(grep -cE "^timing line:Buffering [0-9]+$" "$LOG")" -gt "$b" ] && echo yes)"
  sleep 8
  check "playback resumes after the seek (STRM-5)" yes "$(moving streaming-seek-resumed)"
  check "the server heard one progress report for the burst, not one per key (STRM-5)" yes \
    "$([ "$(grep -c "^/Sessions/Playing/Progress {" "$FAKE/bodies")" -le $((prog + 2)) ] && echo yes)"
  rm "$FAKE/throttle"; leave
fi

if want drop; then
  echo "== a dropped connection (STRM-3, STRM-4)"
  touch "$FAKE/throttle"
  n=$(grep -c '^timing first-frame' "$LOG"); f=$(lines fail); play_title
  wait_timing first-frame $((n + 1)) 20; sleep 4
  streams=$(grep -c 'GET /Videos/t0/stream' "$FAKE/log")
  touch "$FAKE/drop-now"; sleep 3; shot "$OUT/streaming-drop-buffering.png"
  rm "$FAKE/drop-now"; sleep 10
  check "the stream was asked for again after the cut (STRM-3)" yes \
    "$([ "$(grep -c 'GET /Videos/t0/stream' "$FAKE/log")" -gt "$streams" ] && echo yes)"
  check "a short outage ends without the error screen (STRM-3, STRM-4)" "$f" "$(lines fail)"
  check "the video is moving again (STRM-3)" yes "$(moving streaming-drop-recovered)"
  leave

  echo "== a stream that stays down (STRM-4, PLAY-10)"
  l0=$(lines lost)
  n=$(grep -c '^timing first-frame' "$LOG"); play_title
  wait_timing first-frame $((n + 1)) 20; sleep 4
  touch "$FAKE/drop-now"
  for _ in $(seq 100); do [ "$(lines fail)" -gt "$f" ] && break; sleep 0.5; done
  sleep 1; shot "$OUT/streaming-drop-error.png"
  check "the player retried 3 times before it gave up (STRM-4)" 3 "$(( $(lines lost) - l0 ))"
  check "then it shows the error screen (STRM-4, PLAY-10)" yes "$([ "$(lines fail)" -gt "$f" ] && echo yes)"
  rm "$FAKE/drop-now"
  keys -k Return; sleep 6                  # Try again, with the server back
  check "Try again resumes from the same place and plays (STRM-4)" yes "$(moving streaming-drop-tryagain)"
  rm "$FAKE/throttle"; leave
fi

if want transcode; then
  echo "== a transcode (STRM-7)"
  touch "$FAKE/transcode"
  n=$(grep -c '^timing first-frame' "$LOG"); p=$(grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log"); play_title
  wait_timing first-frame $((n + 1)) 20; sleep 2
  echo "   first frame $(timing first-frame) ms"
  shot "$OUT/streaming-transcode.png"
  check "the server's transcode URL is played (STRM-7)" yes "$(grep -q 'GET /videos/t0/master.m3u8' "$FAKE/log" && echo yes)"
  check "the transcode shows video (STRM-7)" yes "$(moving streaming-transcode-playing)"
  keys -M ctrl -k Right -m ctrl; sleep 3
  check "a seek in the transcode plays on (STRM-7)" yes "$(moving streaming-transcode-seeked)"
  keys o; sleep 0.5; keys -k Down; keys -k Return; sleep 4   # the second audio track
  check "an audio change asks the server for a new transcode with that stream (STRM-7)" yes \
    "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -q '"AudioStreamIndex":2' && echo yes)"
  check "a track change makes one more PlaybackInfo (STRM-7)" $((p + 2)) "$(grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log")"
  check "the transcode plays on after the change (STRM-7)" yes "$(moving streaming-transcode-audio)"
  keys o; sleep 0.5; keys -k Down; keys -k Down; keys -k Return; sleep 4   # the English subtitles
  check "a subtitle change is sent as SubtitleStreamIndex (STRM-7, STRM-8)" yes \
    "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -q '"SubtitleStreamIndex":3' && echo yes)"
  check "a request made inside a transcode embeds no subtitles (STRM-8)" yes \
    "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -q '"Method":"Embed"' || echo yes)"
  rm "$FAKE/transcode"; leave
fi

if want cap; then
  echo "== a bitrate cap (STRM-6)"
  kill "$PID" 2>/dev/null; sleep 1
  printf '[window]\nfullscreen = true\n\n[playback]\nmax_bitrate = 1\n' >"$T/cfg/jellybean/config.ini"
  : >"$FAKE/bodies"
  launch "$T/cfg"; sleep 2; keys -k Return
  sleep 3
  n=$(grep -c '^timing first-frame' "$LOG"); play_title
  wait_timing first-frame $((n + 1)) 20; sleep 2
  check "the cap is sent as MaxStreamingBitrate in bits per second (STRM-6)" yes \
    "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -q '"MaxStreamingBitrate":1000000[,}]' && echo yes)"
  check "a file over the cap is transcoded by the server (STRM-6)" yes "$(grep -q 'GET /videos/t0/master.m3u8' "$FAKE/log" && echo yes)"
  shot "$OUT/streaming-cap.png"
  leave
fi

cp "$FAKE/log" "$OUT/server.log"; cp "$FAKE/bodies" "$OUT/bodies.log" 2>/dev/null; cp "$LOG" "$OUT/app.log"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
