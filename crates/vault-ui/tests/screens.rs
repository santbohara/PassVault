#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::doc_markdown
)]
//! Draws each screen with sample data and checks it is not blank. Set `PASSVAULT_SCREENSHOTS`=<folder> to
//! also save the pictures and look at them.

use slint::{ComponentHandle, ModelRc, VecModel};
use vault_ui::{
    AppWindow, ChangeMaster, Choice, ColumnInfo, Confirm, Create, CustomRow, DetailData, Editor,
    EntryRow, Gate, Generator, GroupPicker, NavItem, Notice, Picker, PickerItem, Prefs, Preset,
    RecentVault, Screen, Shell, Theme, VaultUi, ViewMode, testing::Headless,
};

fn window(width: u32, height: u32) -> (Headless, AppWindow) {
    let headless = Headless::new(width, height);
    let ui = AppWindow::new().unwrap();
    ui.window()
        .set_size(slint::PhysicalSize::new(width, height));
    ui.show().unwrap();
    (headless, ui)
}

fn shot(headless: &Headless, name: &str) {
    let picture = headless.render();
    picture.save_for_review(name);
    assert!(picture.distinct_colours() > 8, "{name} is blank");
}

fn recents() -> ModelRc<RecentVault> {
    ModelRc::new(VecModel::from(vec![
        RecentVault {
            name: "Personal".into(),
            path: "/home/alex/Documents/Vaults/personal.pvault".into(),
            detail: "~/Documents/Vaults · saved 15 Dec 2026".into(),
        },
        RecentVault {
            name: "Work".into(),
            path: "/home/alex/work.pvault".into(),
            detail: "~ · saved 2 Dec 2026".into(),
        },
    ]))
}

#[test]
fn welcome() {
    let (h, ui) = window(1280, 800);
    ui.global::<Shell>().set_screen(Screen::Welcome);
    shot(&h, "welcome-light");
    ui.global::<Theme>().set_mode(2);
    shot(&h, "welcome-dark");
}

#[test]
fn unlock() {
    let (h, ui) = window(1280, 800);
    ui.global::<Shell>().set_screen(Screen::Unlock);
    let gate = ui.global::<Gate>();
    gate.set_recents(recents());
    gate.set_vault_name("Personal".into());
    gate.set_vault_detail("Opened 36 minutes ago".into());
    gate.set_vault_path("/home/alex/Documents/Vaults/personal.pvault".into());
    gate.set_keyfile_label("".into());
    shot(&h, "unlock-light");
    gate.set_error("Wrong password or key file, or the file is damaged.".into());
    ui.global::<Theme>().set_mode(2);
    shot(&h, "unlock-error-dark");
}

#[test]
fn create() {
    let (h, ui) = window(1280, 900);
    ui.global::<Shell>().set_screen(Screen::Create);
    let c = ui.global::<Create>();
    c.set_name("Personal".into());
    c.set_location("~/Documents/Vaults/personal.pvault".into());
    c.set_keyfile_label("None".into());
    c.set_presets(ModelRc::new(VecModel::from(vec![
        Preset {
            name: "Balanced".into(),
            memory: "128 MiB · 3 passes".into(),
            time: "0.5 s".into(),
        },
        Preset {
            name: "Strong".into(),
            memory: "256 MiB · 3 passes".into(),
            time: "1 s".into(),
        },
        Preset {
            name: "Paranoid".into(),
            memory: "1 GiB · 4 passes".into(),
            time: "5 s".into(),
        },
    ])));
    c.set_preset(1);
    c.set_rating(3);
    c.set_rating_text("Strong".into());
    c.set_hint("Add another word to make it very strong.".into());
    shot(&h, "create-light");
    c.set_importing(true);
    c.set_source_label("No file chosen".into());
    c.set_source_keyfile_label("None".into());
    ui.global::<Theme>().set_mode(2);
    shot(&h, "create-import-dark");
}

// ---- the open vault -----------------------------------------------------------------------------------

fn row(
    id: &str,
    title: &str,
    user: &str,
    url: &str,
    group: &str,
    exp: &str,
    level: i32,
    modified: &str,
    totp: bool,
    fav: bool,
    color: i32,
    strength: i32,
) -> EntryRow {
    EntryRow {
        id: id.into(),
        title: title.into(),
        initial: title
            .chars()
            .next()
            .map_or_default(|c| c.to_uppercase().to_string())
            .into(),
        username: user.into(),
        url: url.into(),
        group: group.into(),
        expires: exp.into(),
        expiry_level: level,
        modified: modified.into(),
        has_totp: totp,
        favourite: fav,
        color,
        selected: false,
        strength,
        tags: if fav { "work, 2fa".into() } else { "".into() },
        created: "3 Mar 2026".into(),
        notes: if totp {
            "Recovery codes are in the safe.".into()
        } else {
            "".into()
        },
        attachments: i32::from(fav),
    }
}

