#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 ffmpeg imagemagick
# shellcheck shell=bash
# Spec: BRW-8, BRW-9, PLAY-8.
# Opens a series from a library of the fake Jellyfin: its seasons, a season's episodes, an
# episode, then next and previous across seasons, the end of an episode (the next one plays),
# the end of the series, and marking an episode unwatched. Run through headless.sh at 1280x800
# (the library grid has five columns there):
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/series.sh
# Screenshots go to $OUT as series-*.png. Needs `nix build` first.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
export JELLYBEAN_MPV_AO=null        # no sound server in the headless session
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
# wtype could not send a shifted letter in the headless session, so the check binds plain n and p
printf '[keybindings]\nnext = n\nprevious = p\n' >"$T/cfg/jellybean/keybindings.ini"

ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
  -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -shortest "$FAKE/video.mkv"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=series-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

asked() { grep -c "$1" "$FAKE/log"; }
bodies() { grep -c "$1" "$FAKE/bodies" 2>/dev/null; }

launch "$T/cfg"; sleep 2
keys -k Return                      # the saved server: home
for _ in $(seq 50); do grep -q "GET /UserViews" "$FAKE/log" 2>/dev/null && break; sleep 0.2; done
sleep 2
keys -k Down; sleep 0.4; keys -k Right; sleep 0.2; keys -k Right; sleep 0.2; keys -k Return; sleep 3   # Libraries row (Search, Movies), Shows, its grid
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Right; keys -k Right
shot "$OUT/series-0-library.png"
keys -k Return; sleep 2.5                                    # the series
shot "$OUT/series-1-seasons.png"
check "a series asks for its seasons (BRW-8)" 1 "$(asked 'GET /Shows/s1/Seasons?userId=U1')"
keys -k Return; sleep 2.5                                    # Season 1
shot "$OUT/series-2-episodes.png"
check "a season asks for its episodes (BRW-8)" 1 "$(asked 'GET /Shows/s1/Episodes?userId=U1&fields=Overview&seasonId=sea11')"
keys -k Right; keys -k Return; sleep 2                       # the second episode
shot "$OUT/series-3-episode.png"
keys -k Return                                               # Play
for _ in $(seq 50); do grep -q "GET /Videos/e12/stream" "$FAKE/log" && break; sleep 0.2; done
sleep 3
check "an episode plays (BRW-8)" 1 "$(asked 'POST /Items/e12/PlaybackInfo')"

keys n; sleep 3                                              # next: the third episode
shot "$OUT/series-4-next.png"
wait_for "next plays the next episode (PLAY-8)" "asked 'POST /Items/e13/PlaybackInfo'" 1
check "the episode left was reported stopped (PLAY-8)" 1 "$(bodies '^/Sessions/Playing/Stopped {"ItemId":"e12"')"
keys n; sleep 3                                              # across the season end
wait_for "next crosses into the next season (PLAY-8)" "asked 'POST /Items/e21/PlaybackInfo'" 1
keys p; sleep 3
wait_for "previous goes back across it (PLAY-8)" "asked 'POST /Items/e13/PlaybackInfo'" 2
for _ in $(seq 11); do keys -M ctrl -k Right -m ctrl; done      # to the end of e13
wait_for "the end of an episode plays the next one at once (PLAY-8)" "asked 'POST /Items/e21/PlaybackInfo'" 2
shot "$OUT/series-4b-autoplay-note.png"
sleep 3; keys n; sleep 3                                       # from e21 to e22: the last
wait_for "the last episode is reached (PLAY-8)" "asked 'POST /Items/e22/PlaybackInfo'" 1
n=$(asked 'POST /Items/e2.*/PlaybackInfo')
keys n; sleep 2
check "next on the last episode does nothing (PLAY-8)" "$n" "$(asked 'POST /Items/e2.*/PlaybackInfo')"
shot "$OUT/series-5-last.png"

for _ in $(seq 11); do keys -M ctrl -k Right -m ctrl; done   # to 1:50 of 2:00
sleep 14                                                     # the end of the last episode
shot "$OUT/series-6-after-end.png"
check "the end of the series closes the player, and the page below reads its episode again (PLAY-8)" yes "$(grep -q 'GET /Items?userId=U1&ids=e12' "$FAKE/log" && echo yes)"
check "the finished episode was reported at its end (PLAY-7)" yes \
  "$(grep '^/Sessions/Playing/Stopped {"ItemId":"e22"' "$FAKE/bodies" | tail -1 | grep -oE '"PositionTicks":[0-9]+' | cut -d: -f2 | awk '$1 > 1100000000 {print "yes"}')"

keys o; sleep 1.2                                            # options: mark watched
shot "$OUT/series-7-options.png"
keys -k Tab; keys -k Return; sleep 2
shot "$OUT/series-8-watched.png"
check "marking watched is a POST (BRW-9)" 1 "$(asked 'POST /UserPlayedItems/e12?userId=U1')"
keys o; sleep 1.2                                            # options: now mark unwatched
shot "$OUT/series-9-options-unwatched.png"
keys -k Tab; keys -k Return; sleep 2
shot "$OUT/series-10-unwatched.png"
check "marking unwatched is a DELETE (BRW-9)" 1 "$(asked 'DELETE /UserPlayedItems/e12?userId=U1')"


# a series with one season goes straight to its episodes (BRW-8)
keys -k Escape; sleep 1; keys -k Escape; sleep 1; keys -k Escape; sleep 1   # title, episodes, seasons: the library
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Right; keys -k Right; keys -k Right
keys -k Return; sleep 3
shot "$OUT/series-11-one-season.png"
check "a one-season series skips the seasons screen (BRW-8)" 1 "$(asked 'GET /Shows/s2/Episodes?userId=U1&fields=Overview&seasonId=sea21')"
keys -k Escape; sleep 1.5
shot "$OUT/series-12-back-to-library.png"

cp "$FAKE/log" "$OUT/server.log"; cp "$FAKE/bodies" "$OUT/bodies.log" 2>/dev/null
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
