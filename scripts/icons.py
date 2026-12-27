#!/usr/bin/env python3
"""Chausar's icons, from the owner's artwork (docs/design/brand.md).

- App, installer and web icons: the existing icon.svg, unchanged, rasterised here. The Mac icon
  sits on Apple's grid (824 of 1024 with 100 margins); web and Windows icons are full bleed.
- Menu bar and tray: the two-tile logo (37 unit box, tiles 18, corner 4.5, gap 1) as
  single-colour template images. idle: the logo. work-1..3: the second tile stepping round the
  square. needs: the logo and a small dot.

Standard library only. Usage: scripts/icons.py SOURCE_SVG OUT_DIR
"""
import os, re, struct, sys, zlib

def rects_of(svg_text):
    vb = [float(v) for v in re.search(r'viewBox="([^"]+)"', svg_text).group(1).split()]
    out = []
    for m in re.finditer(r"<rect([^>]*)/>", svg_text):
        a = dict(re.findall(r'(\w+)="([^"]*)"', m.group(1)))
        fill = a.get("fill", "#000000").lstrip("#")
        out.append((float(a.get("x", 0)), float(a.get("y", 0)), float(a["width"]), float(a["height"]),
                    float(a.get("rx", 0)), tuple(int(fill[i:i + 2], 16) for i in (0, 2, 4)) + (255,), None))
    return vb[2], out

def inside(px, py, r):
    x, y, w, h, rx, _, _ = r
    if px < x or py < y or px > x + w or py > y + h:
        return False
    cx = min(max(px, x + rx), x + w - rx)
    cy = min(max(py, y + rx), y + h - rx)
    return (px - cx) ** 2 + (py - cy) ** 2 <= rx * rx

def stroke_inside(px, py, r, width):
    """For an open place: the outline of a rounded tile."""
    x, y, w, h, rx, c, _ = r
    if not inside(px, py, r):
        return False
    inner = (x + width, y + width, w - 2 * width, h - 2 * width, max(rx - width, 0), c, None)
    return not inside(px, py, inner)

def render(size, box, shapes, offset=0.0, scale_to=None, ss=3):
    """Shapes in a `box`-unit square, drawn into `size` px (optionally inset by `offset` px)."""
    span = scale_to if scale_to else size
    k = span / box
    raw = bytearray()
    for j in range(size):
        raw.append(0)
        for i in range(size):
            acc = [0, 0, 0, 0]
            for sj in range(ss):
                for si in range(ss):
                    ux = ((i + (si + 0.5) / ss) - offset) / k
                    uy = ((j + (sj + 0.5) / ss) - offset) / k
                    col = None
                    for s in shapes:
                        hit = stroke_inside(ux, uy, s, s[6]) if s[6] else inside(ux, uy, s)
                        if hit:
                            col = s[5]
                    if col:
                        a = col[3]
                        acc[0] += col[0] * a; acc[1] += col[1] * a; acc[2] += col[2] * a; acc[3] += a
            n = ss * ss
            alpha = acc[3] / n
            if acc[3]:
                raw += bytes((round(acc[0] / acc[3]), round(acc[1] / acc[3]), round(acc[2] / acc[3]), round(alpha)))
            else:
                raw += b"\0\0\0\0"
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))

# The two-tile logo in its 37-unit box.
BLACK = (0, 0, 0, 255)
PLACES = {"tl": (0, 0), "tr": (19, 0), "bl": (0, 19), "br": (19, 19)}
def tile(place, open_place=False):
    x, y = PLACES[place]
    return (x, y, 18, 18, 4.5, BLACK, 2.0 if open_place else None)
TRAY = {
    "idle": [tile("tl"), tile("br")],
    # The second tile steps round the square, clockwise, through the free places.
    "work-1": [tile("tl"), tile("tr")],
    "work-2": [tile("tl"), tile("br")],
    "work-3": [tile("tl"), tile("bl")],
    # Needs you: the plain logo and a small dot in its free corner, as Mac apps usually show it.
    "needs": [tile("tl"), tile("br"), (26, 0, 11, 11, 5.5, BLACK, None)],
}

if __name__ == "__main__":
    src, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    text = open(src).read()
    box, shapes = rects_of(text)
    open(os.path.join(out, "icon.svg"), "w").write(text)
    jobs = [("icon-512.png", 512, None, 0), ("icon-192.png", 192, None, 0), ("maskable-512.png", 512, None, 0),
            ("apple-touch-icon.png", 180, None, 0), ("icon-full-1024.png", 1024, None, 0),
            # Apple's grid: the 824 px body centred on a 1024 canvas.
            ("icon-mac-1024.png", 1024, 824, 100)]
    for name, size, span, off in jobs:
        open(os.path.join(out, name), "wb").write(render(size, box, shapes, off, span, ss=2 if size >= 1024 else 3))
    tray = os.path.join(out, "tray")
    os.makedirs(tray, exist_ok=True)
    for name, sh in TRAY.items():
        # 22 pt menu bar at 2x: 44 px, the 37-unit box with a little air.
        open(os.path.join(tray, f"{name}.png"), "wb").write(render(44, 37, sh, offset=3, scale_to=38, ss=4))