/// The table's column list, as the app builds it: every optional column, `shown` ones visible.
fn columns(shown: &[&str]) -> ModelRc<ColumnInfo> {
    let all = [
        ("username", "Username", 0, true),
        ("password", "Password", 140, false),
        ("url", "Address", 0, true),
        ("group", "Group", 120, true),
        ("tags", "Tags", 150, false),
        ("totp", "2FA", 70, false),
        ("strength", "Strength", 110, false),
        ("expires", "Expires", 90, true),
        ("modified", "Modified", 110, true),
        ("created", "Created", 110, true),
        ("notes", "Notes", 0, false),
        ("attachments", "Files", 70, false),
        ("favourite", "Favourite", 90, false),
    ];
    ModelRc::new(VecModel::from(
        all.iter()
            .map(|(key, title, width, sortable)| ColumnInfo {
                key: (*key).into(),
                title: (*title).into(),
                sortable: *sortable,
                visible: shown.contains(key),
                width: *width,
            })
            .collect::<Vec<_>>(),
    ))
}

const USUAL_COLUMNS: [&str; 6] = [
    "username", "password", "url", "group", "expires", "modified",
];

fn sample_rows(selected: &str) -> Vec<EntryRow> {
    let mut rows = vec![
        row(
            "e11",
            "Code Hosting",
            "amorgan-dev",
            "code.example.com",
            "Work",
            "",
            0,
            "01 Dec 2026",
            true,
            false,
            4,
            4,
        ),
        row(
            "e2",
            "Cloud Console",
            "root-admin",
            "console.cloud.example",
            "Cloud",
            "",
            0,
            "08 Nov 2026",
            true,
            true,
            1,
            4,
        ),
        row(
            "e7",
            "Domain Registrar",
            "alexmorgan",
            "registrar.example.org",
            "Cloud",
            "5 days",
            1,
            "05 Dec 2025",
            true,
            false,
            0,
            3,
        ),
        row(
            "e5",
            "Dev Server (SSH)",
            "deploy",
            "ssh://dev.example.net",
            "Servers",
            "",
            0,
            "30 Sep 2026",
            false,
            true,
            4,
            4,
        ),
        row(
            "e8",
            "Forum Account",
            "amorgan_42",
            "forum.example.com",
            "Social",
            "",
            0,
            "14 Jul 2022",
            false,
            false,
            1,
            1,
        ),
        row(
            "e3",
            "Home Router",
            "admin",
            "192.168.1.1",
            "Network",
            "",
            0,
            "19 Aug 2023",
            false,
            false,
            2,
            0,
        ),
        row(
            "e1",
            "Personal Email",
            "alex.morgan@example.com",
            "mail.example.com",
            "Personal",
            "",
            0,
            "12 Mar 2026",
            true,
            true,
            0,
            4,
        ),
        row(
            "e4",
            "Savings Account",
            "alex.m",
            "bank.example.com",
            "Finance",
            "12 days",
            1,
            "20 Jan 2026",
            true,
            true,
            3,
            3,
        ),
        row(
            "e10",
            "Tax Portal",
            "AM-2209-18",
            "tax.example.gov",
            "Finance",
            "expired",
            2,
            "21 Feb 2026",
            false,
            false,
            3,
            3,
        ),
        row(
            "e9",
            "VPN Provider",
            "alex-vpn-7731",
            "vpn.example.net",
            "Network",
            "",
            0,
            "09 Jun 2026",
            false,
            false,
            2,
            4,
        ),
    ];
    for r in &mut rows {
        r.selected = r.id == selected;
    }
    rows
}

