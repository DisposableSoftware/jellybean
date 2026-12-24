#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 python3Packages.pillow
# shellcheck shell=bash
# Spec: GL-80 to GL-84. The clock runs 20 times slower (JELLYBEAN_GL_ANIM_SLOW=20) so a
# screenshot lands in the middle of a motion: a library scroll shows offsets between its start
# and end and ends on the snapped target, the focus ring has slid onto the card and tracks it
# to 2 px while the grid still scrolls, a screen fades in, and with JELLYBEAN_GL_ANIM=0 nothing
# animates.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-anim.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
PYIMG=${PYIMG:-$(nix-shell -p 'python3.withPackages (p: [ p.pillow ])' --run 'command -v python3')}
box() { # box PNG: the bounding box of the mauve outline, "x0 y0 x1 y1"
  "$PYIMG" -I - "$1" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB"); W, H = im.size; px = im.load()
M = (0xcb, 0xa6, 0xf7)
near = lambda c: all(abs(c[i] - M[i]) <= 6 for i in range(3))
mask = [[near(px[x, y]) for x in range(W)] for y in range(H)]
def longest(line):
    best = cur = 0
    for v in line:
        cur = cur + 1 if v else 0
        best = max(best, cur)
    return best
rows = [y for y in range(H) if longest(mask[y]) >= W // 14]
cols = [x for x in range(W) if longest([mask[y][x] for y in range(H)]) >= H // 10]
print(cols[0], rows[0], cols[-1] + 1, rows[-1] + 1) if rows and cols else print("none")
PY
}
export JELLYBEAN_GL_ANIM_SLOW=20 JELLYBEAN_GL_ANIM_LOG=1
focus() { awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | tail -1 | sed 's/^ *//'; }
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 4
shot "$OUT/gl-anim-home.png"
gkeys -k Down -k Down -k Down -k Right -k Return; wait_ev library_content; sleep 0.6
shot "$OUT/gl-anim-fade.png"
sleep 4
n0=$(grep -c ' scroll_pos ' "$LOGF")
gkeys -k Down; sleep 3.5
gkeys -k Down
sleep 1.2
shot "$OUT/gl-anim-ring-slide.png"
sleep 2.4
check "the focus is already on card 14, top 1 (the target is instant)" "library card 14 top 1" "$(focus)"
before=$(awk '$2=="card_box"{l=$0} END{print l}' "$LOGF"); shot "$OUT/gl-anim-mid-scroll.png"; after=$(awk '$2=="card_box"{l=$0} END{print l}' "$LOGF")
B=$(box "$OUT/gl-anim-mid-scroll.png"); echo "ring box: $B"
echo "card box before: $before"; echo "card box after: $after"
tracks() { # tracks BOX LOGLINE: the largest difference of the four edges
  awk -v b="$1" -v l="$2" 'BEGIN{split(b,p," "); split(l,q," "); m=0; for(i=1;i<=4;i++){d=p[i]-q[i+2]; if(d<0)d=-d; if(d>m)m=d} print m}'
}
d1=$(tracks "$B" "$before"); d2=$(tracks "$B" "$after"); echo "ring to card: $d1 / $d2 px"
check "the ring box was found" yes "$([ "$B" != none ] && echo yes)"
check "the ring is on the scrolling card within 2 px in the middle of a scroll (GL-82)" yes "$(awk -v a="$d1" -v b="$d2" 'BEGIN{print (a<=2||b<=2)?"yes":"no"}')"
pos=$(awk '$2=="scroll_pos"{print $4}' "$LOGF")
start=$(awk '$2=="scroll_anim"&&$3=="start"{l=$0} END{print l}' "$LOGF"); echo "$start"
mid=$(awk -v s="$(echo "$start" | awk '{print $5}')" -v e="$(echo "$start" | awk '{print $6}')" '$2=="scroll_pos"&&$3==64&&$4>s+1&&$4<e-1{c++} END{print c+0}' "$LOGF")
check "the scroll showed offsets between its start and its end (GL-81)" yes "$([ "$mid" -gt 3 ] && echo yes)"
wait_anim
end=$(awk '$2=="scroll_anim"&&$3=="end"&&$4==64{l=$5} END{print l}' "$LOGF")
tgt=$(echo "$start" | awk '{print $6}')
check "the scroll ends exactly on the whole-row target (GL-81, BRW-17)" "$tgt" "$end"
shot "$OUT/gl-anim-end.png"
B2=$(box "$OUT/gl-anim-end.png"); after=$(awk '$2=="card_box"{l=$0} END{print l}' "$LOGF")
check "at rest the ring is on the card within 2 px (GL-82)" yes "$(awk -v a="$(tracks "$B2" "$after")" 'BEGIN{print (a<=2)?"yes":"no"}')"
gkeys -k Escape; sleep 1
shot "$OUT/gl-anim-back.png"
cleanup; sleep 1
# Animations off: no scroll, same focus.
: >"$LOGF"; unset JELLYBEAN_GL_ANIM_SLOW; export JELLYBEAN_GL_ANIM=0
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 1.5
gkeys -k Down -k Down -k Down -k Right -k Return; wait_ev library_content; sleep 1.5
gkeys -k Down -k Down -k Down
check "animations off: the same focus and top" "library card 21 top 2" "$(focus)"
check "animations off: no scroll animation ran" 0 "$(grep -c ' scroll_anim ' "$LOGF")"
exit $FAILS
