#!/usr/bin/env python3
"""Generates crates/vault-ui/ui/palettes.slint: the colour palettes offered in Settings > Appearance.

Every palette has a light and a dark scheme. Most are named after a well-known terminal or editor palette;
its colours are listed below as its authors published them. A palette made for a terminal says nothing about
borders, hover or buttons, and some of its colours cannot be read as small text, so the rest is worked out
here: surfaces are mixed from the background and the text colour, and a colour used for text is made lighter
or darker, keeping its hue, until it reaches the contrast that WCAG asks for (4.5 to 1; 7 to 1 in the
high-contrast palette). `crates/vault-ui/tests/palettes.rs` measures the result.

Run from the repository root:  python3 tools/gen_palettes.py
The order and the short names must match `PALETTES` in crates/vault-app/src/settings.rs.
"""

from pathlib import Path

# ---- the palettes --------------------------------------------------------------------------------------
# "hues" are the colours an entry can have and an accent can be, always in this order:
#   green (or teal), blue, orange, violet, pink, neutral.  "own" is the one the palette uses as its accent.
# Anything else that is given (line, muted, solid, ...) is used as it is instead of being worked out.

OWN_HUES_DARK = "2DBFAA 6EA3FF FB923C A78BFA F472B6 CBD5E1"
OWN_HUES_LIGHT = "0B7A6F 1D5FCE B45309 6B3FD6 C21F6B 374151"