fn sample_nav() -> Vec<NavItem> {
    let item = |id: &str, label: &str, count: i32, kind: i32, depth: i32, icon: &str| NavItem {
        id: id.into(),
        label: label.into(),
        count,
        kind,
        depth,
        icon: icon.into(),
    };
    vec![
        item("", "LIBRARY", -1, 0, 0, ""),
        item("all", "All entries", 12, 1, 0, "list"),
        item("fav", "Favourites", 5, 1, 0, "star"),
        item("exp", "Expiring soon", 3, 1, 0, "clock"),
        item("", "GROUPS", -1, 0, 0, ""),
        item("g1", "Personal", 3, 2, 0, "folder"),
        item("g2", "Email", 1, 2, 1, "folder"),
        item("g3", "Social", 2, 2, 1, "folder"),
        item("g4", "Work", 3, 2, 0, "folder"),
        item("g5", "Finance", 2, 2, 0, "folder"),
        item("g6", "Network", 3, 2, 0, "folder"),
        item("", "TAGS", -1, 0, 0, ""),
        item("t1", "2fa", 6, 3, 0, "tag"),
        item("t2", "work", 4, 3, 0, "tag"),
        item("bin", "Recycle bin", 0, 4, 0, "trash"),
    ]
}

fn sample_detail() -> DetailData {
    DetailData {
        id: "e2".into(),
        title: "Cloud Console".into(),
        initial: "C".into(),
        group_path: "Work › Cloud".into(),
        color: 1,
        favourite: true,
        deleted: false,
        username: "root-admin".into(),
        url: "console.cloud.example".into(),
        notes: "Root account. Use the IAM user for daily work.".into(),
        has_password: true,
        strength: 4,
        strength_text: "Very strong · 128 bits · changed 5 weeks ago".into(),
        has_totp: true,
        expires: String::new().into(),
        expiry_level: 0,
        meta: "Created 02 Jan 2025 · modified 08 Nov 2026 · 7 earlier versions".into(),
        tags: ModelRc::new(VecModel::from(vec!["2fa".into(), "work".into()])),
        custom: ModelRc::new(VecModel::from(vec![CustomRow {
            name: "Account ID".into(),
            value: "4821-5530-1197".into(),
            protected: false,
        }])),
    }
}

fn open_vault(ui: &AppWindow, view: ViewMode, selected: &str) {
    ui.global::<Shell>().set_screen(Screen::Vault);
    let v = ui.global::<VaultUi>();
    v.set_name("Personal".into());
    v.set_file_label("personal.pvault".into());
    v.set_status("Saved locally · 12:41".into());
    v.set_total(12);
    v.set_auto_lock_text("Auto-lock after 5 min idle".into());
    v.set_nav(ModelRc::new(VecModel::from(sample_nav())));
    v.set_nav_id("all".into());
    v.set_list_title("All entries".into());
    v.set_count_text("12 entries · sorted by Title".into());
    v.set_rows(ModelRc::new(VecModel::from(sample_rows(selected))));
    v.set_columns(columns(&USUAL_COLUMNS));
    v.set_view(view);
    v.set_has_detail(!selected.is_empty());
    v.set_detail(sample_detail());
    v.set_selected_count(i32::from(!selected.is_empty()));
    v.set_totp_code("482 913".into());
    v.set_totp_seconds(21);
}

#[test]
fn vault_list_view() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    shot(&h, "vault-list-light");
    ui.global::<Theme>().set_mode(2);
    ui.global::<VaultUi>()
        .set_revealed_password("Zt4$kN8@wQe1-Vb6yH".into());
    shot(&h, "vault-list-dark");
}

#[test]
fn vault_table_view() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::Table, "e2");
    ui.global::<Theme>().set_mode(2);
    shot(&h, "vault-table-dark");
    ui.global::<Theme>().set_mode(1);
    ui.global::<VaultUi>().set_flash("e2:username".into());
    shot(&h, "vault-table-light");
    // Every column on, in a narrow window, and just the essentials.
    let v = ui.global::<VaultUi>();
    v.set_columns(columns(&[
        "username",
        "password",
        "url",
        "group",
        "tags",
        "totp",
        "strength",
        "expires",
        "modified",
        "created",
        "notes",
        "attachments",
        "favourite",
    ]));
    shot(&h, "vault-table-all-columns");
    v.set_columns(columns(&["username"]));
    shot(&h, "vault-table-one-column");
}

// ---- dialogs ------------------------------------------------------------------------------------------

fn choices() -> ModelRc<Choice> {
    let c = |id: &str, label: &str, depth: i32| Choice {
        id: id.into(),
        label: label.into(),
        path: label.into(),
        depth,
    };
    ModelRc::new(VecModel::from(vec![
        c("g0", "Personal", 0),
        c("g1", "Email", 1),
        c("g2", "Social", 1),
        c("g3", "Work", 0),
        c("g4", "Finance", 0),
        c("g5", "Network", 0),
    ]))
}

