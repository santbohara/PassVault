#!/usr/bin/env python3
"""Draws the PassVault icon (teal rounded square, white shield with a check) and writes every file that
carries it, so that the window, the screens, the tray, menus, taskbar and installers all show the same
picture. This script is the only source; never edit the generated files by hand.

    python3 tools/gen_app_icon.py

It writes:
  * crates/vault-ui/assets/logo.svg          the logo inside the app
  * crates/vault-ui/assets/window-icon.svg   the window icon on Linux, with air around it
  * crates/vault-ui/assets/tray-<size>.png   the tray icon on Windows, one per size
  * crates/vault-ui/assets/tray-panel.png    the tray icon on Linux, with air around it
  * crates/vault-ui/assets/tray-mac.png      the menu bar icon on macOS, with a little air around it
  * packaging/linux/icons/hicolor/...        the icons Linux menus and taskbars look up
  * packaging/windows/passvault.ico          the program, installer, title bar and taskbar on Windows
  * packaging/macos/passvault.icns           the application bundle on macOS

Pure standard library: supersampled rasterisation, then zlib/struct to write the files.
"""
import math
import os
import struct
import zlib

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
ASSETS = os.path.join(ROOT, "crates", "vault-ui", "assets")
HICOLOR = os.path.join(ROOT, "packaging", "linux", "icons", "hicolor")
ICO = os.path.join(ROOT, "packaging", "windows", "passvault.ico")
ICNS = os.path.join(ROOT, "packaging", "macos", "passvault.icns")

TEAL = (11, 122, 111)
WHITE = (255, 255, 255)

# The design, as fractions of the side of the teal square.
CORNER = 0.22
SHIELD_LEFT, SHIELD_TOP, SHOULDER, TIP = 0.22, 0.16, 0.52, 0.84
CHECK = ((0.39, 0.50), (0.47, 0.58), (0.62, 0.40))
CHECK_WIDTH = 0.09

# Up to this side the shield's straight edges are put on pixel borders, so small icons stay sharp.
HINTED = 32

# Every system sizes icons its own way. So that ours looks no bigger than its neighbours, the empty
# margin on each side, as a part of the canvas, is:
APP_MARGIN = 1 / 12  # Linux app icons, as in KDE's own theme (the square covers 10 parts in 12)
PANEL_MARGIN = 3 / 22  # a Linux tray icon: 16 of 22
MENU_BAR_MARGIN = 1 / 18  # the macOS menu bar: 16 of 18 points
WINDOWS_MARGIN = 1 / 24  # Windows app icons, which fill more of their space
# (A Windows tray canvas is itself 16 pixels, so those are drawn full size, as are all Windows icons of
# 20 pixels and less. The macOS application icon follows Apple's grid, in `icns_bytes`.)

# The Windows tray images. Windows shrinks a large picture badly, so the program picks the exact one for
# the screen (see `tray_icon_size` in vault-app).
TRAY_SIZES = (16, 20, 24, 32, 64)
HICOLOR_SIZES = (16, 22, 24, 32, 48, 64, 128, 256, 512)
# 30 and 36 are the taskbar at 125% and 150% screen scale.
ICO_SIZES = (16, 20, 24, 30, 32, 36, 40, 48, 64, 96, 256)
ICNS_SIZES = (
    (b"icp4", 16), (b"icp5", 32), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512),
    (b"ic10", 1024), (b"ic11", 32), (b"ic12", 64), (b"ic13", 256), (b"ic14", 512),
)


# ---- Drawing -----------------------------------------------------------------------------------------

def outline(side):
    """Where the shield's left and top edges fall, and how thick the check is, in a square `side`
    pixels wide."""
    if side > HINTED:
        return SHIELD_LEFT, SHIELD_TOP, CHECK_WIDTH
    left = math.floor(SHIELD_LEFT * side + 0.25) / side
    top = round(SHIELD_TOP * side) / side
    return left, top, max(CHECK_WIDTH, 1.75 / side)


def segment_distance(x, y, start, end):
    (ax, ay), (bx, by) = start, end
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - ax - t * dx, y - ay - t * dy)


def colour_at(u, v, left, top, stroke):
    """The colour at (u, v), each running 0..1 across the square, or None outside it."""
    cx = min(max(u, CORNER), 1 - CORNER)
    cy = min(max(v, CORNER), 1 - CORNER)
    if (u - cx) ** 2 + (v - cy) ** 2 > CORNER * CORNER:
        return None
    half = 0.5 - left
    if v > SHOULDER:
        t = (v - SHOULDER) / (TIP - SHOULDER)
        half = half * (1 - t * t) if t <= 1 else -1.0
    if v < top or abs(u - 0.5) > half:
        return TEAL
    if min(segment_distance(u, v, CHECK[0], CHECK[1]), segment_distance(u, v, CHECK[1], CHECK[2])) <= stroke / 2:
        return TEAL
    return WHITE


