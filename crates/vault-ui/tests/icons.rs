#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::doc_markdown
)]
//! Draws the icon sheet in light and dark to check that every icon renders.

use slint::ComponentHandle;
use vault_ui::{IconSheet, testing::Headless};

fn sheet(mode: i32, name: &str) {
    let headless = Headless::new(760, 330);
    let ui = IconSheet::new().unwrap();
    ui.set_mode(mode);
    ui.show().unwrap();
    let picture = headless.render();
    picture.save_for_review(name);
    assert!(picture.distinct_colours() > 10, "the sheet is blank");
}

#[test]
fn icon_sheet_light() {
    sheet(1, "icons-light");
}

#[test]
fn icon_sheet_dark() {
    sheet(2, "icons-dark");
}
