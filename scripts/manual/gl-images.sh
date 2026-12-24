#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-5, GL-94, GL-104, GL-105. Opens a library from home with one key press, then touches no key: every
# poster in view must get its texture and be drawn (no placeholder box left), with request
# latency and with animations on or off.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-images.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup ${ITEMS:-250} ${API_LATENCY:-20} ${POSTER_LATENCY:-150}
export JELLYBEAN_GL_FRAMES=1
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Down -k Down -k Down -k Right -k Return
wait_ev library_content
t0=$(ev library_content)
sleep ${IDLE_SECS:-4}
shot "$OUT/gl-images-idle.png"
shown=$(awk -v t="$t0" '$2=="image_shown"&&$1>=t{c++} END{print c+0}' "$LOGF")
echo "image_shown after library_content: $shown"
last=$(awk -v t="$t0" '$2=="image_shown"&&$1>=t{l=$1} END{print l+0}' "$LOGF")
echo "last image_shown ${last}ms (library_content at ${t0}ms)"
# A poster that has not arrived is a flat #29293a box (SURFACE0 at 55 percent over MANTLE); the test
# posters are striped, so none of that colour may be left in the grid.
flat=$(magick "$OUT/gl-images-idle.png" -fuzz 0.5% -fill black -opaque "#29293a" -fill white +opaque "#29293a" -format "%[fx:(1-mean)*100]" info:)
echo "flat placeholder pixels: ${flat} percent"
check "no placeholder box is left in the grid (GL-104)" yes "$(awk -v f="$flat" 'BEGIN{print (f<0.3)?"yes":"no"}')"
# idle after the pictures: no frame is drawn (the loop sleeps)
f0=$(grep -c " frame " "$LOGF"); sleep 2; f1=$(grep -c " frame " "$LOGF")
echo "frames drawn in 2 idle seconds: $((f1 - f0))"
check "the loop is idle again when everything has arrived" yes "$([ $((f1 - f0)) -le 5 ] && echo yes)"
check "visible posters were drawn without any key (GL-5)" yes "$([ "$shown" -ge 14 ] && echo yes)"
echo "shots in $OUT"
exit $FAILS
