#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg imagemagick curl
# shellcheck shell=bash
# Spec: ACCT-9, BRW-1 to BRW-9, PLAY-2 to PLAY-8, STRM-6, STRM-7.
# Runs the app against a REAL Jellyfin (nixpkgs) with generated media, behind a logging proxy,
# through headless.sh. Never touches the user's own Jellyfin (own port, own dirs).
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/real-jellyfin.sh
# KEEP=1 leaves the server running and prints its dir; ATTACH=<dir> reuses such a server.
# Screenshots go to $OUT as real-*.png, the proxy's log and recorded answers to $OUT/proxy.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
. scripts/manual/lib-real.sh
require_no_instance

T=$(mktemp -d); mkdir -p "$T/cfg/jellybean" "$T/proxy"
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
MAIN=$$
trap '[ "$BASHPID" = "$MAIN" ] || exit; cleanup; [ -n "${PXPID:-}" ] && kill "$PXPID" 2>/dev/null; [ -z "${KEEP:-}${ATTACH:-}" ] && real_stop; rm -rf "$T"' EXIT
export XDG_STATE_HOME=$T/state
export JELLYBEAN_MPV_AO=null
if [ -n "${ATTACH:-}" ]; then real_attach "$ATTACH"; else real_start; fi
[ -n "${KEEP:-}" ] && echo "KEEP: server in $REAL_DIR"

PORT=$((REAL_PORT + 1000))
scripts/manual/real-proxy.py "$PORT" "$REAL_PORT" "$T/proxy" & PXPID=$!
for _ in $(seq 50); do [ -s "$T/proxy/port" ] && break; sleep 0.2; done
ADDR=http://127.0.0.1:$PORT
P=$T/proxy
asked() { grep -c "$1" "$P/log"; }
sent() { grep -c "$1" "$P/bodies" 2>/dev/null; }
item_id() { real_api GET "/Items?userId=$REAL_UID&recursive=true&searchTerm=$(jq -rn --arg s "$1" '$s|@uri')&includeItemTypes=${2:-Movie}" | jq -r '.Items[0].Id'; }
udata() { real_api GET "/Items/$1?userId=$REAL_UID" | jq -c '.UserData|{PlaybackPositionTicks,Played,PlayCount}'; }

printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
mkdir -p "$XDG_STATE_HOME/jellybean"
ACC=$XDG_STATE_HOME/jellybean/accounts.ini