PALETTES = [
    ("passvault", "PassVault", {
        "dark": dict(bg="0D1014", surface="14181E", raised="1A2028", line="262E39", hover="1A2028",
                     text="E9EDF2", muted="A0AAB8", hues=OWN_HUES_DARK, own=0, red="FF8A80", yellow="F2A34A",
                     soft="12312C 14233F 3A2210 241A45 3A1428 2A313C",
                     ink="4FDCC7 8DB7FF FDAE6B C0A8FF F79CCB E2E8F0"),
        "light": dict(bg="F4F5F7", surface="FFFFFF", raised="F9FAFB", line="E2E5EA", hover="ECEEF2",
                      text="161A20", muted="5A6372", hues=OWN_HUES_LIGHT, own=0, red="B42318", yellow="9A4A08",
                      soft="E1F3F0 E3ECFB FDEBD6 EEE8FB FBE6EF E5E7EB",
                      ink="0B6B61 1A4FB0 924208 5A31BE A3195A 1F2937"),
    }),
    ("soft", "Soft", {
        "dark": dict(bg="22272E", surface="2D333B", raised="333A43", line="444C56", hover="373E47",
                     text="CDD9E5", muted="A3B0BE", hues=OWN_HUES_DARK, own=0, red="FF938A", yellow="F2A34A"),
        "light": dict(bg="F3F1EC", surface="FBFAF7", raised="F6F4EF", line="DEDACF", hover="EBE8E0",
                      text="1F1D1A", muted="66615A", hues=OWN_HUES_LIGHT, own=0, red="B42318", yellow="9A4A08"),
    }),
    ("midnight", "Midnight", {
        "dark": dict(bg="0B1020", surface="111830", raised="172040", line="26325A", hover="172040",
                     text="E6EBFA", muted="9FABCB", hues=OWN_HUES_DARK, own=1, red="FF8A80", yellow="F2A34A"),
        "light": dict(bg="EEF2FB", surface="FFFFFF", raised="F6F8FD", line="D9E0F2", hover="E7ECF8",
                      text="111830", muted="535E7E", hues=OWN_HUES_LIGHT, own=1, red="B42318", yellow="9A4A08"),
    }),
    ("contrast", "High contrast", {
        "dark": dict(ratio=7, bg="000000", surface="0A0C10", raised="151B23", line="7A828E", hover="1C232C",
                     text="FFFFFF", muted="C9D1D9", hues=OWN_HUES_DARK, own=0, red="FF9A92", yellow="FFB757"),
        "light": dict(ratio=7, bg="FFFFFF", surface="FFFFFF", raised="F2F2F2", line="7B828C", hover="E4E4E4",
                      text="000000", muted="353B44", hues=OWN_HUES_LIGHT, own=0, red="A0111F", yellow="7A3B00"),
    }),
    ("gnome", "GNOME", {
        "dark": dict(bg="1D1D20", surface="28282C", text="FFFFFF", own=1, red="ED333B", yellow="F5C211",
                     hues="2EC27E 3584E4 FF7800 C061CB D56199 9A9996"),
        "light": dict(bg="F3F3F4", surface="FFFFFF", text="2E3436", own=1, red="E01B24", yellow="E5A50A",
                      hues="26A269 1C71D8 E66100 9141AC D56199 5E5C64"),
    }),
    ("nord", "Nord", {
        "dark": dict(bg="2E3440", surface="353C4A", text="ECEFF4", own=0, red="BF616A", yellow="EBCB8B",
                     hues="88C0D0 81A1C1 D08770 B48EAD D5889F D8DEE9"),
        "light": dict(bg="E5E9F0", surface="F4F6FA", text="2E3440", own=1, red="BF616A", yellow="D08770",
                      hues="8FBCBB 5E81AC D08770 B48EAD BF6A86 4C566A"),
    }),
    ("campbell", "Campbell", {
        "dark": dict(bg="0C0C0C", surface="161616", text="CCCCCC", own=1, red="E74856", yellow="F9F1A5",
                     hues="16C60C 3B78FF C19C00 9A5BD6 B4009E 767676"),
        "light": dict(bg="F2F2F2", surface="FFFFFF", text="0C0C0C", own=1, red="C50F1F", yellow="C19C00",
                      hues="13A10E 0037DA C19C00 881798 B4009E 767676"),
    }),
    ("dracula", "Dracula", {
        "dark": dict(bg="21222C", surface="282A36", text="F8F8F2", own=3, red="FF5555", yellow="F1FA8C",
                     hues="50FA7B 8BE9FD FFB86C BD93F9 FF79C6 6272A4"),
        "light": dict(bg="F5F0DC", surface="FFFBEB", text="1F1F1F", own=3, red="CB3A2A", yellow="846E15",
                      hues="14710A 036A96 A34D14 644AC9 A3144D 6C664B"),
    }),
    ("gruvbox", "Gruvbox", {
        "dark": dict(bg="1D2021", surface="282828", text="EBDBB2", own=2, red="FB4934", yellow="FABD2F",
                     hues="B8BB26 83A598 FE8019 B58CC6 D3869B A89984"),
        "light": dict(bg="F2E5BC", surface="FBF1C7", text="3C3836", own=2, red="9D0006", yellow="B57614",
                      hues="79740E 076678 AF3A03 76508F 8F3F71 7C6F64"),
    }),
    ("horizon", "Horizon", {
        "dark": dict(bg="1C1E26", surface="232530", text="D5D8DA", own=4, red="F43E5C", yellow="FAC29A",
                     hues="29D398 26BBD9 F09383 B877DB E95678 9DA0A2"),
        "light": dict(bg="F9E3DC", surface="FDF0ED", text="1A1C23", own=4, red="DA103F", yellow="F77D26",
                      hues="1EB980 1D8991 F77D26 8A31AA DC3B64 6A6E77"),
    }),
    ("linux", "Linux", {
        "dark": dict(bg="000000", surface="0E0E0E", text="C4C4C4", own=0, red="AA0000", yellow="FFFF55",
                     hues="00AA00 5555FF AA5500 AA00AA FF55FF AAAAAA"),
        "light": dict(bg="EFEFEF", surface="FFFFFF", text="000000", own=0, red="AA0000", yellow="AA5500",
                      hues="00AA00 0000AA AA5500 AA00AA D633D6 555555"),
    }),
    ("solarized", "Solarized", {
        "dark": dict(bg="002B36", surface="073642", text="B7C3C3", own=1, red="DC322F", yellow="B58900",
                     hues="2AA198 268BD2 CB4B16 6C71C4 D33682 93A1A1"),
        "light": dict(bg="EEE8D5", surface="FDF6E3", text="37505A", own=1, red="DC322F", yellow="B58900",
                      hues="2AA198 268BD2 CB4B16 6C71C4 D33682 657B83"),
    }),
    ("tango", "Tango", {
        "dark": dict(bg="2E3436", surface="383E40", text="EEEEEC", own=1, red="EF2929", yellow="FCE94F",
                     hues="8AE234 729FCF FCAF3E AD7FA8 E06C9F BABDB6"),
        "light": dict(bg="EEEEEC", surface="FFFFFF", text="2E3436", own=1, red="CC0000", yellow="C4A000",
                      hues="4E9A06 3465A4 CE5C00 75507B B83A74 555753"),
    }),
    ("vscode", "VS Code", {
        "dark": dict(bg="181818", surface="1F1F1F", text="D4D4D4", own=1, red="F14C4C", yellow="E5C07B",
                     hues="23D18B 0078D4 CE9178 B180D7 D670D6 9D9D9D"),
        "light": dict(bg="F8F8F8", surface="FFFFFF", text="3B3B3B", own=1, red="CD3131", yellow="BF8803",
                      hues="107C10 005FB8 A35200 652D90 BC05BC 616161"),
    }),
    ("xterm", "XTerm", {
        "dark": dict(bg="000000", surface="0E0E0E", text="E5E5E5", own=1, red="CD0000", yellow="CDCD00",
                     hues="00CD00 00CDCD CD8500 5C5CFF CD00CD 7F7F7F"),
        "light": dict(bg="F0F0F0", surface="FFFFFF", text="000000", own=1, red="CD0000", yellow="CD8500",
                      hues="00CD00 00A0A0 CD6600 0000EE CD00CD 7F7F7F"),
    }),
]