#[test]
fn editor_dialog() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let e = ui.global::<Editor>();
    e.set_open(true);
    e.set_heading("Edit entry".into());
    e.set_subheading("Cloud Console".into());
    e.set_title("Cloud Console".into());
    e.set_initial("C".into());
    e.set_username("root-admin".into());
    e.set_password("Zt4$kN8@wQe1-Vb6yH".into());
    e.set_url("console.cloud.example".into());
    e.set_notes("Root account. Use the IAM user for daily work.".into());
    e.set_totp("JBSWY3DPEHPK3PXP".into());
    e.set_totp_preview("482 913".into());
    e.set_tags_text("2fa, work".into());
    e.set_color(1);
    e.set_groups(choices());
    e.set_group(3);
    e.set_rating(4);
    e.set_rating_text("Very strong · 128 bits".into());
    e.set_custom(ModelRc::new(VecModel::from(vec![CustomRow {
        name: "Account ID".into(),
        value: "4821-5530-1197".into(),
        protected: false,
    }])));
    shot(&h, "editor-light");
    ui.global::<Theme>().set_mode(2);
    e.set_has_expiry(true);
    e.set_expires("2027-03-01".into());
    e.set_error("The expiry date must look like 2027-03-01.".into());
    shot(&h, "editor-dark");
}

#[test]
fn generator_dialog() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let g = ui.global::<Generator>();
    g.set_open(true);
    g.set_for_editor(true);
    g.set_result("kT7#mQ2!vXe9-Lp4$Rw8".into());
    g.set_rating(4);
    g.set_rating_text("Very strong · 126 bits".into());
    shot(&h, "generator-light");
    ui.global::<Theme>().set_mode(2);
    g.set_mode(1);
    g.set_result("Maple-Harbor-Timber-Sunset-Orbit".into());
    g.set_rating_text("Very strong · 64 bits".into());
    shot(&h, "generator-passphrase-dark");
}

#[test]
fn settings_dialogs() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let strs = |v: &[&str]| {
        ModelRc::new(VecModel::from(
            v.iter()
                .map(|s| (*s).into())
                .collect::<Vec<slint::SharedString>>(),
        ))
    };
    let p = ui.global::<Prefs>();
    p.set_open(true);
    p.set_vault_open(true);
    p.set_version("0.1.0".into());
    p.set_auto_lock_options(strs(&[
        "1 min", "2 min", "5 min", "15 min", "30 min", "Never",
    ]));
    p.set_clipboard_options(strs(&["10 s", "12 s", "30 s", "60 s", "Never"]));
    p.set_bin_days_options(strs(&["7 days", "30 days", "90 days", "Forever"]));
    p.set_portable_note("Standard mode: settings are stored in your user profile.".into());
    p.set_settings_path("/home/alex/.config/passvault/settings.json".into());
    p.set_page(1);
    shot(&h, "settings-security-light");
    ui.global::<Theme>().set_mode(2);
    p.set_page(2);
    shot(&h, "settings-tray-dark");
    p.set_page(3);
    shot(&h, "settings-shortcuts-dark");
    p.set_page(4);
    shot(&h, "settings-about-dark");
    p.set_open(false);
    let c = ui.global::<ChangeMaster>();
    c.set_open(true);
    c.set_keyfile_label("None".into());
    c.set_rating(2);
    c.set_rating_text("Fair".into());
    c.set_error("The current master password is not right.".into());
    shot(&h, "change-master-dark");
}

#[test]
fn appearance_styles_and_accents() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let p = ui.global::<Prefs>();
    p.set_open(true);
    p.set_page(0);
    let t = ui.global::<Theme>();
    // (mode, light style, dark style, accent, file name)
    let cases = [
        (1, 0, 0, 0, "default-light"),
        (1, 1, 0, 1, "soft-light-blue"),
        (1, 2, 0, 2, "contrast-light-violet"),
        (2, 0, 0, 0, "default-dark"),
        (2, 0, 1, 3, "dimmed-dark-pink"),
        (2, 0, 2, 4, "midnight-dark-orange"),
        (2, 0, 3, 5, "contrast-dark-graphite"),
    ];
    for (mode, light, dark, accent, name) in cases {
        t.set_mode(mode);
        t.set_light_style(light);
        t.set_dark_style(dark);
        t.set_accent_index(accent);
        p.set_theme(mode);
        p.set_light_style(light);
        p.set_dark_style(dark);
        p.set_accent(accent);
        shot(&h, &format!("appearance-{name}"));
    }
    // A value from a newer settings file must not break the colours.
    t.set_dark_style(99);
    t.set_accent_index(-4);
    shot(&h, "appearance-out-of-range");
}

