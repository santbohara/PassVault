#!/usr/bin/env python3
"""Generates crates/vault-ui/ui/icons.slint: every icon of the interface as vector paths.

The icons are stroke icons on a 24x24 grid in the style of the Lucide set (ISC licence), taken from the
design mock-up in design/canvas and extended where the application needs more. They are drawn as Slint
`Path` items, so they stay sharp at any scale, take their colour from the theme, and need no image
decoder in the program.

Run from the repository root:  python3 tools/gen_icons.py
"""

from pathlib import Path

# name -> list of shapes. A shape is ("path", d) | ("circle", cx, cy, r) | ("rect", x, y, w, h, rx).
ICONS = {
    "close": [("path", "M6 6l12 12M18 6 6 18")],
    "chevron-down": [("path", "m6 9 6 6 6-6")],
    "chevron-up": [("path", "m6 15 6-6 6 6")],
    "chevron-right": [("path", "m9 6 6 6-6 6")],
    "check": [("path", "m5 12 5 5L20 7")],
    "plus": [("path", "M12 5v14M5 12h14")],
    "sort": [("path", "M7 4v16M3.5 16.5 7 20l3.5-3.5M17 20V4M13.5 7.5 17 4l3.5 3.5")],
    "minus": [("path", "M5 12h14")],
    "eye": [("path", "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"), ("circle", 12, 12, 3)],
    "eye-off": [
        ("path", "M3 3l18 18"),
        ("path", "M10.6 6.1A10 10 0 0 1 12 6c6.5 0 10 6 10 6a17 17 0 0 1-3.2 3.9M6.6 6.7C3.9 8.4 2 12 2 12s3.5 6 10 6a10 10 0 0 0 4-.8"),
    ],
    "dice": [
        ("rect", 4, 4, 16, 16, 3),
        ("circle", 9, 9, 1),
        ("circle", 15, 9, 1),
        ("circle", 9, 15, 1),
        ("circle", 15, 15, 1),
    ],
    "paperclip": [("path", "m20 11-8.5 8.5a5 5 0 0 1-7-7L13 4a3.5 3.5 0 0 1 5 5l-8.5 8.5a2 2 0 0 1-3-3L14 7")],
    "refresh": [("path", "M20 11a8 8 0 0 0-14.5-3M4 5v4h4M4 13a8 8 0 0 0 14.5 3M20 19v-4h-4")],
    "copy": [("rect", 9, 9, 11, 11, 2), ("path", "M5 15V6a2 2 0 0 1 2-2h9")],
    "shield-check": [("path", "M12 3l8 3v6c0 4.5-3.2 8-8 9-4.8-1-8-4.5-8-9V6z"), ("path", "m9 12 2 2 4-4")],
    "shield": [("path", "M12 3l8 3v6c0 4.5-3.2 8-8 9-4.8-1-8-4.5-8-9V6z")],
    "search": [("circle", 11, 11, 7), ("path", "m20 20-3.5-3.5")],
    "view-list": [("rect", 4, 4, 16, 6, 1.5), ("rect", 4, 14, 16, 6, 1.5)],
    "view-table": [("rect", 3, 4, 18, 16, 2), ("path", "M3 10h18M3 15h18M9 10v10")],
    "sidebar": [("rect", 3, 4, 18, 16, 2), ("path", "M9 4v16")],
    "activity": [("path", "M3 12h4l2-5 4 10 2-5h6")],
    "sliders": [
        ("path", "M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0"),
        ("circle", 16, 6, 2),
        ("circle", 10, 12, 2),
        ("circle", 18, 18, 2),
    ],
    "lock": [("rect", 4, 11, 16, 10, 2), ("path", "M8 11V7a4 4 0 0 1 8 0v4")],
    "unlock": [("rect", 4, 11, 16, 10, 2), ("path", "M8 11V7a4 4 0 0 1 7.5-2")],
    "list": [("path", "M8 6h13M8 12h13M8 18h13M3 6h0M3 12h0M3 18h0")],
    "star": [("path", "m12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z")],
    "clock": [("circle", 12, 12, 9), ("path", "M12 7v5l3 2")],
    "alert": [("path", "M12 4 2.5 20h19z"), ("path", "M12 10v5M12 18h0")],
    "info": [("circle", 12, 12, 9), ("path", "M12 11v5M12 8h0")],
    "folder": [("path", "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")],
    "folder-open": [("path", "M3 8V7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v1M3 8l1.8 9.2A2 2 0 0 0 6.8 19h10.4a2 2 0 0 0 2-1.6L21 10a1 1 0 0 0-1-1.2H4a1 1 0 0 0-1 1.2z")],
    "trash": [("path", "M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3")],
    "edit": [("path", "M4 20h4L19 9l-4-4L4 16z")],
    "more": [("circle", 5, 12, 1), ("circle", 12, 12, 1), ("circle", 19, 12, 1)],
    "key": [("circle", 8, 15, 4), ("path", "m11 12 9-9M17 6l3 3M14 9l2 2")],
    "sun": [
        ("circle", 12, 12, 4),
        ("path", "M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4"),
    ],
    "moon": [("path", "M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z")],
    "monitor": [("rect", 3, 4, 18, 12, 2), ("path", "M8 20h8M12 16v4")],
    "globe": [("circle", 12, 12, 9), ("path", "M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18")],
    "file": [("path", "M6 3h8l4 4v14H6z"), ("path", "M14 3v4h4")],
    "download": [("path", "M12 4v11M7 11l5 5 5-5M5 20h14")],
    "external": [("path", "M14 4h6v6M20 4 10 14M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5")],
    "home": [("path", "M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z")],
    "user": [("circle", 12, 8, 4), ("path", "M4 21a8 8 0 0 1 16 0")],
    "tag": [("path", "M3 12V4h8l10 10-8 8z"), ("circle", 7.5, 8.5, 1)],
    "arrow-up": [("path", "M12 19V5M6 11l6-6 6 6")],
    "arrow-down": [("path", "M12 5v14M6 13l6 6 6-6")],
    "restore": [("path", "M4 9h11a5 5 0 0 1 0 10H8M4 9l4-4M4 9l4 4")],
    "tray": [("rect", 3, 4, 18, 16, 2), ("path", "M3 14h5l1 3h6l1-3h5")],
    "clipboard": [("rect", 6, 5, 12, 16, 2), ("path", "M9 5V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v1M9 12h6M9 16h4")],
}


