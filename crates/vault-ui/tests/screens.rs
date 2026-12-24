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

use std::{cell::RefCell, rc::Rc};

use slint::{ComponentHandle, ModelRc, VecModel};
use vault_ui::{
    AppWindow, ChangeMaster, Choice, ColumnInfo, Confirm, Create, CustomRow, DetailData, Editor,
    EntryRow, Gate, Generator, GroupPicker, NavItem, Notice, Picker, PickerItem, Prefs, Preset,
    RecentVault, Screen, Shell, Theme, Tip, VaultUi, ViewMode, testing::Headless,
};

fn window(width: u32, height: u32) -> (Headless, AppWindow) {
    let headless = Headless::new(width, height);
    let ui = AppWindow::new().unwrap();
    ui.window()
        .set_size(slint::PhysicalSize::new(width, height));
    // Pictures show where things end up, not a moment of them fading in.
    ui.global::<Theme>().set_motion(false);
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
    gate.set_notice("Locked after 5 minutes without activity.".into());
    shot(&h, "unlock-light");
    gate.set_notice("".into());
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
            memory: "128 MiB".into(),
            time: "Unlocks in about 0.5 s".into(),
        },
        Preset {
            name: "Strong".into(),
            memory: "256 MiB".into(),
            time: "Unlocks in about 1.0 s".into(),
        },
        Preset {
            name: "Maximum".into(),
            memory: "1024 MiB".into(),
            time: "Unlocks in about 5.3 s".into(),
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

/// The drop-down's choices, in the order the application gives them.
fn csv_choices() -> ModelRc<Choice> {
    ModelRc::new(VecModel::from(
        [
            "Skip",
            "Title",
            "User name",
            "Password",
            "Address",
            "Notes",
            "Group",
            "Tags",
            "One-time code",
            "Custom field",
        ]
        .iter()
        .enumerate()
        .map(|(i, label)| Choice {
            id: i.to_string().into(),
            label: (*label).into(),
            path: (*label).into(),
            depth: 0,
        })
        .collect::<Vec<_>>(),
    ))
}

fn csv_column(header: &str, sample: &str, field: i32) -> vault_ui::CsvColumn {
    vault_ui::CsvColumn {
        header: header.into(),
        sample: sample.into(),
        field,
    }
}

/// The import form showing a CSV file whose columns were guessed.
fn csv_form(ui: &AppWindow) {
    ui.global::<Shell>().set_screen(Screen::Create);
    let c = ui.global::<Create>();
    c.set_name("Personal".into());
    c.set_location("~/Documents/Vaults/personal.pvault".into());
    c.set_keyfile_label("None".into());
    c.set_importing(true);
    c.set_format(1);
    c.set_csv_label("passwords.csv".into());
    c.set_csv_summary(
        "212 rows and 5 columns. Each row becomes one entry. Change a column if it was guessed wrong."
            .into(),
    );
    c.set_csv_fields(csv_choices());
    c.set_csv_columns(ModelRc::new(VecModel::from(vec![
        csv_column("name", "GitHub", 1),
        csv_column("url", "https://github.com/login", 4),
        csv_column("username", "alex@example.com", 2),
        csv_column("password", "••••••••", 3),
        csv_column("note", "", 5),
    ])));
}

#[test]
fn the_csv_import_form_lists_each_column_with_its_choice() {
    let (h, ui) = window(1280, 1100);
    csv_form(&ui);
    shot(&h, "import-csv-light");
    ui.global::<Theme>().set_mode(2);
    shot(&h, "import-csv-dark");

    // The KeePass side of the same form, with a key file chosen: it can be taken off again.
    let c = ui.global::<Create>();
    c.set_format(0);
    c.set_source_label("old.kdbx".into());
    c.set_source_keyfile_label("old.kdbx".into());
    shot(&h, "import-keepass-keyfile-dark");
}

#[test]
fn choosing_from_a_columns_drop_down_reports_the_column_and_the_choice() {
    let (h, ui) = window(1280, 1100);
    csv_form(&ui);
    let c = ui.global::<Create>();
    let chosen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = chosen.clone();
    c.on_csv_choose(move |column, field| sink.borrow_mut().push((column, field)));
    let _form = h.render(); // lays the form out

    // The second column ("url") has its drop-down at the right edge of its row.
    click(&h, 845.0, 416.0);
    let open = h.render();
    open.save_for_review("import-csv-dropdown-open");
    assert!(
        chosen.borrow().is_empty(),
        "opening the list chooses nothing"
    );
    // The list starts 4 px under the drop-down; its items are 34 px apart. "Group" is the seventh.
    click(&h, 845.0, 444.0 + 6.0 * 34.0 + 17.0);
    assert_eq!(*chosen.borrow(), [(1, 6)]);

    // All ten choices fit without scrolling: "Custom field", the last, is reachable.
    click(&h, 845.0, 416.0);
    click(&h, 845.0, 444.0 + 9.0 * 34.0 + 17.0);
    assert_eq!(*chosen.borrow(), [(1, 6), (1, 9)]);
}

#[test]
fn a_drop_down_near_the_bottom_of_the_window_opens_upward() {
    let (h, ui) = window(1280, 800);
    csv_form(&ui);
    let c = ui.global::<Create>();
    let chosen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = chosen.clone();
    c.on_csv_choose(move |column, field| sink.borrow_mut().push((column, field)));
    let _form = h.render();

    // The last column ("note", 36 px tall, centred at y = 589) has no room below it in an 800 px window,
    // so its list opens above it: 4 px clear of the top of the drop-down (y = 571), 352 px tall.
    click(&h, 845.0, 589.0);
    h.render().save_for_review("import-csv-dropdown-upward");
    let top = 571.0 - 4.0 - 352.0;
    click(&h, 845.0, top + 6.0 + 17.0);
    assert_eq!(*chosen.borrow(), [(4, 0)], "the first choice, \"Skip\"");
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
/// A column as the program describes it: `fixed` is the width the user dragged it to, 0 if none.
fn column(
    key: &str,
    title: &str,
    weight: i32,
    sortable: bool,
    visible: bool,
    fixed: i32,
) -> ColumnInfo {
    ColumnInfo {
        key: key.into(),
        title: title.into(),
        sortable,
        visible,
        width: weight,
        fixed,
        min: if fixed > 0 {
            fixed
        } else if key == "title" {
            200
        } else {
            match key {
                "modified" | "created" => 100,
                "password" => 92,
                "strength" => 88,
                "favourite" => 76,
                "expires" => 68,
                "username" | "url" | "notes" => 80,
                _ => 56,
            }
        },
        narrowest: if key == "title" { 120 } else { 56 },
        widest: 1200,
    }
}

fn title_column(fixed: i32) -> ColumnInfo {
    column("title", "Title", 240, true, true, fixed)
}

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
            .map(|(key, title, width, sortable)| {
                column(key, title, *width, *sortable, shown.contains(key), 0)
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
        item("", "Library", -1, 0, 0, ""),
        item("all", "All entries", 12, 1, 0, "list"),
        item("fav", "Favourites", 5, 1, 0, "star"),
        item("exp", "Expiring soon", 3, 1, 0, "clock"),
        item("groups", "Groups", -1, 0, 0, ""),
        item("g1", "Personal", 3, 2, 0, "folder"),
        item("g2", "Email", 1, 2, 1, "folder"),
        item("g3", "Social", 2, 2, 1, "folder"),
        item("g4", "Work", 3, 2, 0, "folder"),
        item("g5", "Finance", 2, 2, 0, "folder"),
        item("g6", "Network", 3, 2, 0, "folder"),
        item("", "Tags", -1, 0, 0, ""),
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
        strength_text: "Very strong · changed 5 weeks ago".into(),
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
    v.set_status("Saved locally".into());
    v.set_search_hint("Search all entries".into());
    v.set_total(12);
    v.set_auto_lock_text("Auto-lock after 5 min idle".into());
    v.set_nav(ModelRc::new(VecModel::from(sample_nav())));
    v.set_nav_id("all".into());
    v.set_list_title("All entries".into());
    v.set_count_text("12 entries · sorted by Title".into());
    v.set_rows(ModelRc::new(VecModel::from(sample_rows(selected))));
    v.set_columns(columns(&USUAL_COLUMNS));
    v.set_title_column(title_column(0));
    v.set_table_min_width(88 + 200 + 80 + 92 + 80 + 56 + 68 + 100);
    v.set_view(view);
    v.set_has_detail(!selected.is_empty());
    v.set_detail(sample_detail());
    v.set_selected_count(i32::from(!selected.is_empty()));
    v.set_totp_code("482 913".into());
    v.set_totp_seconds(21);
}

/// The dark half of the README's picture (the light half is `vault-list-light`): the same screen, only
/// the theme differs. `tools/gen_readme_screenshot.py` puts the two together.
#[test]
fn vault_list_view_dark_for_the_readme() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    ui.global::<Theme>().set_mode(2);
    shot(&h, "readme-dark");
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
    v.set_table_min_width(88 + 200 + 3 * 80 + 92 + 4 * 56 + 68 + 88 + 2 * 100 + 76);
    shot(&h, "vault-table-all-columns");
    v.set_table_min_width(0);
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
    c.set_preset_options(ModelRc::new(VecModel::from(vec![
        "Balanced".into(),
        "Strong".into(),
        "Maximum".into(),
    ])));
    c.set_preset(1);
    c.set_open(true);
    c.set_keyfile_label("None".into());
    c.set_rating(2);
    c.set_rating_text("Fair".into());
    c.set_error("The current master password is not right.".into());
    shot(&h, "change-master-dark");
}

#[test]
fn appearance_palettes_and_accents() {
    let (h, ui) = window(1040, 720);
    open_vault(&ui, ViewMode::List, "e2");
    let p = ui.global::<Prefs>();
    p.set_open(true);
    p.set_page(0);
    let t = ui.global::<Theme>();
    // (mode, palette, accent, file name)
    let cases = [
        (1, 0, 0, "default-light"),
        (2, 0, 0, "default-dark"),
        (1, 1, 1, "soft-light-blue"),
        (2, 5, 0, "nord-dark"),
        (2, 7, 0, "dracula-dark"),
        (1, 11, 0, "solarized-light"),
        (2, 14, 6, "xterm-dark-green"),
    ];
    for (mode, palette, accent, name) in cases {
        t.set_mode(mode);
        t.set_palette(palette);
        t.set_accent_index(accent);
        p.set_theme(mode);
        p.set_palette(palette);
        p.set_accent(accent);
        shot(&h, &format!("appearance-{name}"));
    }
    // A value from a newer settings file must not break the colours.
    t.set_palette(99);
    t.set_accent_index(-4);
    shot(&h, "appearance-out-of-range");
}

/// The vault itself in every palette, light and dark.
#[test]
fn the_vault_in_every_palette() {
    let (h, ui) = window(1040, 680);
    open_vault(&ui, ViewMode::List, "e2");
    ui.global::<VaultUi>().set_sidebar_open(true);
    let t = ui.global::<Theme>();
    let mut seen = std::collections::HashSet::new();
    for palette in 0..15 {
        for (mode, kind) in [(1, "light"), (2, "dark")] {
            t.set_palette(palette);
            t.set_mode(mode);
            let picture = h.render();
            picture.save_for_review(&format!("palette-{palette:02}-{kind}"));
            assert!(picture.distinct_colours() > 20);
            // The page, the list and the selected row, in the order they are met going right.
            seen.insert([
                picture.at(5, 640),
                picture.at(240, 640),
                picture.at(240, 175),
            ]);
        }
    }
    assert_eq!(seen.len(), 30, "two palettes look the same");
}

#[test]
fn a_palette_is_chosen_by_its_card_and_the_rest_are_shown_on_request() {
    let (h, ui) = window(1040, 720);
    open_vault(&ui, ViewMode::List, "e2");
    let p = ui.global::<Prefs>();
    p.set_open(true);
    p.set_page(0);
    let changes = Rc::new(RefCell::new(0));
    let c = Rc::clone(&changes);
    p.on_changed(move || *c.borrow_mut() += 1);
    let few = h.render();
    // Three cards in a row, about 190 px apart from x = 430; GNOME is in the middle of the second row.
    click(&h, 618.0, 390.0);
    assert_eq!(p.get_palette(), 4);
    assert_eq!(*changes.borrow(), 1);
    // The button beside the heading shows the other nine.
    click(&h, 819.0, 193.0);
    let all = h.render();
    all.save_for_review("appearance-all-palettes");
    assert_ne!(few.at(660, 480), all.at(660, 480), "no third row appeared");
    click(&h, 618.0, 504.0);
    assert_eq!(
        p.get_palette(),
        7,
        "Dracula, in the middle of the third row"
    );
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
use std::time::Duration;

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

/// The sidebar slides for a moment; this waits until it has finished (the animation runs on the real clock).
fn settle(h: &Headless) -> vault_ui::testing::Picture {
    let _ = h.render();
    std::thread::sleep(Duration::from_millis(350));
    h.render()
}

/// The handle for the sidebar: the first thing in the header, 16 px in and centred in its 56 px height.
const HANDLE: (f32, f32) = (32.0, 28.0);

#[test]
fn the_sidebar_starts_closed() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    assert!(!v.get_sidebar_open(), "the sidebar must start closed");
    let closed = h.render();
    closed.save_for_review("sidebar-closed");
    // The list begins at the window's own left edge: the list's colour, not the sidebar's.
    let list = closed.at(120, 700);
    let page = closed.at(1200, 700);
    assert_ne!(list, page, "the list and the detail panel look the same");
    assert_eq!(closed.at(2, 700), list, "something is left of the list");
}

#[test]
fn the_handle_slides_the_sidebar_open_beside_the_list_and_shut_again() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let told = Rc::new(RefCell::new(Vec::new()));
    let t = Rc::clone(&told);
    v.on_sidebar_toggled(move |open| t.borrow_mut().push(open));
    let closed = h.render();

    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_open(), "the handle did not open the sidebar");
    let open = settle(&h);
    open.save_for_review("sidebar-open");
    // The sidebar has the window's colour; the list beside it is a different shade, and has moved right.
    let in_sidebar = open.at(120, 700);
    let in_list = open.at(236 + 120, 700);
    assert_ne!(
        in_sidebar, in_list,
        "the sidebar and the list look the same"
    );
    assert_eq!(in_list, closed.at(120, 700), "the list is the same list");
    assert_ne!(in_sidebar, closed.at(120, 700), "the sidebar is not drawn");

    click(&h, HANDLE.0, HANDLE.1);
    assert!(!v.get_sidebar_open());
    let shut = settle(&h);
    assert_eq!(
        shut.at(120, 700),
        closed.at(120, 700),
        "the sidebar is still there"
    );
    assert_eq!(
        *told.borrow(),
        [true, false],
        "the program was not told what the handle did"
    );
}