#[test]
fn picker_and_prompts() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let item = |name: &str, kind: i32, detail: &str| PickerItem {
        name: name.into(),
        kind,
        detail: detail.into(),
    };
    let pk = ui.global::<Picker>();
    pk.set_open(true);
    pk.set_heading("Choose where to save the vault".into());
    pk.set_mode(1);
    pk.set_folder("/home/alex/Documents".into());
    pk.set_items(ModelRc::new(VecModel::from(vec![
        item("Backups", 0, ""),
        item("Projects", 0, ""),
        item("Taxes", 0, ""),
        item("old.pvault", 1, "12 KB"),
        item("personal.pvault", 1, "48 KB"),
    ])));
    pk.set_file_name("work.pvault".into());
    pk.set_confirm_label("Save here".into());
    pk.set_hint("The file is created here, encrypted from the first byte.".into());
    shot(&h, "picker-light");
    pk.set_open(false);
    let cf = ui.global::<Confirm>();
    cf.set_open(true);
    cf.set_heading("Delete 3 entries for good?".into());
    cf.set_body(
        "They are erased from the vault and cannot be restored. This cannot be undone.".into(),
    );
    cf.set_accept_label("Delete forever".into());
    cf.set_dangerous(true);
    ui.global::<Theme>().set_mode(2);
    shot(&h, "confirm-dark");
    cf.set_open(false);
    let n = ui.global::<Notice>();
    n.set_open(true);
    n.set_heading("Import finished".into());
    n.set_body("Imported 142 entries in 9 groups.\n3 entries had attachments, which this version leaves out.".into());
    shot(&h, "notice-dark");
    n.set_open(false);
    let gp = ui.global::<GroupPicker>();
    gp.set_open(true);
    gp.set_heading("Move 2 entries to…".into());
    gp.set_groups(choices());
    shot(&h, "group-picker-dark");
}

#[test]
fn the_table_fills_a_wide_window_whatever_the_columns() {
    let (h, ui) = window(1690, 1090);
    open_vault(&ui, ViewMode::Table, "e2");
    let v = ui.global::<VaultUi>();
    v.set_rows(ModelRc::new(VecModel::from(Vec::<EntryRow>::new())));
    v.set_in_bin(true);
    let sets: [&[&str]; 2] = [
        &[
            "username", "password", "url", "group", "tags", "strength", "expires", "notes",
        ],
        &["password", "group", "expires"],
    ];
    for (i, shown) in sets.iter().enumerate() {
        v.set_columns(columns(shown));
        let picture = h.render();
        picture.save_for_review(&format!("table-wide-{i}"));
        // The table's own background must reach the right-hand edge of the window, not stop early.
        assert_eq!(
            picture.at(1600, 500),
            picture.at(700, 500),
            "the table stops short of the window edge with {shown:?}"
        );
    }
}

// ---- the window's sizes ------------------------------------------------------------------------------

/// The unlock screen with everything on it (a vault, a key file line, an error) in a window this size.
fn small_unlock(width: u32, height: u32, name: &str) {
    let (h, ui) = window(width, height);
    ui.global::<Shell>().set_screen(Screen::Unlock);
    let gate = ui.global::<Gate>();
    gate.set_recents(recents());
    gate.set_vault_name("Personal".into());
    gate.set_vault_detail("Opened 36 minutes ago".into());
    gate.set_vault_path("/home/alex/Documents/Vaults/personal.pvault".into());
    gate.set_keyfile_label("".into());
    gate.set_error("Wrong password or key file, or the file is damaged.".into());
    shot(&h, &format!("{name}-light"));
    ui.global::<Theme>().set_mode(2);
    shot(&h, &format!("{name}-dark"));
}

#[test]
fn the_unlock_screen_fits_the_small_window() {
    small_unlock(740, 560, "unlock-small");
}

#[test]
fn the_unlock_screen_fits_the_smallest_window() {
    // The least the window can be made while the unlock screen shows (`min-width` and `min-height`).
    small_unlock(540, 540, "unlock-smallest");
}

#[test]
fn the_welcome_screen_fits_the_small_window() {
    let (h, ui) = window(740, 560);
    ui.global::<Shell>().set_screen(Screen::Welcome);
    shot(&h, "welcome-small");
}