def render(size, margin=0):
    """RGBA rows of the icon, `size` pixels wide with `margin` empty pixels on each side."""
    side = size - 2 * margin
    parts = outline(side)
    ss = 8 if size <= 64 else 4

    def sample(x, y):
        return colour_at((x - margin) / side, (y - margin) / side, *parts)

    rows = []
    for py in range(size):
        row = bytearray()
        for px in range(size):
            if size > 128:
                # A large pixel that looks the same at its corners and middle has no edge through it.
                seen = {sample(px + x, py + y) for x, y in ((0, 0), (1, 0), (0, 1), (1, 1), (0.5, 0.5))}
                if len(seen) == 1:
                    colour = seen.pop()
                    row += bytes(colour + (255,)) if colour else bytes(4)
                    continue
            red = green = blue = covered = 0
            for sy in range(ss):
                for sx in range(ss):
                    colour = sample(px + (sx + 0.5) / ss, py + (sy + 0.5) / ss)
                    if colour:
                        red += colour[0]
                        green += colour[1]
                        blue += colour[2]
                        covered += 1
            if covered:
                row += bytes((round(red / covered), round(green / covered), round(blue / covered),
                              round(255 * covered / (ss * ss))))
            else:
                row += bytes(4)
        rows.append(bytes(row))
    return rows


def svg_text(margin=0.0):
    """The same drawing as SVG, on a 64 unit square with `margin` units around it."""
    grid = 64.0

    def num(value):
        return ("%.2f" % value).rstrip("0").rstrip(".")

    def at(fraction):
        return num(margin + fraction * grid)

    teal = "#%02x%02x%02x" % TEAL
    right = 1 - SHIELD_LEFT
    middle = (SHOULDER + TIP) / 2
    # The shield's lower sides are parabolas, which a quadratic curve draws exactly.
    shield = "M%s %sH%sV%sQ%s %s %s %sQ%s %s %s %sZ" % (
        at(SHIELD_LEFT), at(SHIELD_TOP), at(right), at(SHOULDER), at(right), at(middle), at(0.5), at(TIP),
        at(SHIELD_LEFT), at(middle), at(SHIELD_LEFT), at(SHOULDER))
    check = " ".join("%s,%s" % (at(u), at(v)) for u, v in CHECK)
    size = num(grid + 2 * margin)
    return "\n".join((
        '<svg xmlns="http://www.w3.org/2000/svg" width="%s" height="%s" viewBox="0 0 %s %s">'
        % (size, size, size, size),
        "<!-- Generated by tools/gen_app_icon.py. Do not edit. -->",
        '<rect x="%s" y="%s" width="%s" height="%s" rx="%s" fill="%s"/>'
        % (num(margin), num(margin), num(grid), num(grid), num(CORNER * grid), teal),
        '<path d="%s" fill="#ffffff"/>' % shield,
        '<polyline points="%s" fill="none" stroke="%s" stroke-width="%s" stroke-linecap="round" '
        'stroke-linejoin="round"/>' % (check, teal, num(CHECK_WIDTH * grid)),
        "</svg>",
    )) + "\n"


# ---- Files -------------------------------------------------------------------------------------------

_cache = {}


def png_bytes(size, margin=0):
    if (size, margin) not in _cache:
        raw = b"".join(b"\0" + row for row in render(size, margin))

        def chunk(kind, data):
            body = kind + data
            return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

        header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
        _cache[(size, margin)] = (
            b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
        )
    return _cache[(size, margin)]


def windows_margin(size):
    return 0 if size <= 20 else max(1, round(size * WINDOWS_MARGIN))


def dib_bytes(size):
    """An icon image as Windows stores it: a bitmap header, BGRA rows bottom up, then a 1-bit mask."""
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = bytearray()
    for row in reversed(render(size, windows_margin(size))):
        for i in range(0, len(row), 4):
            r, g, b, a = row[i:i + 4]
            pixels += bytes((b, g, r, a))
    mask = bytes(((size + 31) // 32) * 4 * size)  # all zero: the alpha channel does the work
    return header + bytes(pixels) + mask


def ico_bytes(sizes):
    images = [png_bytes(s, windows_margin(s)) if s >= 256 else dib_bytes(s) for s in sizes]
    offset = 6 + 16 * len(sizes)
    directory = struct.pack("<HHH", 0, 1, len(sizes))
    for size, data in zip(sizes, images):
        side = 0 if size >= 256 else size
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return directory + b"".join(images)


def icns_bytes():
    """The macOS icon. Apple's grid puts an 824 unit square in a 1024 unit canvas."""
    body = b""
    for kind, size in ICNS_SIZES:
        data = png_bytes(size, 0 if size <= 16 else round(size * 100 / 1024))
        body += kind + struct.pack(">I", len(data) + 8) + data
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def main():
    write(os.path.join(ASSETS, "logo.svg"), svg_text().encode())
    # On the 64 unit grid, the margin that leaves the square covering 10 parts in 12.
    padded = svg_text(64 * APP_MARGIN / (1 - 2 * APP_MARGIN)).encode()
    write(os.path.join(ASSETS, "window-icon.svg"), padded)
    write(os.path.join(ASSETS, "tray-panel.png"), png_bytes(64, round(64 * PANEL_MARGIN)))
    write(os.path.join(ASSETS, "tray-mac.png"), png_bytes(64, round(64 * MENU_BAR_MARGIN)))
    for size in TRAY_SIZES:
        write(os.path.join(ASSETS, "tray-%d.png" % size), png_bytes(size))
    for size in HICOLOR_SIZES:
        path = os.path.join(HICOLOR, "%dx%d" % (size, size), "apps", "passvault.png")
        write(path, png_bytes(size, round(size * APP_MARGIN)))
    write(os.path.join(HICOLOR, "scalable", "apps", "passvault.svg"), padded)
    write(ICO, ico_bytes(ICO_SIZES))
    write(ICNS, icns_bytes())
    print("icons written")


if __name__ == "__main__":
    main()