#[test]
fn the_sidebar_pushes_the_list_aside_at_every_window_size_without_a_shadow() {
    // 820 x 640 is a narrow window; the sidebar used to float over the list there, dimming everything.
    let (h, ui) = window(820, 640);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let closed = h.render();
    closed.save_for_review("sidebar-narrow-closed");

    click(&h, HANDLE.0, HANDLE.1);
    assert!(v.get_sidebar_open());
    let open = settle(&h);
    open.save_for_review("sidebar-narrow-open");
    // The list keeps its own colour right up to the sidebar's edge: nothing dims it, and no shadow falls
    // on it (a shadow would darken the first few pixels and fade out).
    let theme = ui.global::<Theme>();
    let colour = |c: slint::Color| {
        let c = c.to_argb_u8();
        [c.red, c.green, c.blue]
    };
    let (surface, page) = (colour(theme.get_surface()), colour(theme.get_bg()));
    for x in 236 + 3..236 + 14 {
        assert_eq!(open.at(x, 300), surface, "the list is not plain at x = {x}");
    }
    // The sidebar itself is the window's colour, not the list's.
    assert_eq!(open.at(120, 600), page);
    // The detail panel, at the right, is not dimmed either.
    assert_eq!(open.at(819, 5), closed.at(819, 5), "the header is dimmed");
}

