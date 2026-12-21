#!/usr/bin/env python3
"""Makes the picture in the README: one screen, light on the left of a slanted line and dark on the right.

    PASSVAULT_SCREENSHOTS=target/screens cargo test -p vault-ui --test screens vault_list_view
    python3 tools/gen_readme_screenshot.py target/screens

Needs only the standard library. Reads the 8-bit RGB PNGs the screen tests write.
"""
import os
import struct
import sys
import zlib

OUT = os.path.join(os.path.dirname(__file__), "..", "docs", "images", "vault-light-dark.png")
# Where the line crosses the top and the bottom edge, as parts of the width. It averages one half.
TOP, BOTTOM = 0.58, 0.42
EDGE = (11, 122, 111)


def read_png(path):
    with open(path, "rb") as f:
        data = f.read()
    pos, idat = 8, b""
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if (depth, colour, interlace) != (8, 2, 0):
                sys.exit(f"{path}: expected a plain 8-bit RGB picture")
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    raw = zlib.decompress(idat)
    stride = width * 3
    rows, above = [], bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        method, row = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        for i in range(stride):
            left = row[i - 3] if i >= 3 else 0
            up = above[i]
            corner = above[i - 3] if i >= 3 else 0
            if method == 1:
                add = left
            elif method == 2:
                add = up
            elif method == 3:
                add = (left + up) // 2
            elif method == 4:
                guess = left + up - corner
                add = min((left, up, corner), key=lambda v: abs(guess - v))
            else:
                add = 0
            row[i] = (row[i] + add) & 0xFF
        rows.append(row)
        above = row
    return width, height, rows


def write_png(path, width, height, rows):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    # "Up" filtering: flat areas repeat from row to row, so the file comes out small.
    raw, above = bytearray(), bytearray(width * 3)
    for row in rows:
        raw.append(2)
        raw += bytes((a - b) & 0xFF for a, b in zip(row, above))
        above = row
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n"
                + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
                + chunk(b"IEND", b""))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    width, height, light = read_png(os.path.join(sys.argv[1], "vault-list-light.png"))
    size = read_png(os.path.join(sys.argv[1], "readme-dark.png"))
    if size[:2] != (width, height):
        sys.exit("the two pictures differ in size")
    dark = size[2]
    rows = []
    for y in range(height):
        cut = width * (TOP + (BOTTOM - TOP) * y / (height - 1))
        row = bytearray()
        for x in range(width):
            a, b = light[y][x * 3:x * 3 + 3], dark[y][x * 3:x * 3 + 3]
            # How much of this pixel lies right of the line: blending keeps the slant smooth.
            right = min(max(x + 1 - cut, 0.0), 1.0)
            pixel = [round(p * (1 - right) + q * right) for p, q in zip(a, b)]
            line = max(0.0, min(1.0, 2.0 - abs(x + 0.5 - cut)))
            row += bytes(round(p * (1 - line) + e * line) for p, e in zip(pixel, EDGE))
        rows.append(row)
    write_png(OUT, width, height, rows)
    print("wrote", os.path.relpath(OUT))


if __name__ == "__main__":
    main()
