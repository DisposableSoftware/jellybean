#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 python3Packages.pillow
# shellcheck shell=bash
# Spec: GL-10 (LOOK-25 by construction). Pixel check as scripts/manual/focus-ring.sh: the
# focused home card and a grid card with neighbours to its right and below show a whole mauve
# outline on all four edges, and no neighbour paints over it.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-focus-ring.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
PYIMG=${PYIMG:-$(nix-shell -p 'python3.withPackages (p: [ p.pillow ])' --run 'command -v python3')}
ring() {
  "$PYIMG" -I - "$1" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
W, H = im.size
px = im.load()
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
if not rows or not cols:
    print("no ring: no long mauve line", len(rows), len(cols)); sys.exit()
top, bottom, left, right = rows[0], rows[-1], cols[0], cols[-1]
def cover(pts):
    pts = list(pts)
    return sum(mask[y][x] for x, y in pts) / len(pts)
inner = 12
edges = {
    "top": cover((x, y) for x in range(left + inner, right - inner) for y in range(top, top + 3)),
    "bottom": cover((x, y) for x in range(left + inner, right - inner) for y in range(bottom - 2, bottom + 1)),
    "left": cover((x, y) for y in range(top + inner, bottom - inner) for x in range(left, left + 3)),
    "right": cover((x, y) for y in range(top + inner, bottom - inner) for x in range(right - 2, right + 1)),
}
bad = [f"{k}={v:.2f}" for k, v in edges.items() if v < 0.9]
print("ok" if not bad else "weak edge " + " ".join(bad), f"box=({left},{top})-({right},{bottom})")
PY
}
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev home_content; sleep 2
shot "$OUT/gl-ring-home.png"
R=$(ring "$OUT/gl-ring-home.png"); echo "home: $R"
check "the focused home card has a whole mauve outline (GL-10)" ok "${R%% *}"
gkeys -k Right; sleep 0.6
shot "$OUT/gl-ring-home-right.png"
R=$(ring "$OUT/gl-ring-home-right.png"); echo "home right: $R"
check "a home card with a card on each side has a whole outline (GL-10)" ok "${R%% *}"
gkeys -k Left; gkeys -k Down -k Down -k Down -k Right -k Return; wait_ev library_content; sleep 2
gkeys -k Down; gkeys -k Right -k Right; sleep 0.8
shot "$OUT/gl-ring-grid.png"
R=$(ring "$OUT/gl-ring-grid.png"); echo "grid: $R"
check "the focused grid card has a whole mauve outline on all four edges (GL-10)" ok "${R%% *}"
gkeys -k Down -k Down -k Down; sleep 0.8
shot "$OUT/gl-ring-grid-scrolled.png"
R=$(ring "$OUT/gl-ring-grid-scrolled.png"); echo "grid scrolled: $R"
check "after a row-snapped scroll the outline is still whole (GL-10)" ok "${R%% *}"
cp "$OUT"/gl-ring*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