#[test]
fn the_smallest_vault_window_still_fits_with_the_sidebar_open() {
    // `min-width` and `min-height` of every screen but the gate: the detail panel gets the least room here.
    let (h, ui) = window(760, 520);
    open_vault(&ui, ViewMode::List, "e2");
    ui.global::<VaultUi>().set_sidebar_open(true);
    shot(&h, "sidebar-smallest-light");
    ui.global::<Theme>().set_mode(2);
    shot(&h, "sidebar-smallest-dark");
}

#[test]
fn choosing_something_in_the_sidebar_leaves_it_open() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let picked = Rc::new(RefCell::new(String::new()));
    let p = Rc::clone(&picked);
    v.on_nav_picked(move |id| *p.borrow_mut() = id.to_string());
    click(&h, HANDLE.0, HANDLE.1);
    let _ = settle(&h);
    // "Favourites", the third row of the sidebar: below the header (56) and the LIBRARY heading.
    let mut hit = false;
    for y in (110_u16..200).step_by(6) {
        click(&h, 100.0, f32::from(y));
        if picked.borrow().as_str() == "fav" {
            hit = true;
            break;
        }
    }
    assert!(
        hit,
        "no click reached Favourites; got {:?}",
        picked.borrow()
    );
    assert!(v.get_sidebar_open(), "choosing a group closed the sidebar");
}

