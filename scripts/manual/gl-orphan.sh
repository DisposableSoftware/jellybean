#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick ffmpeg
# shellcheck shell=bash
# Spec: GL-111. The app idles at near 0% CPU on a loaded home screen, and exits within 5 s
# of the compositor going away instead of spinning as an orphan, also while a title plays.
# ORPHAN_PLAY=1 plays a clip first, SWAY_SIG=KILL kills sway hard, ORPHAN_GDB=/path/to/gdb
# prints the stacks of an app that stayed.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
if [ -n "${ORPHAN_PLAY:-}" ]; then
  rm -f "$FAKE/resume-progress"; export JELLYBEAN_MPV_AO=null
  ffmpeg -loglevel error -f lavfi -i testsrc2=size=640x360:rate=24 -f lavfi -i sine=frequency=440 \
    -map 0:v -map 1:a -t 120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac "$FAKE/video.mkv"
fi
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev first_frame; wait_ev home_content; sleep 2
alive() { kill -0 "$APP_PID" 2>/dev/null && echo 1 || echo 0; }
check "the app is running" 1 "$(alive)"
ticks() { awk '{print $14+$15}' "/proc/$APP_PID/stat"; }
a=$(ticks); sleep 3; b=$(ticks)
pct=$(( (b - a) * 100 / (3 * $(getconf CLK_TCK)) ))
echo "idle cpu: $pct% of one core over 3 s ($((b - a)) ticks)"
check "idle on home uses under 5% of a core (GL-111)" 1 "$([ "$pct" -lt 5 ] && echo 1 || echo 0)"
hidden_pct() {
  local a b
  a=$(ticks); sleep 3; b=$(ticks)
  echo $(( (b - a) * 100 / (3 * $(getconf CLK_TCK)) ))
}
swaymsg "[pid=$APP_PID] move scratchpad" >/dev/null; sleep 1
pct=$(hidden_pct)
echo "hidden window (no frame callbacks) cpu: $pct%"
check "a hidden window on home uses under 5% of a core (GL-111)" 1 "$([ "$pct" -lt 5 ] && echo 1 || echo 0)"
swaymsg "[pid=$APP_PID] scratchpad show" >/dev/null; sleep 1
if [ -n "${ORPHAN_PLAY:-}" ]; then
  gkeys -k Return; sleep 1; gkeys -k Return; sleep 4
  check "the app is still running while it plays" 1 "$(alive)"
  swaymsg "[pid=$APP_PID] move scratchpad" >/dev/null; sleep 1
  pct=$(hidden_pct)
  echo "hidden window while playing cpu: $pct%"
  check "a hidden window while playing uses under 50% of a core (GL-111)" 1 "$([ "$pct" -lt 50 ] && echo 1 || echo 0)"
  swaymsg "[pid=$APP_PID] scratchpad show" >/dev/null; sleep 1
fi
kill ${SWAY_SIG:+-$SWAY_SIG} "${SWAY:?}"
gone=0
for _ in $(seq 50); do kill -0 "$APP_PID" 2>/dev/null || { gone=1; break; }; sleep 0.1; done
if [ "$gone" = 0 ]; then
  ps -o pid,pcpu,stat,cmd -p "$APP_PID"
  for t in /proc/$APP_PID/task/*; do
    echo "thread $(basename $t) $(cat $t/comm) $(awk '{print "state="$3" utime="$14" stime="$15}' $t/stat) wchan=$(cat $t/wchan 2>/dev/null)"
  done
  sleep 1
  for t in /proc/$APP_PID/task/*; do echo "later $(basename $t) $(awk '{print "utime="$14" stime="$15}' $t/stat)"; done
  if [ -n "${ORPHAN_GDB:-}" ]; then
    "$ORPHAN_GDB" -p "$APP_PID" -batch -ex "thread apply all bt 14" 2>&1 | grep -v "^\[New\|^warning" | head -90
  fi
fi
[ "$gone" = 1 ] || { echo "--- app.log"; grep -v "^AV:" "$T/app.log" | tail -25; }
check "the app exits within 5 s of the compositor going away (GL-111)" 1 "$gone"
if [ -n "${ORPHAN_PLAY:-}" ]; then
  check "the perf log has display_lost and gl-perf.log got its line" 1 "$(grep -q display_lost "$LOGF" && [ -s "$T/state/jellybean/gl-perf.log" ] && echo 1 || echo 0)"
fi
[ "$gone" = 1 ] || kill -9 "$APP_PID" 2>/dev/null
exit $FAILS
