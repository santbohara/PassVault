#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown
)]
//! Measures every palette: text has to be readable (WCAG AA, 4.5 to 1, or 7 to 1 in the high-contrast one)
//! on every background it is used on, in the light and in the dark scheme and with every accent.

use slint::{Color, ComponentHandle, Model as _};
use vault_ui::{AppWindow, Palettes, Scheme, Theme, testing::Headless};

fn luminance(c: Color) -> f64 {
    let linear = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let c = c.to_argb_u8();
    0.2126 * linear(c.red) + 0.7152 * linear(c.green) + 0.0722 * linear(c.blue)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Everything about one scheme that is hard to read, as sentences.
fn complaints(name: &str, s: &Scheme, least: f64) -> Vec<String> {
    let mut found = Vec::new();
    let mut check = |what: &str, ink: Color, paper: Color, least: f64| {
        let ratio = contrast(ink, paper);
        if ratio < least {
            found.push(format!("{name}: {what} is only {ratio:.2} to 1"));
        }
    };
    let pages = [
        ("window", s.bg),
        ("surface", s.surface),
        ("strip", s.raised),
        ("hovered row", s.hover),
    ];
    for (page, paper) in pages {
        for (what, ink) in [
            ("text", s.text),
            ("muted text", s.muted),
            ("warning", s.warn),
            ("danger", s.danger),
            ("info", s.info),
            ("good", s.good),
        ] {
            check(&format!("{what} on the {page}"), ink, paper, least);
        }
    }
    check("the star of a favourite", s.star, s.surface, 3.0);
    check("a warning on its box", s.warn, s.warn_soft, least);
    check("an error on its box", s.danger, s.danger_soft, least);
    check("the delete button", s.on_danger, s.danger_solid, least);
    let lists = [&s.solid, &s.on_solid, &s.soft, &s.ink, &s.tint, &s.swatches];
    assert!(lists.iter().all(|l| l.row_count() == 6), "{name}");
    for i in 0..6 {
        let at = |list: &slint::ModelRc<Color>| list.row_data(i).unwrap();
        let (solid, soft, ink, tint) = (at(&s.solid), at(&s.soft), at(&s.ink), at(&s.tint));
        check(&format!("button {i}"), at(&s.on_solid), solid, least);
        check(&format!("letter {i} on its tile"), ink, tint, least);
        check(
            &format!("accent text {i} on a selected row"),
            ink,
            soft,
            least,
        );
        check(
            &format!("accent text {i} on the surface"),
            ink,
            s.surface,
            least,
        );
        check(&format!("text on selected row {i}"), s.text, soft, least);
        check(
            &format!("muted text on selected row {i}"),
            s.muted,
            soft,
            least,
        );
        // A button has to stand out from the page a little, too.
        check(
            &format!("button {i} against the surface"),
            solid,
            s.surface,
            2.0,
        );
    }
    found
}

#[test]
fn every_palette_is_readable_in_light_and_dark() {
    let _headless = Headless::new(800, 600);
    let ui = AppWindow::new().unwrap();
    let palettes = ui.global::<Palettes>();
    let (keys, names) = (palettes.get_keys(), palettes.get_names());
    let (light, dark) = (palettes.get_light(), palettes.get_dark());
    let count = keys.row_count();
    assert_eq!(count, vault_palette_count());
    assert_eq!(
        [names.row_count(), light.row_count(), dark.row_count()],
        [count; 3]
    );
    let mut found = Vec::new();
    for i in 0..count {
        let key = keys.row_data(i).unwrap();
        let least = if key == "contrast" { 7.0 } else { 4.5 };
        let name = names.row_data(i).unwrap();
        for (kind, list) in [("light", &light), ("dark", &dark)] {
            let scheme = list.row_data(i).unwrap();
            assert!((0..6).contains(&scheme.own));
            let darker = luminance(scheme.bg) < luminance(scheme.text);
            assert_eq!(
                darker,
                kind == "dark",
                "{name} {kind} is the wrong way round"
            );
            found.extend(complaints(&format!("{name} ({kind})"), &scheme, least));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The number of palettes in the interface; `vault-app` checks that it stores the same names.
const fn vault_palette_count() -> usize {
    15
}

#[test]
fn the_accent_is_the_palettes_own_until_another_is_chosen() {
    let _headless = Headless::new(800, 600);
    let ui = AppWindow::new().unwrap();
    let t = ui.global::<Theme>();
    t.set_mode(2);
    let own = |i: i32| {
        let scheme = ui
            .global::<Palettes>()
            .get_dark()
            .row_data(usize::try_from(i).unwrap())
            .unwrap();
        scheme.own
    };
    for palette in 0..15 {
        t.set_palette(palette);
        assert_eq!(t.get_accent_hue(), own(palette), "palette {palette}");
    }
    // The stored numbers are older than the palettes, so their order is not that of the colours.
    for (stored, hue) in [(1, 1), (2, 3), (3, 4), (4, 2), (5, 5), (6, 0)] {
        t.set_accent_index(stored);
        assert_eq!(t.get_accent_hue(), hue, "accent {stored}");
    }
    // A number this version does not know is the palette's own accent, and never a crash.
    t.set_accent_index(-4);
    t.set_palette(99);
    assert_eq!(t.get_accent_hue(), own(14));
}