// ---- row density --------------------------------------------------------------------------------------

/// The length of the run of pixels of `colour` going down the window at `x`, starting at `y`.
fn run_down(picture: &vault_ui::testing::Picture, x: u32, y: u32, colour: [u8; 3]) -> u32 {
    (y..picture.height)
        .take_while(|y| picture.at(x, *y) == colour)
        .count()
        .try_into()
        .unwrap()
}

/// The colour of a selected row.
fn selected_colour(ui: &AppWindow) -> [u8; 3] {
    let c = ui.global::<Theme>().get_accent_soft().to_argb_u8();
    [c.red, c.green, c.blue]
}

/// How tall the selected row is in `picture`, found by walking down its left edge (the avatar is further in).
fn selected_row_height(picture: &vault_ui::testing::Picture, ui: &AppWindow, x: u32) -> u32 {
    let colour = selected_colour(ui);
    // Rows start under the header (56) and the title strip (56); the table has a column-title strip too.
    let top = (112..picture.height)
        .find(|y| picture.at(x, *y) == colour)
        .expect("the selected row is not drawn");
    run_down(picture, x, top, colour)
}

/// Sets the density, draws the window once (a second draw of an unchanged window comes back blank), saves
/// the picture for review, and measures the selected row in it.
fn height_with_density(h: &Headless, ui: &AppWindow, mode: i32, name: &str, x: u32) -> u32 {
    ui.global::<vault_ui::RowDensity>().set_mode(mode);
    let picture = h.render();
    picture.save_for_review(name);
    selected_row_height(&picture, ui, x)
}

