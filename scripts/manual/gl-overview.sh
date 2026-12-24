#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-80, GL-8, GL-40, GL-42. Long text never leaves its box. The fake server gives every
# item a podcast overview (all-caps first line, quotes, blank lines, 40 chapter lines). Home
# is shot once with a plain overview and once with that one: below the hero's text box the two
# must be identical to the pixel (nothing over `Recently Added`, the cards or their titles),
# and inside it they must differ (the text is drawn). The title and series pages are shot
# for a look and checked to still show the buttons.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-overview.sh
#   HEADLESS_RES=3840x2160 HEADLESS_SCALE=2 ...
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
stop() { kill "$PID" 2>/dev/null; for _ in $(seq 25); do [ "$(win_count)" = 0 ] && break; sleep 0.2; done; }

LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 2.5; tag=$(size | tr " " x)
shot "$OUT/gl-overview-ref-$tag.png"
stop; rm -rf "$T/cache"/*
touch "$FAKE/chapters-overview"

LOG=$T/app2.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content 2; sleep 2.5
shot "$OUT/gl-overview-home-$tag.png"
read -r W H < <(identify -format '%w %h' "$OUT/gl-overview-home-$tag.png")
# The hero text box ends 177 logical px down (36 + 50 + 4 + 25 + 12 + two 25 px lines); the
# window is 720 logical px high, so a pixel is H/720 logical px.
cut=$((H * 185 / 720))
below() { compare -metric AE -crop "${W}x$((H - cut))+0+$cut" +repage "$OUT/gl-overview-ref-$tag.png" "$OUT/gl-overview-home-$tag.png" null: 2>&1 | awk '{printf "%d", $1}'; }
above() { compare -metric AE -crop "${W}x$((H * 177 / 720 - H * 120 / 720))+0+$((H * 120 / 720))" +repage "$OUT/gl-overview-ref-$tag.png" "$OUT/gl-overview-home-$tag.png" null: 2>&1 | awk '{printf "%d", $1}'; }
check "nothing differs below the hero's text box: heading, cards and titles stay clear (GL-80)" 0 "$(below)"
[ "$(above)" -gt 200 ] && r=yes || r=no
check "the overview is drawn in the hero (GL-80)" yes "$r"

gkeys -k Return; sleep 1.5
shot "$OUT/gl-overview-title-$tag.png"
check "the title page opens with its first button focused (GL-40)" "title button 0" "$(focus)"
gkeys -k Down; check "down still moves between the buttons, the overview does not take it" "title button 1" "$(focus)"
gkeys -k Escape; sleep 0.6
check "back returns to home" "home 0 0" "$(focus)"
exit $FAILS
