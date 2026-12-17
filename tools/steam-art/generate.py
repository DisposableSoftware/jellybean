"""Draw Jellybean's app icon and Steam library artwork as SVG (PKG-12).

Run through scripts/render-steam-art.sh, which also renders the PNGs. By hand:

    nix-shell tools/steam-art/shell.nix --run 'python3 tools/steam-art/generate.py .'

The argument is the repository root. It writes:

    data/steam/portrait.svg  600x900   library capsule (portrait)
    data/steam/wide.svg      920x430   library capsule (wide, "recent games")
    data/steam/hero.svg      1920x620  library hero, no text, lower left kept quiet for the logo
    data/steam/logo.svg      1280x348  the mark and the name, transparent
    data/io.github.DisposableSoftware.Jellybean.svg  app icon

The scenes are the "single jelly bean" concept: flat Catppuccin mocha, one large mauve bean
with a lavender highlight, a scatter of small beans in the other accent colours. The bean is
one shape, `bean()`, shared by the art and the icon. Text is Inter 800 (tools/steam-art/fonts,
OFL 1.1), shaped with HarfBuzz and converted to paths, so the SVGs need no font to render.

Output is deterministic: the scatter comes from fixed seeds and numbers are rounded to two
decimals.
"""

import math
import os
import random
import sys

import uharfbuzz as hb
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen

APP_ID = "io.github.DisposableSoftware.Jellybean"
NAME = "Jellybean"

# Catppuccin mocha (https://catppuccin.com).
C = dict(
    rosewater="#f5e0dc", flamingo="#f2cdcd", pink="#f5c2e7", mauve="#cba6f7", red="#f38ba8",
    peach="#fab387", yellow="#f9e2af", green="#a6e3a1", teal="#94e2d5", sky="#89dceb",
    blue="#89b4fa", lavender="#b4befe", text="#cdd6f4", overlay0="#6c7086",
    surface1="#45475a", surface0="#313244", base="#1e1e2e", mantle="#181825", crust="#11111b",
)
SCATTER = ["pink", "peach", "yellow", "green", "teal", "sky", "blue", "lavender", "red", "flamingo"]
HEADER = "<!-- Drawn by tools/steam-art/generate.py: edit that, not this file. -->\n"


def fmt(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


def svg(w, h, body, defs=""):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{fmt(w)}" height="{fmt(h)}" '
        f'viewBox="0 0 {fmt(w)} {fmt(h)}">\n'
        + HEADER
        + (f"<defs>{defs}</defs>\n" if defs else "")
        + body
        + "</svg>\n"
    )


# ---------------------------------------------------------------- text

class Font:
    def __init__(self, path):
        self.face = hb.Face(hb.Blob.from_file_path(path))
        self.font = hb.Font(self.face)

    def _shape(self, s, wght, opsz):
        self.font.set_variations({"wght": wght, "opsz": opsz})
        buf = hb.Buffer()
        buf.add_str(s)
        buf.guess_segment_properties()
        hb.shape(self.font, buf, {"kern": True, "liga": True})
        return buf.glyph_infos, buf.glyph_positions

    def width(self, s, size, wght=800, opsz=32, track=-0.02):
        _, pos = self._shape(s, wght, opsz)
        upem = self.face.upem
        return (sum(p.x_advance for p in pos) + track * upem * (len(pos) - 1)) * size / upem

    def fit(self, s, max_w, start, wght=800):
        size = start
        while self.width(s, size, wght) > max_w:
            size -= 1
        return size

    def path(self, s, size, x, y, fill, wght=800, opsz=32, align="start", track=-0.02):
        infos, pos = self._shape(s, wght, opsz)
        upem = self.face.upem
        sc = size / upem
        w = self.width(s, size, wght, opsz, track)
        x -= {"start": 0, "middle": w / 2, "end": w}[align]
        pen = SVGPathPen(None, ntos=fmt)
        cx = 0
        for info, p in zip(infos, pos):
            t = (sc, 0, 0, -sc, x + (cx + p.x_offset) * sc, y - p.y_offset * sc)
            self.font.draw_glyph_with_pen(info.codepoint, TransformPen(pen, t))
            cx += p.x_advance + track * upem
        return f'<path fill="{fill}" d="{pen.getCommands()}"/>\n'


# ---------------------------------------------------------------- the mark

BEAN = (
    "M -50 0 C -50 -28 -20 -34 0 -28 C 20 -22 50 -30 50 -2 "
    "C 50 26 22 34 0 26 C -20 20 -50 28 -50 0 Z"
)