# ---- colour arithmetic ---------------------------------------------------------------------------------


def rgb(text):
    return tuple(int(text[i:i + 2], 16) / 255 for i in (0, 2, 4))


def hexed(c):
    return "#" + "".join(f"{round(min(max(v, 0), 1) * 255):02X}" for v in c)


def linear(v):
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4


def gamma(v):
    return v * 12.92 if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055


def luminance(c):
    r, g, b = (linear(v) for v in c)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    hi, lo = sorted((luminance(a), luminance(b)), reverse=True)
    return (hi + 0.05) / (lo + 0.05)


def mix(a, b, part):
    """`part` of b in a."""
    return tuple(x + (y - x) * part for x, y in zip(a, b))


def to_oklab(c):
    r, g, b = (linear(v) for v in c)
    l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) ** (1 / 3)
    m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) ** (1 / 3)
    s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b) ** (1 / 3)
    return (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s)


def from_oklab(lab):
    """The nearest colour a screen can show, giving up colourfulness and never lightness or hue."""
    light, a, b = lab
    for step in range(41):
        keep = 1 - step / 40
        l = (light + 0.3963377774 * a * keep + 0.2158037573 * b * keep) ** 3
        m = (light - 0.1055613458 * a * keep - 0.0638541728 * b * keep) ** 3
        s = (light - 0.0894841775 * a * keep - 1.2914855480 * b * keep) ** 3
        out = (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
               -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
               -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)
        if all(-0.0005 <= v <= 1.0005 for v in out):
            return tuple(gamma(min(max(v, 0), 1)) for v in out)
    raise AssertionError(lab)


def fit(colour, behind, ratio, lighter):
    """`colour` made lighter (or darker) until it stands out from everything in `behind`."""
    light, a, b = to_oklab(colour)
    # A little above the limit, because the colours are rounded to 8 bits afterwards.
    while min(contrast(colour, c) for c in behind) < ratio + 0.03:
        light += 0.004 if lighter else -0.004
        if not 0 <= light <= 1:
            raise AssertionError((hexed(colour), [hexed(c) for c in behind], ratio))
        colour = from_oklab((light, a, b))
    return colour


# ---- a scheme ------------------------------------------------------------------------------------------


def button(hue, surface, dark, ratio):
    """A filled button: the colour, and the text on it."""
    white, ink = rgb("FFFFFF"), mix(hue, rgb("000000"), 0.88)
    if contrast(hue, white) >= 3.6 or not dark:
        solid = fit(hue, [white], ratio, lighter=False)
        # On a dark page a button darkened this far may no longer be seen.
        if not dark or contrast(solid, surface) >= 2.2:
            return solid, white
    return fit(fit(hue, [surface], 3, lighter=True), [ink], ratio, lighter=True), ink


