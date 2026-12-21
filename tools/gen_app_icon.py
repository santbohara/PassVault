#!/usr/bin/env python3
"""Draws the PassVault app icon (teal rounded square, white shield with a check) as PNGs
and as the Windows .ico.

Pure standard library: supersampled rasterisation, then zlib/struct to write PNG.
Run: python3 tools/gen_app_icon.py
"""
import struct, zlib, os, math

OUT = os.path.join(os.path.dirname(__file__), "..", "crates", "vault-ui", "assets")
ICO = os.path.join(os.path.dirname(__file__), "..", "packaging", "windows", "passvault.ico")
TEAL = (11, 122, 111)

def in_round_rect(x, y, s, r):
    cx = min(max(x, r), s - r); cy = min(max(y, r), s - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r

def in_shield(u, v):
    # u,v in 0..1 ; shield outline: flat top, curved bottom point
    if not (0.22 <= u <= 0.78 and 0.16 <= v <= 0.84):
        return False
    if v <= 0.52:
        return True
    t = (v - 0.52) / 0.32  # 0..1 down to the point
    half = 0.28 * (1 - t * t)
    return abs(u - 0.5) <= half

def seg_dist(px, py, ax, ay, bx, by):
    dx, dy = bx - ax, by - ay
    t = max(0, min(1, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - ax - t * dx, py - ay - t * dy)

def in_check(u, v):
    w = 0.045
    return (seg_dist(u, v, 0.39, 0.50, 0.47, 0.58) <= w or
            seg_dist(u, v, 0.47, 0.58, 0.62, 0.40) <= w)

def render(size, ss=4):
    rows = []
    n = size * ss
    for py in range(size):
        row = bytearray([0])
        for px in range(size):
            acc = [0, 0, 0, 0]
            for sy in range(ss):
                for sx in range(ss):
                    x = (px * ss + sx + 0.5); y = (py * ss + sy + 0.5)
                    if not in_round_rect(x, y, n, n * 0.22):
                        continue
                    u, v = x / n, y / n
                    white = in_shield(u, v) and not in_check(u, v)
                    c = (255, 255, 255) if white else TEAL
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; acc[3] += 255
            cnt = ss * ss
            a = acc[3] // cnt
            if acc[3]:
                k = acc[3] // 255
                row += bytes((acc[0] // k, acc[1] // k, acc[2] // k, a))
            else:
                row += bytes((0, 0, 0, 0))
        rows.append(bytes(row))
    return rows

def png_bytes(size):
    raw = b"".join(render(size))
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) \
        + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")

def write_png(path, size):
    with open(path, "wb") as f:
        f.write(png_bytes(size))

def dib_bytes(size):
    """An icon image as Windows stores it: a bitmap header, BGRA rows bottom up, then a 1-bit mask."""
    rows = render(size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = bytearray()
    for row in reversed(rows):
        rgba = row[1:]  # drop the PNG filter byte
        for i in range(0, len(rgba), 4):
            r, g, b, a = rgba[i:i + 4]
            pixels += bytes((b, g, r, a))
    mask = bytes(((size + 31) // 32) * 4 * size)  # all zero: the alpha channel does the work
    return header + bytes(pixels) + mask

def write_ico(path, sizes):
    """The icon Windows shows for the program file, its shortcuts and the Start menu."""
    images = [png_bytes(s) if s >= 256 else dib_bytes(s) for s in sizes]
    offset = 6 + 16 * len(sizes)
    directory = struct.pack("<HHH", 0, 1, len(sizes))
    for size, data in zip(sizes, images):
        side = 0 if size >= 256 else size
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    with open(path, "wb") as f:
        f.write(directory + b"".join(images))

os.makedirs(OUT, exist_ok=True)
for name, size in (("icon-256.png", 256), ("tray-64.png", 64)):
    write_png(os.path.join(OUT, name), size)
    print("wrote", name)
write_ico(ICO, (16, 20, 24, 32, 40, 48, 64, 256))
print("wrote", os.path.basename(ICO))