#[test]
fn the_card_list_follows_the_row_density() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    // The usual rows are what the list always had; the others are taller and tighter.
    for (mode, name, height) in [
        (0, "default", 60),
        (1, "comfortable", 76),
        (2, "compact", 36),
        (0, "default-again", 60),
    ] {
        assert_eq!(
            height_with_density(&h, &ui, mode, &format!("density-list-{name}"), 8),
            height,
            "the {name} list row is the wrong height"
        );
    }
    ui.global::<Theme>().set_mode(2);
    height_with_density(&h, &ui, 2, "density-list-compact-dark", 8);
}

#[test]
fn the_table_follows_the_row_density() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::Table, "e2");
    // A table row ends in a one pixel rule, which is not the selection's colour.
    for (mode, name, height) in [
        (0, "default", 41),
        (1, "comfortable", 55),
        (2, "compact", 29),
        (0, "default-again", 41),
    ] {
        assert_eq!(
            height_with_density(&h, &ui, mode, &format!("density-table-{name}"), 3),
            height,
            "the {name} table row is the wrong height"
        );
    }
    ui.global::<Theme>().set_mode(2);
    height_with_density(&h, &ui, 2, "density-table-compact-dark", 3);
}

#[test]
fn a_density_out_of_range_is_the_nearest_one() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    assert_eq!(height_with_density(&h, &ui, 77, "density-high", 8), 36);
    assert_eq!(height_with_density(&h, &ui, -3, "density-low", 8), 60);
}