def bean(cx, cy, w, rot, color, shine=True):
    """A jelly bean about w wide, centred on (cx, cy) and turned rot degrees."""
    s = w / 100.0
    g = f'<g transform="translate({fmt(cx)} {fmt(cy)}) rotate({fmt(rot)}) scale({fmt(s)})">\n'
    g += f'<path fill="{C[color]}" d="{BEAN}"/>\n'
    if shine:
        g += (
            f'<path fill="{C["lavender"] if color == "mauve" else C["text"]}" opacity="0.85" '
            'd="M -36 -12 C -30 -22 -14 -26 -2 -22 C -12 -20 -26 -16 -32 -6 C -35 -3 -37 -7 -36 -12 Z"/>\n'
        )
    return g + "</g>\n"


def scatter(seed, n, w, h, keepout, size, rotspread=180):
    """n small beans at fixed pseudo-random places outside the keep-out rectangles."""
    rnd = random.Random(seed)
    out, placed = "", []
    tries = 0
    while len(placed) < n and tries < 5000:
        tries += 1
        x, y = rnd.uniform(0, w), rnd.uniform(0, h)
        r = rnd.uniform(size * 0.6, size)
        if any(a - r < x < b + r and c - r < y < d + r for a, c, b, d in keepout):
            continue
        if any(math.hypot(x - px, y - py) < (r + pr) * 0.9 for px, py, pr in placed):
            continue
        placed.append((x, y, r))
        out += bean(x, y, r, rnd.uniform(-rotspread, rotspread), SCATTER[len(placed) % len(SCATTER)], shine=r > size * 0.7)
    return out


def shadow(cx, cy, w):
    return f'<ellipse cx="{fmt(cx)}" cy="{fmt(cy)}" rx="{fmt(w * 0.5)}" ry="{fmt(w * 0.09)}" fill="{C["crust"]}" opacity="0.55"/>\n'


# ---------------------------------------------------------------- the files

def icon():
    body = f'<rect x="8" y="8" width="112" height="112" rx="22" fill="{C["surface0"]}"/>\n'
    body += shadow(64, 92, 84)
    body += bean(64, 62, 86, -28, "mauve")
    return svg(128, 128, body)


def portrait(font):
    w, h = 600, 900
    body = f'<rect width="{w}" height="{h}" fill="{C["base"]}"/>\n'
    body += f'<rect y="{h - 330}" width="{w}" height="330" fill="{C["mantle"]}"/>\n'
    body += scatter(7, 26, w, h, [(120, 170, 480, 560), (40, 640, 560, 800)], 58)
    body += shadow(300, 520, 330)
    body += bean(300, 400, 340, -28, "mauve")
    size = font.fit(NAME, 520, 120)
    body += font.path(NAME, size, w / 2, 740, C["text"], align="middle")
    return svg(w, h, body)


def wide(font):
    w, h = 920, 430
    body = f'<rect width="{w}" height="{h}" fill="{C["base"]}"/>\n'
    body += f'<rect y="{h - 120}" width="{w}" height="120" fill="{C["mantle"]}"/>\n'
    body += scatter(11, 22, w, h, [(40, 60, 420, 380), (440, 130, 900, 300)], 46)
    body += shadow(220, 330, 300)
    body += bean(220, 220, 300, -26, "mauve")
    size = font.fit(NAME, 430, 110)
    body += font.path(NAME, size, 450, 250, C["text"])
    return svg(w, h, body)


def hero():
    w, h = 1920, 620
    body = f'<rect width="{w}" height="{h}" fill="{C["base"]}"/>\n'
    body += f'<rect y="{h - 190}" width="{w}" height="190" fill="{C["mantle"]}"/>\n'
    # The lower left stays quiet: Steam puts the logo there.
    body += scatter(19, 34, w, h, [(0, 250, 900, 620), (1200, 100, 1830, 590)], 80)
    body += shadow(1500, 520, 520)
    body += bean(1500, 330, 520, -24, "mauve")
    return svg(w, h, body)


def logo(font):
    w, h = 1280, 348
    mark = bean(150, 174, 250, -26, "mauve")
    size = font.fit(NAME, 900, 220)
    return svg(w, h, mark + font.path(NAME, size, 310, 246, C["text"]))


def main(root):
    font = Font(os.path.join(root, "tools/steam-art/fonts/InterVariable.ttf"))
    files = {
        "data/steam/portrait.svg": portrait(font),
        "data/steam/wide.svg": wide(font),
        "data/steam/hero.svg": hero(),
        "data/steam/logo.svg": logo(font),
        f"data/{APP_ID}.svg": icon(),
    }
    for rel, text in files.items():
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)
        print(rel)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else ".")
