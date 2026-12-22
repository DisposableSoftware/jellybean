#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg imagemagick
# shellcheck shell=bash
# Spec: PLAY-14 to PLAY-17.
# Plays a generated clip from the fake Jellyfin and drives Find subtitles: the search, the
# states, a download, the new track playing, the server's save location. Run through headless.sh:
#   BIN=/path/to/jellybean HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/subtitles.sh
# Screenshots go to $OUT as subtitles-*.png. Needs `nix build` first (or BIN).
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; [ -n "${SPID:-}" ] && kill "$SPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export JELLYBEAN_MPV_AO=null
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

for i in $(seq 0 119); do
  printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nEmbedded English\n\n' "$i" $((i / 60)) $((i % 60)) $((i / 60)) $((i % 60))
done >"$T/en.srt"
sed 's/English/French/' "$T/en.srt" >"$T/fr.srt"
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
printf '[device]\nid=subtitles-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

launch "$T/cfg"; sleep 2
keys -k Return
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
keys -k Return; sleep 1.2            # the first Continue Watching card

plays() { grep -c 'POST /Items/t0/PlaybackInfo' "$FAKE/log"; }
starts() { grep -c "POST /Sessions/Playing M" "$FAKE/log"; }
play() { local n; n=$(starts); keys -k Return; for _ in $(seq 100); do [ "$(starts)" -gt "$n" ] && break; sleep 0.2; done; sleep 2.5; }
leave() { keys -k Escape; sleep 0.5; keys -k Escape; sleep 2.5; }
# options, then Down to the last entry (two audio, Off, two subtitle tracks, the downloaded file once there is one, Find subtitles)
DOWNS=5
open_finder() { keys o; sleep 0.8; for _ in $(seq "$DOWNS"); do keys -k Down; done; sleep 0.3; }
asks() { grep -c "$1" "$FAKE/log"; }

echo "== the entry and the results (PLAY-14, PLAY-15, PLAY-17)"
play
open_finder
shot "$OUT/subtitles-0-entry.png"
keys -k Return; sleep 1.5
shot "$OUT/subtitles-1-results.png"
check "the search asks for English, the first language (PLAY-15)" 1 "$(asks 'GET /Items/t0/RemoteSearch/Subtitles/eng')"
check "the account was read for its rights (PLAY-14)" yes "$(grep -q 'GET /Users/Me' "$FAKE/log" && echo yes)"
check "an administrator's library list was read (PLAY-17)" yes "$(grep -q 'GET /Library/VirtualFolders' "$FAKE/log" && echo yes)"
keys -k Up; keys -k Return; sleep 1.5           # Language: next is French
shot "$OUT/subtitles-2-french.png"
check "the language row steps to French and searches again (PLAY-15)" 1 "$(asks 'GET /Items/t0/RemoteSearch/Subtitles/fra')"
keys -k Escape; sleep 0.5
check "back closes the finder and stays on the player (PLAY-15)" 1 "$(win_count)"

echo "== a download (PLAY-16)"
p=$(plays); touch "$FAKE/slow-refresh"
open_finder; keys -k Return; sleep 1.5
keys -k Return; sleep 0.6                       # the first result
shot "$OUT/subtitles-3-downloading.png"
for _ in $(seq 30); do [ "$(plays)" -ge $((p + 3)) ] && break; sleep 0.5; done
sleep 4
shot "$OUT/subtitles-4-playing.png"
check "the chosen result was downloaded (PLAY-16)" 1 "$(asks 'POST /Items/t0/RemoteSearch/Subtitles/os-eng-1')"
check "playback restarted with the new subtitle file chosen (PLAY-16)" yes \
  "$(grep '^/Items/t0/PlaybackInfo {' "$FAKE/bodies" | tail -1 | grep -q '"SubtitleStreamIndex":5' && echo yes)"
check "the new file was fetched with the header (PLAY-16)" yes "$(grep 'Subtitles/5/0/Stream.srt' "$FAKE/log" | grep -q 'Token="TOK"' && echo yes)"
keys o; sleep 0.8
shot "$OUT/subtitles-5-list-with-new.png"
leave

DOWNS=6                                          # the downloaded file is in the list now
echo "== the states (PLAY-15)"
touch "$FAKE/no-provider"; play; open_finder; keys -k Return; sleep 1.5
shot "$OUT/subtitles-6-none.png"; leave; rm "$FAKE/no-provider"
touch "$FAKE/search-403"; play; open_finder; keys -k Return; sleep 1.5
shot "$OUT/subtitles-7-denied.png"; leave; rm "$FAKE/search-403"
touch "$FAKE/search-fail"; play; open_finder; keys -k Return; sleep 1.5
shot "$OUT/subtitles-8-failed.png"; leave; rm "$FAKE/search-fail"

echo "== the save location (PLAY-17)"
touch "$FAKE/save-off"; play; open_finder; keys -k Return; sleep 1.5
shot "$OUT/subtitles-9-save-off.png"; leave; rm "$FAKE/save-off"
f=$(asks 'GET /Library/VirtualFolders')
touch "$FAKE/non-admin"; play; open_finder; keys -k Return; sleep 1.5
shot "$OUT/subtitles-10-non-admin.png"
check "a regular account does not read the library list (PLAY-17)" "$f" "$(asks 'GET /Library/VirtualFolders')"
leave; rm "$FAKE/non-admin"

echo "== a failed download (PLAY-16)"
touch "$FAKE/download-fail"; play; open_finder; keys -k Return; sleep 1.5; keys -k Return; sleep 1.5
shot "$OUT/subtitles-11-download-failed.png"; leave; rm "$FAKE/download-fail"

touch "$FAKE/no-subtitle-mgmt"; keys -k Down; play; keys o; sleep 0.8
shot "$OUT/subtitles-12-no-entry.png"
leave; rm "$FAKE/no-subtitle-mgmt"

cp "$FAKE/log" "$OUT/server.log"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