#[test]
fn the_density_menu_in_the_list_header_picks_a_density() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    let picked = Rc::new(RefCell::new(Vec::new()));
    let p = Rc::clone(&picked);
    v.on_density_picked(move |mode| p.borrow_mut().push(mode));
    let _ = h.render();
    // The list is 460 px wide with the sidebar closed; the button is its last item, 12 px from the edge,
    // centred in the title strip that sits under the 56 px header.
    click(&h, 460.0 - 12.0 - 16.0, 56.0 + 28.0);
    let menu = h.render();
    menu.save_for_review("density-menu");
    // The menu opens just under the button (at 104 px, with a 6 px edge): "Sort by" (26 px) and five things
    // to sort by (32 px each), a line (9 px), "Row density" (26 px), then Default, Comfortable and Compact.
    let densities = 104.0 + 6.0 + 26.0 + 5.0 * 32.0 + 9.0 + 26.0;
    click(&h, 380.0, densities + 2.0 * 32.0 + 16.0);
    assert_eq!(
        *picked.borrow(),
        [2],
        "the last line of the menu is Compact"
    );
}

// ---- table columns: dragging their borders ------------------------------------------------------------

/// Presses at `from`, drags to `to` in a few steps, and lets go. Returns a picture taken just before letting go.
fn drag(h: &Headless, from: (f32, f32), to: (f32, f32)) -> vault_ui::testing::Picture {
    let at = |x: f32, y: f32| LogicalPosition::new(x, y);
    let window = h.window();
    window.dispatch_event(WindowEvent::PointerMoved {
        position: at(from.0, from.1),
    });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(from.0, from.1),
        button: PointerEventButton::Left,
    });
    for step in 1..=4_u8 {
        let t = f32::from(step) / 4.0;
        window.dispatch_event(WindowEvent::PointerMoved {
            position: at(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t),
        });
    }
    let during = h.render();
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at(to.0, to.1),
        button: PointerEventButton::Left,
    });
    h.tick();
    during
}

/// What `table_with_title` gives back: the window, the interface, the widths it was asked to give columns
/// (key and pixels), and the first picture of the table.
type TableUnderTest = (
    Headless,
    AppWindow,
    Rc<RefCell<Vec<(String, i32)>>>,
    vault_ui::testing::Picture,
);

/// A wide window in table view whose Title column is `title` pixels wide. The pane starts at x = 236 (the
/// sidebar), the tick boxes take 44, so the Title column spans x = 280 ..= 280 + `title`; its titles are at y = 130.
fn table_with_title(title: i32) -> TableUnderTest {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::Table, "e2");
    let v = ui.global::<VaultUi>();
    // These tests measure from the sidebar's right edge; the sidebar starts closed, so open it.
    v.set_sidebar_open(true);
    v.set_title_column(title_column(title));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    v.on_resize_column(move |key, width| s.borrow_mut().push((key.to_string(), width)));
    // The first picture of the table, to compare later ones with (a picture taken when nothing has changed is blank).
    let first = h.render();
    (h, ui, seen, first)
}

#[test]
fn dragging_a_column_border_shows_a_guide_and_reports_the_new_width() {
    let (h, _ui, seen, before) = table_with_title(300);
    before.save_for_review("table-resize-before");
    // The border is at the right edge of the Title column: x = 280 + 300.
    let during = drag(&h, (576.0, 130.0), (676.0, 130.0));
    during.save_for_review("table-resize-during");
    // 100 px to the right of where it was pressed: the Title column becomes 400 px wide.
    assert_eq!(*seen.borrow(), [("title".to_owned(), 400)]);
    // The guide line is drawn at the new border (x = 280 + 400) while the mouse is down, and is gone afterwards.
    assert_ne!(
        during.at(680, 400),
        before.at(680, 400),
        "no guide line while dragging"
    );
    assert_eq!(
        h.render().at(680, 400),
        before.at(680, 400),
        "the guide line stays after letting go"
    );
}

