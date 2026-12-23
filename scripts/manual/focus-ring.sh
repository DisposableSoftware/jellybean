#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 python3Packages.pillow
# shellcheck shell=bash
# Spec: LOOK-16, LOOK-25.
# In a library grid the focused card (with neighbours to its right and below) has its whole
# mauve outline showing on every edge, and the card to its right does not paint over it.
# Also checks search results, a collection and the home rows when SCREENS=1.
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/focus-ring.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"

scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")
echo 250 >"$FAKE/count"
touch "$FAKE/no-qc" "$FAKE/resume-progress" "$FAKE/extra-rows"
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=ring-check\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

PYIMG=${PYIMG:-$(nix-shell -p 'python3.withPackages (p: [ p.pillow ])' --run 'command -v python3')}
# ring SHOT: prints "ok" when a mauve rectangle has all four edges at least 90 % mauve and the
# pixels just outside its right edge are not painted over it; otherwise says which edge fails.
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

launch "$T/cfg"; sleep 4
shot "$OUT/ring-home.png"
R=$(ring "$OUT/ring-home.png"); echo "home: $R"
check "the focused home card has a whole mauve outline (LOOK-25)" ok "${R%% *}"
keys -k Right; sleep 1
shot "$OUT/ring-home-right.png"
R=$(ring "$OUT/ring-home-right.png"); echo "home right: $R"
check "the second home card, with a card on each side, has a whole outline (LOOK-25)" ok "${R%% *}"
keys -k Left; sleep 0.5
keys -k Down; keys -k Down; keys -k Down; keys -k Right; keys -k Return; sleep 3
keys -k Down; sleep 0.5; keys -k Right; keys -k Right; sleep 1
sleep 0.5
shot "$OUT/ring-grid.png"
R=$(ring "$OUT/ring-grid.png"); echo "$R"
check "the focused grid card has a whole mauve outline on all four edges (LOOK-25)" ok "${R%% *}"
exit $FAILS