def fmt(n):
    return ("%g" % n)


def to_path(shape):
    kind = shape[0]
    if kind == "path":
        return shape[1]
    if kind == "circle":
        _, cx, cy, r = shape
        return f"M{fmt(cx - r)} {fmt(cy)}a{fmt(r)} {fmt(r)} 0 1 0 {fmt(2 * r)} 0a{fmt(r)} {fmt(r)} 0 1 0 {fmt(-2 * r)} 0z"
    if kind == "rect":
        _, x, y, w, h, rx = shape
        r = fmt(rx)
        return (
            f"M{fmt(x + rx)} {fmt(y)}h{fmt(w - 2 * rx)}a{r} {r} 0 0 1 {r} {r}v{fmt(h - 2 * rx)}"
            f"a{r} {r} 0 0 1 -{r} {r}h{fmt(-(w - 2 * rx))}a{r} {r} 0 0 1 -{r} -{r}v{fmt(-(h - 2 * rx))}"
            f"a{r} {r} 0 0 1 {r} -{r}z"
        )
    raise ValueError(kind)


HEADER = """// GENERATED by tools/gen_icons.py. Do not edit by hand; change the script and run it again.
//
// Stroke icons on a 24x24 grid in the style of the Lucide set (ISC licence).

// One stroke of an icon. The path scales with the icon; the line width is set by `Icon`.
component Stroke inherits Path {
    in property <brush> ink;
    in property <length> line-width;
    in property <bool> solid;
    viewbox-width: 24;
    viewbox-height: 24;
    stroke: root.ink;
    stroke-width: root.line-width;
    stroke-line-cap: round;
    stroke-line-join: round;
    fill: root.solid ? root.ink : transparent;
}

/// A named icon. `size` is the width and height; `solid` fills closed shapes (a starred entry).
export component Icon {
    in property <string> name;
    in property <brush> color: #000000;
    in property <length> size: 18px;
    in property <bool> solid: false;
    width: root.size;
    height: root.size;
    accessible-role: none;

"""


def main():
    out = [HEADER]
    for name, shapes in ICONS.items():
        for shape in shapes:
            d = to_path(shape)
            out.append(
                f'    if root.name == "{name}": Stroke {{ width: root.size; height: root.size; ink: root.color;\n'
                f'        line-width: root.size * 1.8 / 24; solid: root.solid; commands: "{d}"; }}\n'
            )
    out.append("}\n\n")
    names = ", ".join(f'"{n}"' for n in ICONS)
    out.append(f"// All icon names, for the icon sheet used in screenshot tests.\nexport global IconNames {{\n    out property <[string]> all: [{names}];\n}}\n")
    target = Path(__file__).resolve().parent.parent / "crates" / "vault-ui" / "ui" / "icons.slint"
    target.write_text("".join(out))
    print(f"wrote {target.relative_to(target.parents[3])} with {len(ICONS)} icons")


if __name__ == "__main__":
    main()