#[test]
fn a_column_cannot_be_dragged_narrower_than_its_least() {
    let (h, _ui, seen, _first) = table_with_title(300);
    let _ = drag(&h, (576.0, 130.0), (300.0, 130.0));
    // The Title column keeps at least 120 px.
    assert_eq!(*seen.borrow(), [("title".to_owned(), 120)]);
}

#[test]
fn a_click_on_a_border_changes_nothing_and_a_double_click_hands_the_width_back() {
    let (h, _ui, seen, _first) = table_with_title(300);
    click(&h, 576.0, 130.0);
    assert!(
        seen.borrow().is_empty(),
        "a click that moved nothing resized the column"
    );
    click(&h, 576.0, 130.0);
    click(&h, 576.0, 130.0);
    // Two quick clicks are a double-click: the width goes back to the layout (0).
    let seen = seen.borrow();
    assert!(
        seen.iter()
            .all(|(key, width)| key == "title" && *width == 0),
        "{seen:?}"
    );
}

#[test]
fn columns_with_chosen_widths_keep_them_and_a_wide_table_scrolls_sideways() {
    let (h, ui) = window(1280, 800);
    open_vault(&ui, ViewMode::Table, "e2");
    let v = ui.global::<VaultUi>();
    // Title 300, Username 260, Password 140, Address 500, Group 120, Expires 90, Modified 110, plus the 88 on the sides.
    v.set_title_column(title_column(300));
    let shown = [
        "username", "password", "url", "group", "expires", "modified",
    ];
    let widths = [("username", 260), ("url", 500)];
    let all = columns(&shown);
    let model: Vec<ColumnInfo> = slint::Model::iter(&all)
        .map(|c| {
            let fixed = widths
                .iter()
                .find(|w| w.0 == c.key.as_str())
                .map_or(0, |w| w.1);
            if fixed > 0 {
                column(&c.key, &c.title, c.width, c.sortable, c.visible, fixed)
            } else {
                c
            }
        })
        .collect();
    v.set_columns(ModelRc::new(VecModel::from(model)));
    v.set_table_min_width(88 + 300 + 260 + 92 + 500 + 56 + 68 + 100);
    let picture = h.render();
    picture.save_for_review("table-scrolls-sideways");
    assert!(picture.distinct_colours() > 8);

    // Scrolling the list sideways carries the column titles with it, so they stay over their columns.
    h.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(700.0, 300.0),
        delta_x: -400.0,
        delta_y: 0.0,
    });
    let scrolled = h.render();
    scrolled.save_for_review("table-scrolled-sideways");
    // The selected row's highlight reaches past where the pane ended before scrolling (it is as wide as the columns).
    assert_ne!(
        scrolled.at(1200, 194),
        scrolled.at(1200, 152),
        "the selected row stops short"
    );
    // The first column in view is Username: its title and its cells start at the same x.
    let first_ink = |y: std::ops::Range<u32>| {
        (252..500).find(|x| {
            y.clone().any(|y| {
                let c = scrolled.at(*x, y);
                c[0] < 170 && c[1] < 170 && c[2] < 170
            })
        })
    };
    let title = first_ink(120..140).expect("no column title in view");
    let cell = first_ink(160..178).expect("no cell in view");
    assert!(
        title.abs_diff(cell) <= 3,
        "the titles are at {title} and the cells at {cell}"
    );
}

// ---- the quieter states ------------------------------------------------------------------------------

/// Clicks with the right mouse button.
fn right_click(h: &Headless, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Right;
    h.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    h.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    h.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    h.tick();
}

