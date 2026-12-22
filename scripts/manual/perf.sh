#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: PERF-1 (the measurement), PERF-2 to PERF-6 (the numbers they promise).
# Runs the app against the fake Jellyfin with a big library and some latency, walks home,
# a library (twice) and a long run of focus moves, and prints one `PERF name value` line
# per measure. The app writes its timings with JELLYBEAN_PERF (src/perf.rs).
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 scripts/manual/headless.sh scripts/manual/perf.sh
# Knobs: PERF_ITEMS (library size, 5000), PERF_LATENCY (ms per answer, 40), PERF_POSTER_LATENCY (30),
# PERF_MOVES (focus moves, 40).
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean" "$T/state/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
export XDG_STATE_HOME=$T/state
LOGF=$T/perf.log; export JELLYBEAN_PERF=$LOGF; : >"$LOGF"
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
echo "${PERF_ITEMS:-5000}" >"$FAKE/count"
echo "${PERF_LATENCY:-40}" >"$FAKE/latency"
echo "${PERF_POSTER_LATENCY:-30}" >"$FAKE/poster-latency"
touch "$FAKE/extra-rows"
printf '[device]\nid=perfdevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' \
  "$PORT" >"$T/state/jellybean/accounts.ini"

ev() { awk -v n="$1" -v k="${2:-1}" '$2==n{c++; if(c==k){print $1; exit}}' "$LOGF"; }
wait_ev() { for _ in $(seq 150); do [ -n "$(ev "$1" "${2:-1}")" ] && return 0; sleep 0.2; done; echo "timed out waiting for $1 #${2:-1}" >&2; return 1; }
say() { echo "PERF $1 $2"; }
posters() { grep -cE 'GET /Items/t[0-9]+/Images/Primary' "$FAKE/log" 2>/dev/null || echo 0; }

T0=$(date +%s%3N)
launch "$T/cfg"
wait_ev first_frame; wait_ev start; wait_ev home_open
say cold_start_to_first_frame_ms $(($(ev first_frame) - T0))
say cold_start_to_home_open_ms $(($(ev home_open) - T0))
wait_ev home_content
say cold_start_to_home_content_ms $(($(ev home_content) - T0))
check "start-up opened home with no server list (ACCT-19)" 0 "$(grep -c ' server_list' "$LOGF")"
say home_time_to_content_ms $(($(ev home_content) - $(ev home_open)))
sleep 3
[ -n "${OUT:-}" ] && shot "$OUT/perf-home.png"

keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return
wait_ev library_content
say library_open_ms $(($(ev library_content) - $(ev library_open)))
[ -n "${OUT:-}" ] && { sleep 2; shot "$OUT/perf-library.png"; }
sleep 4
say library_first_visit_posters_requested "$(posters)"
MOVES=${PERF_MOVES:-40}
DEEP=${PERF_DEEP:-300}
L1=$(wc -l <"$LOGF")
keys -k Down
if [ "$(active .class)" = "$APP" ]; then
  wtype -d 25 -k Shift_L $(for _ in $(seq "$DEEP"); do printf -- "-k Down "; done)
fi
sleep 4
say deep_scroll_pages_loaded "$(tail -n +"$L1" "$LOGF" | awk '$2=="library_page"{n=$3} END{print n+0}')"
say deep_scroll_cards_made "$(grep -c card_made "$LOGF")"
L0=$(wc -l <"$LOGF")
for _ in $(seq "$MOVES"); do keys -k Down; done
for _ in $(seq 5); do keys -k Right; done
tail -n +"$L0" "$LOGF" | awk '$2=="key_to_frame"{print $3}' | sort -n >"$T/kf"
n=$(wc -l <"$T/kf")
say focus_moves_measured "$n"
say focus_move_median_ms "$(awk -v n="$n" 'NR==int((n+1)/2){print}' "$T/kf")"
say focus_move_p95_ms "$(awk -v n="$n" 'NR==int(n*0.95)+1{print}' "$T/kf")"
say focus_move_max_ms "$(tail -1 "$T/kf")"
tail -n +"$L0" "$LOGF" | awk '$2=="sample"{split($4,a,"="); if(a[2]>m)m=a[2]} END{print "PERF stall_during_moves_max_ms " m+0}'

P1=$(posters)
keys -k Escape; sleep 1
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return
wait_ev library_content 2
say library_second_open_ms $(($(ev library_content 2) - $(ev library_open 2)))
sleep 4
say library_second_visit_posters_requested $(($(posters) - P1))
say grid_widgets_for_5000_items "$(awk '$2=="grid_children"{print $3; exit}' "$LOGF")"

keys -k Escape; sleep 1
switch_from_home        # the list, focus on the server in use
keys -k Return
wait_ev home_content 2
say home_second_visit_cached_ms $(($(ev home_cached) - $(ev home_open 2)))
say home_second_visit_fresh_ms $(($(ev home_content 2) - $(ev home_open 2)))

grep sample "$LOGF" | head -1 | awk '{split($3,a,"="); print "PERF rss_at_start_mb " int(a[2]/1024)}'
grep sample "$LOGF" | awk '{split($3,a,"="); if(a[2]>m)m=a[2]} END{print "PERF rss_max_mb " int(m/1024)}'
grep sample "$LOGF" | tail -n +2 | awk '{split($4,a,"="); if(a[2]>m)m=a[2]} END{print "PERF stall_max_ms_after_start " m+0}'
[ -n "${OUT:-}" ] && cp "$LOGF" "$OUT/perf.log"
[ "$FAILS" = 0 ]