def scheme(given, dark):
    ratio = given.get("ratio", 4.5)
    bg, surface, text = (rgb(given[k]) for k in ("bg", "surface", "text"))
    hues = [rgb(h) for h in given["hues"].split()]
    red, yellow = rgb(given["red"]), rgb(given["yellow"])
    many = lambda key, made: [rgb(h) for h in given[key].split()] if key in given else made
    one = lambda key, made: rgb(given[key]) if key in given else made

    raised = one("raised", mix(surface, text if dark else bg, 0.035 if dark else 0.45))
    hover = one("hover", mix(surface, text, 0.07 if dark else 0.06))
    line = one("line", mix(surface, text, 0.15 if dark else 0.13))
    soft = many("soft", [mix(surface, h, 0.20 if dark else 0.13) for h in hues])
    tint = [mix(surface, h, 0.26 if dark else 0.17) for h in hues]
    pages = [bg, surface, raised, hover]
    text = fit(fit(text, [bg, surface], 7, lighter=dark), pages + soft, ratio, lighter=dark)
    muted = fit(one("muted", mix(text, surface, 0.34)), pages + soft, ratio, lighter=dark)
    # As text a colour has to be readable everywhere it is used: on the pages, on a selected row of any
    # accent, and on its own tile.
    ink = [fit(i, pages + [s, t], ratio, lighter=dark) for i, s, t in zip(many("ink", hues), soft, tint)]
    buttons = [button(h, surface, dark, ratio) for h in hues]
    # On a light page a dark yellow only looks like mud, so the box of a warning and the star of a favourite
    # start from amber there.
    amber = yellow if dark else rgb("F5A524")
    warn_soft = mix(surface, amber, 0.16)
    danger_soft = mix(surface, red, 0.18 if dark else 0.10)
    danger_solid, danger_on = button(red, surface, dark, ratio)
    return {
        "own": given["own"],
        "bg": bg, "surface": surface, "raised": raised, "line": line, "hover": hover,
        "text": text, "muted": muted,
        "warn": fit(yellow, pages + soft + [warn_soft], ratio, lighter=dark), "warn-soft": warn_soft,
        "star": fit(amber, pages + soft, 3 if ratio < 7 else ratio, lighter=dark),
        "danger": fit(red, pages + soft + [danger_soft], ratio, lighter=dark), "danger-soft": danger_soft,
        "danger-solid": danger_solid, "on-danger": danger_on,
        "info": ink[1], "good": fit(ink[0], pages + soft, ratio, lighter=dark),
        "swatches": [red, hues[2], hues[0], hues[1], hues[3], hues[4]],
        "solid": [s for s, _ in buttons], "on-solid": [o for _, o in buttons],
        "soft": soft, "ink": ink, "tint": tint,
    }


def literal(values):
    out = []
    for key, value in values.items():
        if isinstance(value, int):
            out.append(f"{key}: {value}")
        elif isinstance(value, list):
            out.append(f"{key}: [{', '.join(hexed(c) for c in value)}]")
        else:
            out.append(f"{key}: {hexed(value)}")
    return "{ " + ", ".join(out) + " }"


HEAD = """// GENERATED by tools/gen_palettes.py. Do not edit by hand; change the script and run it again.

/// One look of the interface: every colour it uses. The lists have six colours each, always in this order:
/// green (or teal), blue, orange, violet, pink, neutral.
export struct Scheme {
    /// Which of the six the palette uses as its accent.
    own: int,
    // Surfaces: the window, panels and cards on it, strips on those, lines, and what the mouse is over.
    bg: color, surface: color, raised: color, line: color, hover: color,
    text: color, muted: color,
    warn: color, warn-soft: color,
    /// The mark of a favourite. It is a shape and not text, so 3 to 1 is enough for it.
    star: color,
    danger: color, danger-soft: color, danger-solid: color, on-danger: color,
    info: color, good: color,
    /// The palette's own colours, for its card in the settings: red, orange, green, blue, violet, pink.
    swatches: [color],
    /// A filled button, and the text on it.
    solid: [color], on-solid: [color],
    /// A selected row, coloured text, and an entry's tile.
    soft: [color], ink: [color], tint: [color],
}

/// The palettes to choose from. The program stores them by name (`PALETTES` in its settings, same order).
export global Palettes {
"""


def main():
    out = [HEAD, "    out property <[string]> keys: [", ", ".join(f'"{k}"' for k, _, _ in PALETTES), "];\n",
           "    out property <[string]> names: [", ", ".join(f'"{n}"' for _, n, _ in PALETTES), "];\n"]
    for kind in ("light", "dark"):
        out.append(f"    out property <[Scheme]> {kind}: [\n")
        for _, name, schemes in PALETTES:
            out.append(f"        // {name}\n        {literal(scheme(schemes[kind], kind == 'dark'))},\n")
        out.append("    ];\n")
    out.append("}\n")
    target = Path(__file__).resolve().parent.parent / "crates/vault-ui/ui/palettes.slint"
    target.write_text("".join(out), encoding="utf-8")
    print(f"wrote {target} ({len(PALETTES)} palettes)")


if __name__ == "__main__":
    main()