/// The vault with the second to the fourth entry selected, outside and inside the Recycle bin.
fn several_selected(view: ViewMode, name: &str) {
    let (h, ui) = window(1040, 680);
    open_vault(&ui, view, "e2");
    let v = ui.global::<VaultUi>();
    let mut rows = sample_rows("");
    for row in &mut rows[1..4] {
        row.selected = true;
    }
    v.set_rows(ModelRc::new(VecModel::from(rows)));
    v.set_selected_count(3);
    v.set_has_detail(false);
    shot(&h, &format!("several-{name}"));
    v.set_in_bin(true);
    shot(&h, &format!("several-{name}-bin"));
}

#[test]
fn several_entries_selected_in_the_list_get_their_own_actions() {
    several_selected(ViewMode::List, "list");
}

#[test]
fn several_entries_selected_in_the_table_get_their_own_actions() {
    several_selected(ViewMode::Table, "table");
}

#[test]
fn an_empty_list_says_what_to_do_next() {
    let (h, ui) = window(1040, 680);
    open_vault(&ui, ViewMode::List, "e2");
    let v = ui.global::<VaultUi>();
    v.set_rows(ModelRc::new(VecModel::from(Vec::<EntryRow>::new())));
    v.set_has_detail(false);
    v.set_selected_count(0);
    v.set_total(0);
    v.set_count_text("No entries".into());
    v.set_empty_title("This vault is empty".into());
    v.set_empty_hint("Add your first entry with New entry, or press Ctrl N.".into());
    shot(&h, "empty-vault");
    v.set_total(12);
    v.set_query("zebra".into());
    v.set_empty_title("Nothing found".into());
    v.set_empty_hint("Try fewer or other words.".into());
    v.set_can_widen(true);
    v.set_list_title("Favourites".into());
    shot(&h, "empty-search");
    v.set_view(ViewMode::Table);
    shot(&h, "empty-search-table");
    v.set_view(ViewMode::List);
    v.set_query("".into());
    v.set_can_widen(false);
    v.set_empty_title("The Recycle bin is empty".into());
    v.set_empty_hint("Deleted entries wait here for a while before they are erased.".into());
    v.set_in_bin(true);
    v.set_list_title("Recycle bin".into());
    shot(&h, "empty-bin");
}

#[test]
fn the_menus_of_a_group_and_of_an_entry() {
    let (h, ui) = window(1040, 680);
    open_vault(&ui, ViewMode::List, "e2");
    ui.global::<VaultUi>().set_sidebar_open(true);
    let _ = h.render();
    // "Work" in the sidebar.
    right_click(&h, 80.0, 347.0);
    h.render().save_for_review("group-menu");
    h.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Escape.into(),
    });
    click(&h, 1000.0, 640.0);
    // The second entry in the list.
    right_click(&h, 300.0, 200.0);
    h.render().save_for_review("entry-menu");
}

#[test]
fn a_hint_appears_when_the_mouse_rests_on_an_icon() {
    let (h, ui) = window(1040, 680);
    open_vault(&ui, ViewMode::List, "e2");
    let _ = h.render();
    h.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(850.0, 28.0),
    });
    let tip = ui.global::<Tip>();
    assert_eq!(tip.get_text(), "", "not at once");
    std::thread::sleep(std::time::Duration::from_millis(600));
    h.tick();
    assert!(!tip.get_text().is_empty(), "no hint");
    h.render().save_for_review("tooltip");
    h.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(500.0, 400.0),
    });
    h.tick();
    assert_eq!(tip.get_text(), "", "it goes when the mouse does");
}

#[test]
fn the_unlock_screen_lists_the_recent_vaults() {
    let (h, ui) = window(740, 560);
    let gate = ui.global::<Gate>();
    gate.set_vault_name("Personal".into());
    gate.set_vault_detail("Opened 36 minutes ago · ~/Documents".into());
    gate.set_vault_path("/home/alex/Documents/Vaults/personal.pvault".into());
    gate.set_recents(recents());
    ui.global::<Shell>().set_screen(Screen::Unlock);
    let _ = h.render();
    click(&h, 370.0, 235.0);
    h.render().save_for_review("unlock-recents");
    gate.set_notice("Locked after 5 minutes without activity. The last change was not saved in the vault; it is in “Personal (recovered).pvault” beside it.".into());
    shot(&h, "unlock-notice");
}