#[test]
fn the_window_asks_for_the_size_of_its_screen() {
    let (_h, ui) = window(1280, 800);
    let shell = ui.global::<Shell>();
    // The sizes are what the interface asks for; the program resizes the window to them.
    assert!(shell.get_small_width() >= shell.get_small_min_width());
    assert!(shell.get_small_height() >= shell.get_small_min_height());
    assert!(
        shell.get_small_width() > shell.get_small_height(),
        "the unlock window is meant to be wider than tall"
    );
    assert!(shell.get_small_width() < shell.get_full_width());
    assert!(
        shell.get_full_width() >= 760.0,
        "too narrow for the header of the vault"
    );
}

// ---- the sidebar --------------------------------------------------------------------------------------

use slint::LogicalPosition;
use slint::platform::{PointerEventButton, WindowEvent};

fn click(h: &Headless, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let window = h.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    h.tick();
}

/// The handle for the sidebar: the first thing in the header, 16 px in and centred in its 56 px height.
const HANDLE: (f32, f32) = (32.0, 28.0);

#[test]
fn a_wide_window_shows_the_sidebar_and_the_handle_folds_it() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let docked = h.render();
    docked.save_for_review("sidebar-wide-docked");
    // The sidebar's background is the window's own; the list beside it is a different shade.
    let in_sidebar = docked.at(120, 600);
    let in_list = docked.at(236 + 150, 700);
    assert_ne!(
        in_sidebar, in_list,
        "the sidebar and the list look the same"
    );

    click(&h, HANDLE.0, HANDLE.1);
    assert!(
        v.get_sidebar_folded(),
        "the handle did not fold the sidebar"
    );
    assert!(!v.get_sidebar_drawer(), "a wide window has no drawer");
    let folded = h.render();
    folded.save_for_review("sidebar-wide-folded");
    assert_ne!(
        folded.at(120, 600),
        in_sidebar,
        "the sidebar is still there"
    );

    click(&h, HANDLE.0, HANDLE.1);
    assert!(!v.get_sidebar_folded());
    assert_eq!(h.render().at(120, 600), in_sidebar);
}

#[test]
fn a_narrow_window_hides_the_sidebar_and_the_handle_opens_it_over_the_list() {
    let (h, ui) = window(820, 640);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let hidden = h.render();
    hidden.save_for_review("sidebar-narrow-hidden");
    assert!(!v.get_sidebar_drawer());

    // The handle opens the drawer ...
    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_drawer());
    let open = h.render();
    open.save_for_review("sidebar-narrow-open");
    assert_ne!(
        open.at(120, 300),
        hidden.at(120, 300),
        "the drawer is not drawn"
    );
    // ... and a click on the dimmed part, to the right of it, closes it.
    click(&h, 700.0, 400.0);
    assert!(!v.get_sidebar_drawer());
    // The same again, closing it with the handle.
    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_drawer());
    click(&h, HANDLE.0, HANDLE.1);
    assert!(!v.get_sidebar_drawer());
    assert!(
        !v.get_sidebar_folded(),
        "the handle of a narrow window must not fold the wide layout"
    );
}

#[test]
fn choosing_something_in_the_drawer_closes_it() {
    use std::{cell::RefCell, rc::Rc};
    let (h, ui) = window(820, 640);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let picked = Rc::new(RefCell::new(String::new()));
    let p = Rc::clone(&picked);
    v.on_nav_picked(move |id| *p.borrow_mut() = id.to_string());
    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_drawer());
    let _ = h.render();
    // "Favourites", the third row of the sidebar: below the header (56) and the LIBRARY heading.
    let mut hit = false;
    for y in (110_u16..200).step_by(6) {
        click(&h, 100.0, f32::from(y));
        if picked.borrow().as_str() == "fav" {
            hit = true;
            break;
        }
        if !v.get_sidebar_drawer() {
            // A click on some other row closed it; open it again and carry on.
            click(&h, HANDLE.0, HANDLE.1);
        }
    }
    assert!(
        hit,
        "no click reached Favourites; got {:?}",
        picked.borrow()
    );
    assert!(
        !v.get_sidebar_drawer(),
        "the drawer stayed open after a choice"
    );
}

#[test]
fn the_drawer_is_put_away_when_the_window_grows() {
    let (mut h, ui) = window(820, 640);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_drawer());
    h.resize(1280, 800);
    ui.window().set_size(slint::PhysicalSize::new(1280, 800));
    let _ = h.render();
    assert!(
        !v.get_sidebar_drawer(),
        "the drawer is still open in a wide window"
    );
}