# Sign in (ACCT-7 to ACCT-12): Quick Connect approved through the API, a session the server
# ended, a wrong password, then the right one.
real_api POST /System/Configuration "$(real_api GET /System/Configuration | jq '.QuickConnectAvailable=true')" >/dev/null
launch "$T/cfg"; sleep 1
keys -k Return; sleep 0.5; keys -k Return; sleep 0.5
keys "127.0.0.1:$PORT"; keys -k Return; sleep 3
shot "$OUT/real-0a-quick-connect.png"
check "the real server answered Quick Connect (ACCT-10)" 1 "$(asked 'POST /QuickConnect/Initiate')"
CODE=$(jq -r .Code "$P"/answers/*QuickConnect_Initiate*.json | head -1)
check "it gave a six digit code (ACCT-10)" 6 "${#CODE}"
real_api POST "/QuickConnect/Authorize?code=$CODE" >/dev/null
sleep 5
check "approving the code signed the app in (ACCT-10)" yes "$(grep -q 'token=' "$ACC" && echo yes)"
shot "$OUT/real-0b-signed-in.png"
check "the token is one the server knows (ACCT-10, ACCT-15)" 200 "$(curl -s -o /dev/null -w '%{http_code}' "$REAL_URL/Users/Me" -H "Authorization: MediaBrowser Token=\"$(sed -n 's/^token=//p' "$ACC")\"")"
cleanup; sleep 1
touch "$P/revoke"                  # the server stops accepting the token
launch "$T/cfg"; sleep 1
keys -k Return; sleep 3
shot "$OUT/real-0c-revoked.png"
check "a 401 drops the token (ACCT-12)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
rm -f "$P/revoke"
keys -k Return; sleep 1.5            # the sign-in screen: Quick Connect again, then the password form
keys -k Return; sleep 0.5
keys "$REAL_USER"; keys -k Return
keys "wrong"; keys -k Return; sleep 3
shot "$OUT/real-0d-wrong-password.png"
check "a wrong password is refused and nothing is saved (ACCT-11)" no "$(grep -q 'token=' "$ACC" && echo yes || echo no)"
keys -M ctrl -k a -m ctrl; keys -k BackSpace
keys "$REAL_PASS"; keys -k Return; sleep 4
shot "$OUT/real-0e-signed-in-password.png"
check "the right password signs in (ACCT-11)" yes "$(grep -q 'token=' "$ACC" && echo yes)"
check "no password on disk (ACCT-11)" no "$(grep -qF "$REAL_PASS" "$ACC" && echo yes || echo no)"
cleanup; sleep 1
real_api DELETE "/UserPlayedItems/$(item_id 'Test Movie')?userId=$REAL_UID" >/dev/null
launch "$T/cfg"; sleep 2
keys -k Return
for _ in $(seq 50); do grep -q "UserViews" "$P/log" 2>/dev/null && break; sleep 0.2; done
sleep 3
shot "$OUT/real-1-home.png"
MOVIE=$(item_id 'Test Movie')
last_body() { grep "^$1 " "$P/bodies" | tail -1 | cut -d' ' -f2-; }
for _ in 1 2 3 4; do keys -k Right; done
keys -k Return; sleep 2
shot "$OUT/real-2-title.png"
keys -k Return                     # Play
for _ in $(seq 50); do grep -q "GET /Videos/$MOVIE/stream" "$P/log" && break; sleep 0.2; done
sleep 4
shot "$OUT/real-3-playing.png"
check "a direct play asks for the static stream, token in no URL (PLAY-2)" 0 "$(grep -c 'ApiKey\|api_key' "$P/log")"
check "the external subtitle file came with the header, not a key (PLAY-6)" 200 "$(grep -m1 'Subtitles/0/0/Stream' "$P/log" | awk '{print $3}')"
check "play start reported with DirectPlay (PLAY-7)" DirectPlay "$(last_body /Sessions/Playing | jq -r .PlayMethod)"
keys -M ctrl -k Right -m ctrl; sleep 1.5
keys -M ctrl -k Right -m ctrl; sleep 1.5
keys o; sleep 1
keys -k Up; keys -k Up; keys -k Up; keys -k Return; sleep 2     # the French audio
shot "$OUT/real-4-french-audio.png"
check "audio change reported with stream 3 (PLAY-6, PLAY-7)" 3 "$(last_body /Sessions/Playing/Progress | jq -r .AudioStreamIndex)"
keys o; sleep 1; shot "$OUT/real-5-tracks.png"
keys -k Escape; sleep 1
keys -k Escape; sleep 3
shot "$OUT/real-6-back.png"
check "the server holds a resume position and not watched (PLAY-5, PLAY-7)" yes "$(udata $MOVIE | jq -r 'if .PlaybackPositionTicks > 200000000 and .Played == false then "yes" else "no" end')"

# A forced transcode: a 1 Mbps cap is under the movie's 1.9 Mbps (STRM-6, STRM-7)
cleanup; sleep 1
printf '[window]\nfullscreen = true\n\n[playback]\nmax_bitrate = 1\n' >"$T/cfg/jellybean/config.ini"
launch "$T/cfg"; sleep 2
keys -k Return; sleep 4
for _ in 1 2 3 4; do keys -k Right; done
keys -k Return; sleep 2
shot "$OUT/real-7-title-resume.png"
keys -k Return                     # Resume or Play
for _ in $(seq 100); do grep -q 'master.m3u8\|main.m3u8' "$P/log" && break; sleep 0.2; done
sleep 8
shot "$OUT/real-8-transcode.png"
check "a capped stream is sent the cap (STRM-6)" 1000000 "$(last_body /Items/$MOVIE/PlaybackInfo | jq -r .MaxStreamingBitrate)"
check "the server answered with HLS and the app asked for it (STRM-7)" yes "$(grep -q 'm3u8' "$P/log" && echo yes)"
check "the report says Transcode (PLAY-7)" Transcode "$(last_body /Sessions/Playing | jq -r .PlayMethod)"
check "no token in any URL (PLAY-2)" 0 "$(grep -ci 'ApiKey\|api_key' "$P/log")"
check "the title resumed where the server kept it (PLAY-5)" yes "$(last_body /Items/$MOVIE/PlaybackInfo | jq -r 'if .StartTimeTicks > 100000000 then "yes" else "no" end')"
n=$(asked "POST /Items/$MOVIE/PlaybackInfo")
keys o; sleep 1; shot "$OUT/real-9-transcode-tracks.png"
keys -k Up; keys -k Up; keys -k Up; keys -k Up; keys -k Return; sleep 6     # English audio: a new transcode
shot "$OUT/real-10-transcode-english.png"
check "a track change in a transcode asks for a new one with the stream (STRM-7)" $((n + 1)) "$(asked "POST /Items/$MOVIE/PlaybackInfo")"
check "it asks for the English audio, stream 2 (STRM-7)" 2 "$(last_body /Items/$MOVIE/PlaybackInfo | jq -r .AudioStreamIndex)"
check "the old session was reported stopped (STRM-7)" yes "$([ "$(sent '^/Sessions/Playing/Stopped')" -ge 1 ] && echo yes)"
keys -M ctrl -k Right -m ctrl; sleep 4
shot "$OUT/real-11-transcode-seek.png"
keys -k Escape; sleep 1
keys -k Escape; sleep 3

# A series: seasons (with the specials), episodes, next and previous, mark watched (BRW-8, BRW-9, PLAY-8)
cleanup; sleep 1
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
printf '[keybindings]\nnext = n\nprevious = p\n' >"$T/cfg/jellybean/keybindings.ini"
launch "$T/cfg"; sleep 2
keys -k Return; sleep 4
shot "$OUT/real-12-home-rows.png"
keys -k Down; sleep 0.5; keys -k Return; sleep 3   # Recently Added, first card: Test Show
shot "$OUT/real-13-seasons.png"
keys -k Return; sleep 3                # the first season in the list: the specials
shot "$OUT/real-14-specials.png"
keys -k Escape; sleep 1.5
keys -k Right; sleep 0.4; keys -k Return; sleep 3     # Season 1
shot "$OUT/real-14b-episodes.png"
check "each season asked for opens its own episodes (BRW-8)" 2 "$(asked 'Episodes?userId=.*&seasonId=' )"
keys -k Return; sleep 2
shot "$OUT/real-15-episode.png"
keys -k Return                         # Play S01E01
for _ in $(seq 50); do grep -q "PlaybackInfo" "$P/log" && break; sleep 0.2; done
sleep 4
shot "$OUT/real-16-episode-playing.png"
E1=$(item_id 'Test Show S01E01' Episode); E2=$(item_id 'Test Show S01E02' Episode); E3=$(item_id 'Test Show S01E03' Episode)
check "S01E01 was asked how to play (PLAY-2)" 1 "$(asked "POST /Items/$E1/PlaybackInfo")"
keys n; sleep 4
check "next plays S01E02 (PLAY-8)" 1 "$(asked "POST /Items/$E2/PlaybackInfo")"
check "the episode left was reported stopped (PLAY-8)" 1 "$(sent "^/Sessions/Playing/Stopped {\"ItemId\":\"$E1\"")"
shot "$OUT/real-17-next.png"
keys p; sleep 4
check "previous plays S01E01 again (PLAY-8)" 2 "$(asked "POST /Items/$E1/PlaybackInfo")"
keys n; sleep 4
for _ in 1 2 3; do keys -M ctrl -k Right -m ctrl; sleep 1; done      # to the end of the 20 s episode
sleep 4
shot "$OUT/real-18-autoplay.png"
check "the end of S01E02 plays S01E03 (PLAY-8)" 1 "$(asked "POST /Items/$E3/PlaybackInfo")"
check "the server calls the finished episode played (PLAY-7)" true "$(real_api GET "/Items/$E2?userId=$REAL_UID" | jq .UserData.Played)"
check "Next Up lists the episode after it (BRW-3)" "$E3" "$(real_api GET "/Shows/NextUp?userId=$REAL_UID" | jq -r '.Items[0].Id')"
keys -k Escape; sleep 3
shot "$OUT/real-19-back.png"
keys -k Escape; sleep 1.5; keys -k Escape; sleep 1.5; keys -k Escape; sleep 3
shot "$OUT/real-20-home-nextup.png"
cp -r "$P" "$OUT/proxy"
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
