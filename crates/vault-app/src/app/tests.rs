#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::many_single_char_names,
    clippy::items_after_statements
)]
//! End-to-end tests of the controller: every test builds a real window (drawn in memory), presses the
//! interface's own callbacks, and checks what the interface shows and what ends up on disk.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model as _};
use vault_core::kdf::KdfParams;
use vault_core::{Credentials, Fields, Secret};
use vault_store::{Options, VaultFile};
use vault_ui::{
    AppWindow, ChangeMaster, Confirm, Create, Editor, Gate, Generator, GroupPicker, Notice, Picker,
    Prefs, Screen, Shell, VaultUi, testing::Headless,
};

use super::{App, Config, install};
use crate::clipboard::fake::Fake;
use crate::settings::Paths;

const START: i64 = 1_794_096_000; // 2026-11-08
const PASSPHRASE: &str = "correct horse battery staple 7491";

/// A stand-in for the computer's list of programs that start at sign-in.
#[derive(Clone, Default)]
struct FakeAutostart {
    on: Rc<Cell<bool>>,
    fail: Rc<Cell<bool>>,
}

impl crate::autostart::Autostart for FakeAutostart {
    fn is_enabled(&self) -> bool {
        self.on.get()
    }
    fn is_supported(&self) -> bool {
        true
    }
    fn set(&self, enabled: bool) -> Result<(), String> {
        if self.fail.get() {
            return Err("Cannot write the startup entry.".to_owned());
        }
        self.on.set(enabled);
        Ok(())
    }
}

struct Env {
    headless: Headless,
    ui: AppWindow,
    app: Rc<RefCell<App>>,
    dir: PathBuf,
    clip: Fake,
    autostart: FakeAutostart,
    clock: Rc<Cell<i64>>,
}

fn scratch(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "passvault-app-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fast() -> KdfParams {
    KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap()
}

fn env_in(dir: PathBuf, clock: Rc<Cell<i64>>) -> Env {
    let headless = Headless::new(1280, 800);
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1280, 800));
    ui.show().unwrap();
    let clip = Fake::new();
    let autostart = FakeAutostart::default();
    let c = Rc::clone(&clock);
    let config = Config {
        paths: Paths {
            settings_file: dir.join("config").join("settings.json"),
            portable: false,
        },
        clipboard: Box::new(clip.clone()),
        clock: Box::new(move || c.get()),
        kdf: [fast(); 3],
        inline_jobs: true,
        start_folder: Some(dir.clone()),
        autostart: Box::new(autostart.clone()),
    };
    let app = Rc::new_cyclic(|me| RefCell::new(App::new(&ui, config, me.clone())));
    install(&app, &ui);
    Env {
        headless,
        ui,
        app,
        dir,
        clip,
        autostart,
        clock,
    }
}

fn env(name: &str) -> Env {
    env_in(scratch(name), Rc::new(Cell::new(START)))
}

impl Env {
    fn screen(&self) -> Screen {
        self.ui.global::<Shell>().get_screen()
    }
    fn vault(&self) -> VaultUi<'_> {
        self.ui.global::<VaultUi>()
    }
    fn rows(&self) -> Vec<vault_ui::EntryRow> {
        self.vault().get_rows().iter().collect()
    }
    fn titles(&self) -> Vec<String> {
        self.rows().iter().map(|r| r.title.to_string()).collect()
    }
    fn tick(&self, seconds: u64, clock_seconds: i64) {
        self.clock.set(self.clock.get() + clock_seconds);
        let now = Instant::now() + Duration::from_secs(seconds);
        self.app.borrow_mut().tick(now);
    }

    /// Creates a vault called "Personal" with the usual passphrase and leaves it open.
    fn create_vault(&self) {
        self.ui.global::<Gate>().invoke_create_new();
        assert_eq!(self.screen(), Screen::Create);
        self.ui
            .global::<Create>()
            .invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), "".into());
        assert_eq!(
            self.screen(),
            Screen::Vault,
            "error: {}",
            self.ui.global::<Create>().get_error()
        );
    }

    fn vault_path(&self) -> PathBuf {
        self.dir.join("Personal.pvault")
    }

    /// Adds an entry through the editor, like a user would.
    fn add(&self, title: &str, user: &str, password: &str) {
        self.vault().invoke_new_entry();
        let e = self.ui.global::<Editor>();
        assert!(e.get_open());
        e.set_title(title.into());
        e.invoke_title_edited(title.into());
        e.set_username(user.into());
        e.set_password(password.into());
        e.invoke_save();
        assert!(!e.get_open(), "editor error: {}", e.get_error());
    }

    fn lock(&self) {
        self.vault().invoke_lock();
        assert_eq!(self.screen(), Screen::Unlock);
    }

    fn unlock(&self, password: &str) {
        self.ui.global::<Gate>().invoke_unlock(password.into());
    }

    fn selected_titles(&self) -> Vec<String> {
        self.rows()
            .into_iter()
            .filter(|r| r.selected)
            .map(|r| r.title.to_string())
            .collect()
    }

    fn click(&self, title: &str, ctrl: bool, shift: bool) {
        let id = self
            .rows()
            .into_iter()
            .find(|r| r.title == title)
            .unwrap()
            .id;
        self.vault().invoke_row_clicked(id, ctrl, shift);
    }

    fn id_of(&self, title: &str) -> slint::SharedString {
        self.rows()
            .into_iter()
            .find(|r| r.title == title)
            .unwrap()
            .id
    }
}

fn read_vault(path: &Path, password: &str) -> vault_core::Session {
    let (_file, session) =
        VaultFile::open_session(path, &Credentials::new(password, None), Options::default())
            .unwrap();
    session
}

// ---- starting and creating ---------------------------------------------------------------------------------

#[test]
fn first_run_shows_the_welcome_screen_and_creates_a_vault() {
    let e = env("create");
    assert_eq!(e.screen(), Screen::Welcome);
    e.create_vault();
    assert_eq!(e.vault().get_name(), "Personal");
    assert_eq!(e.vault().get_file_label(), "Personal.pvault");
    assert!(e.vault_path().is_file());
    assert_eq!(e.rows().len(), 0);
    assert_eq!(e.vault().get_empty_title(), "No entries yet");
    // It is remembered for next time.
    e.lock();
    assert_eq!(e.ui.global::<Gate>().get_vault_name(), "Personal");
    assert_eq!(e.ui.global::<Gate>().get_recents().row_count(), 1);
}

#[test]
fn create_form_checks_its_input() {
    let e = env("create-checks");
    let c = e.ui.global::<Create>();
    e.ui.global::<Gate>().invoke_create_new();
    c.invoke_submit("".into(), "".into(), "".into());
    assert!(c.get_error().contains("master password"));
    c.invoke_submit(
        "one passphrase of words".into(),
        "another one entirely".into(),
        "".into(),
    );
    assert!(c.get_error().contains("different"));
    c.set_name("   ".into());
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), "".into());
    assert!(c.get_error().contains("name"));
    assert_eq!(e.screen(), Screen::Create);
    assert!(!e.vault_path().exists());
}

#[test]
fn a_weak_master_password_needs_confirmation() {
    let e = env("weak");
    e.ui.global::<Gate>().invoke_create_new();
    let c = e.ui.global::<Create>();
    c.invoke_password_edited("password".into());
    assert_eq!(c.get_rating(), 0);
    assert_eq!(c.get_rating_text(), "Very weak");
    c.invoke_submit("password".into(), "password".into(), "".into());
    assert!(e.ui.global::<Confirm>().get_open(), "should ask first");
    assert_eq!(e.screen(), Screen::Create);
    // Declining keeps the form
    e.ui.global::<Confirm>().invoke_cancelled();
    assert!(!e.ui.global::<Confirm>().get_open());
    assert!(!e.vault_path().exists());
    // Accepting goes ahead
    c.invoke_submit("password".into(), "password".into(), "".into());
    e.ui.global::<Confirm>().invoke_accepted();
    assert_eq!(e.screen(), Screen::Vault);
    assert!(e.vault_path().is_file());
}

#[test]
fn presets_are_offered_with_sizes() {
    let e = env("presets");
    e.ui.global::<Gate>().invoke_create_new();
    let presets: Vec<_> = e.ui.global::<Create>().get_presets().iter().collect();
    assert_eq!(presets.len(), 3);
    assert_eq!(presets[0].name, "Balanced");
    e.ui.global::<Create>().invoke_choose_preset(2);
    assert_eq!(e.ui.global::<Create>().get_preset(), 2);
}

// ---- unlocking --------------------------------------------------------------------------------------------

#[test]
fn lock_and_unlock_round_trip() {
    let e = env("unlock");
    e.create_vault();
    e.add("Cloud Console", "root", "s3cret-one");
    e.lock();
    // The unlock card says which vault and when it was last opened, without the long path.
    let card = e.ui.global::<Gate>().get_vault_detail();
    assert!(card.starts_with("Opened "), "{card}");
    // Everything that was on screen is gone
    assert_eq!(e.rows().len(), 0);
    assert!(!e.vault().get_has_detail());
    e.unlock("wrong password");
    assert_eq!(e.screen(), Screen::Unlock);
    assert!(e.ui.global::<Gate>().get_error().contains("Wrong password"));
    e.unlock("");
    assert!(
        e.ui.global::<Gate>()
            .get_error()
            .contains("master password")
    );
    e.unlock(PASSPHRASE);
    assert_eq!(e.screen(), Screen::Vault);
    assert_eq!(e.titles(), ["Cloud Console"]);
}

#[test]
fn windows_internal_path_prefixes_are_not_shown() {
    use std::path::Path;
    let plain = |p: &str| super::plain_path(Path::new(p));
    assert_eq!(
        plain(r"\\?\C:\Users\alex\Documents"),
        Path::new(r"C:\Users\alex\Documents")
    );
    assert_eq!(plain(r"\\?\UNC\nas\vaults"), Path::new(r"\\nas\vaults"));
    assert_eq!(plain(r"C:\Users\alex"), Path::new(r"C:\Users\alex"));
    assert_eq!(
        plain("/home/alex/v.pvault"),
        Path::new("/home/alex/v.pvault")
    );
}

/// A size from the interface, in whole pixels.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn px(length: f32) -> u32 {
    length.round() as u32
}

/// The window's size in logical pixels, after the resize that follows a screen change has run.
fn window_size(e: &Env) -> (u32, u32) {
    e.headless.tick();
    let size = e.ui.window().size();
    (size.width, size.height)
}

#[test]
fn the_window_is_small_for_unlock_and_returns_to_its_size_afterwards() {
    let e = env("window-size");
    let shell = e.ui.global::<Shell>();
    let small = (px(shell.get_small_width()), px(shell.get_small_height()));
    let full = (px(shell.get_full_width()), px(shell.get_full_height()));
    assert_ne!(small, full);

    // The create form is not the unlock screen: it uses the full size.
    e.ui.global::<Gate>().invoke_create_new();
    assert_eq!(window_size(&e), full);
    e.create_vault();
    assert_eq!(
        window_size(&e),
        full,
        "opening the vault must not resize the window"
    );

    // The user makes the window bigger; locking shrinks it, unlocking brings that size back.
    e.ui.window().set_size(slint::PhysicalSize::new(1300, 850));
    assert_eq!(window_size(&e), (1300, 850));
    e.lock();
    assert_eq!(window_size(&e), small);
    e.unlock("wrong password");
    assert_eq!(
        window_size(&e),
        small,
        "a failed unlock must leave the window alone"
    );
    e.unlock(PASSPHRASE);
    assert_eq!(e.screen(), Screen::Vault);
    assert_eq!(window_size(&e), (1300, 850));
}

#[test]
fn a_maximised_window_is_maximised_again_after_unlocking() {
    let e = env("window-maximised");
    e.create_vault();
    e.ui.window().set_maximized(true);
    e.lock();
    assert!(
        !e.ui.window().is_maximized(),
        "the small window must not stay maximised"
    );
    e.unlock(PASSPHRASE);
    let _ = window_size(&e);
    assert!(
        e.ui.window().is_maximized(),
        "the window was maximised before it locked"
    );
}

#[test]
fn a_vault_open_elsewhere_is_reported() {
    let e = env("locked");
    e.create_vault();
    e.lock();
    let (_held, _s) = VaultFile::open_session(
        &e.vault_path(),
        &Credentials::new(PASSPHRASE, None),
        Options::default(),
    )
    .unwrap();
    e.unlock(PASSPHRASE);
    assert!(e.ui.global::<Gate>().get_error().contains("already open"));
    assert_eq!(e.screen(), Screen::Unlock);
}

#[test]
fn a_missing_vault_is_forgotten() {
    let e = env("missing");
    e.create_vault();
    e.lock();
    std::fs::remove_file(e.vault_path()).unwrap();
    e.unlock(PASSPHRASE);
    assert!(
        e.ui.global::<Gate>()
            .get_error()
            .contains("no longer there")
    );
    let path = e.ui.global::<Gate>().get_vault_path();
    e.ui.global::<Gate>().invoke_forget_recent(path);
    assert_eq!(e.screen(), Screen::Welcome);
}

// ---- the picker -----------------------------------------------------------------------------------------------

#[test]
fn the_built_in_picker_opens_a_vault_file() {
    let e = env("picker");
    e.create_vault();
    e.lock();
    // Forget it, then find it again through the picker.
    let path = e.ui.global::<Gate>().get_vault_path();
    e.ui.global::<Gate>().invoke_forget_recent(path);
    assert_eq!(e.screen(), Screen::Welcome);
    e.ui.global::<Gate>().invoke_open_other();
    let p = e.ui.global::<Picker>();
    assert!(p.get_open());
    let names: Vec<_> = p.get_items().iter().map(|i| i.name.to_string()).collect();
    assert!(names.contains(&"Personal.pvault".to_owned()), "{names:?}");
    // Confirming with nothing chosen says so; with a missing name too
    p.set_file_name("".into());
    p.invoke_confirm();
    assert!(!p.get_error().is_empty());
    p.invoke_choose("Personal.pvault".into());
    p.invoke_confirm();
    assert!(!p.get_open());
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(e.ui.global::<Gate>().get_vault_name(), "Personal");
    e.unlock(PASSPHRASE);
    assert_eq!(e.screen(), Screen::Vault);
}

#[test]
fn the_picker_refuses_names_that_escape_the_folder() {
    let e = env("picker-names");
    e.ui.global::<Gate>().invoke_open_other();
    let p = e.ui.global::<Picker>();
    p.invoke_choose("../etc/passwd".into());
    p.invoke_confirm();
    assert!(p.get_open());
    assert!(p.get_error().contains("file name"));
    p.invoke_cancel();
    assert!(!p.get_open());
}

#[test]
fn a_generated_key_file_is_required_to_unlock() {
    let e = env("keyfile");
    e.ui.global::<Gate>().invoke_create_new();
    e.ui.global::<Create>().invoke_generate_keyfile();
    let p = e.ui.global::<Picker>();
    assert_eq!(p.get_mode(), 1, "saving a new file");
    p.set_file_name("my.key".into());
    p.invoke_confirm();
    let key_path = e.dir.join("my.key");
    assert_eq!(std::fs::metadata(&key_path).unwrap().len(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&key_path).unwrap().permissions().mode() & 0o077,
            0,
            "key file must be private"
        );
    }
    assert_eq!(e.ui.global::<Create>().get_keyfile_label(), "my.key");
    // Key file only, no password
    e.ui.global::<Create>()
        .invoke_submit("".into(), "".into(), "".into());
    assert_eq!(
        e.screen(),
        Screen::Vault,
        "{}",
        e.ui.global::<Create>().get_error()
    );
    e.lock();
    e.unlock("");
    assert_eq!(e.screen(), Screen::Unlock, "the key file is needed");
    // No key file is chosen yet: the label is empty, which is what hides the remove button.
    assert_eq!(e.ui.global::<Gate>().get_keyfile_label(), "");
    e.ui.global::<Gate>().invoke_choose_keyfile();
    e.ui.global::<Picker>().invoke_choose("my.key".into());
    e.ui.global::<Picker>().invoke_confirm();
    assert_eq!(e.ui.global::<Gate>().get_keyfile_label(), "my.key");
    e.ui.global::<Gate>().invoke_clear_keyfile();
    assert_eq!(e.ui.global::<Gate>().get_keyfile_label(), "");
    e.ui.global::<Gate>().invoke_choose_keyfile();
    e.ui.global::<Picker>().invoke_choose("my.key".into());
    e.ui.global::<Picker>().invoke_confirm();
    e.unlock("");
    assert_eq!(e.screen(), Screen::Vault);
}

// ---- entries ---------------------------------------------------------------------------------------------------

#[test]
fn adding_and_editing_entries_is_saved_to_disk() {
    let e = env("entries");
    e.create_vault();
    e.add("Cloud Console", "root", "s3cret-one");
    e.add("Home Router", "admin", "admin");
    assert_eq!(e.titles(), ["Cloud Console", "Home Router"]);
    assert_eq!(e.vault().get_status(), "Saved locally");
    // The saved file already has both (read it after locking, which releases the file)
    e.lock();
    let session = read_vault(&e.vault_path(), PASSPHRASE);
    assert_eq!(session.vault().entries().len(), 2);
    drop(session);
    e.unlock(PASSPHRASE);
    // Edit the router
    let id = e.id_of("Home Router");
    e.vault().invoke_edit_entry(id);
    let ed = e.ui.global::<Editor>();
    assert!(ed.get_open() && !ed.get_is_new());
    assert_eq!(ed.get_title(), "Home Router");
    assert_eq!(ed.get_password(), "admin");
    assert_eq!(ed.get_rating(), 0, "admin is a very weak password");
    ed.set_username("root".into());
    ed.set_tags_text("network, Network , home".into());
    ed.invoke_save();
    assert!(!ed.get_open());
    assert_eq!(e.selected_titles(), ["Home Router"]);
    let detail = e.vault().get_detail();
    assert_eq!(detail.username, "root");
    let tags: Vec<_> = detail.tags.iter().map(|t| t.to_string()).collect();
    assert_eq!(
        tags,
        ["network", "home"],
        "duplicates ignoring case are dropped"
    );
}

#[test]
fn editor_validation_keeps_the_dialog_open_with_a_message() {
    let e = env("editor-checks");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.invoke_save();
    assert!(ed.get_open() && ed.get_error().contains("title"));
    ed.set_title("X".into());
    ed.set_has_expiry(true);
    ed.set_expires("tomorrow".into());
    ed.invoke_save();
    assert!(ed.get_error().contains("expiry"), "{}", ed.get_error());
    ed.set_expires("2027-02-30".into());
    ed.invoke_save();
    assert!(ed.get_error().contains("expiry"));
    ed.set_expires("2027-03-01".into());
    ed.set_totp("not a secret!!".into());
    ed.invoke_save();
    assert!(ed.get_error().contains("one-time"));
    ed.set_totp("JBSWY3DPEHPK3PXP".into());
    ed.invoke_save();
    assert!(!ed.get_open(), "{}", ed.get_error());
    let d = e.vault().get_detail();
    assert!(d.has_totp);
    assert!(d.expires.contains("01 Mar 2027"), "{}", d.expires);
}

#[test]
fn custom_fields_are_stored_and_protected_values_stay_out_of_the_interface() {
    let e = env("custom");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.set_title("Server".into());
    ed.invoke_add_custom();
    ed.invoke_custom_edited(0, "Account ID".into(), "1234".into());
    ed.invoke_add_custom();
    ed.invoke_custom_edited(1, "Recovery code".into(), "ABCD-EFGH".into());
    ed.invoke_custom_protected(1, true);
    ed.invoke_add_custom();
    ed.invoke_remove_custom(2);
    ed.invoke_save();
    assert!(!ed.get_open(), "{}", ed.get_error());
    let custom: Vec<_> = e.vault().get_detail().custom.iter().collect();
    assert_eq!(custom.len(), 2);
    assert_eq!(custom[0].value, "1234");
    assert!(custom[1].protected);
    assert_eq!(
        custom[1].value, "",
        "protected values are never put into the interface"
    );
    // ...but can be copied by name
    let id = e.vault().get_detail().id;
    e.vault().invoke_copy(id, "custom:Recovery code".into());
    assert_eq!(e.clip.now().as_deref(), Some("ABCD-EFGH"));
    assert_eq!(*e.clip.hidden.borrow(), vec![true]);
}

#[test]
fn searching_filters_and_ranks() {
    let e = env("search");
    e.create_vault();
    e.add("Personal Email", "alex@example.com", "pw1");
    e.add("Cloud Console", "root", "pw2");
    e.add("Email Backup", "alex", "pw3");
    e.vault().invoke_query_edited("email".into());
    assert_eq!(
        e.titles(),
        ["Email Backup", "Personal Email"],
        "a match at the start of the title ranks first"
    );
    assert!(e.vault().get_count_text().contains("2 matches"));
    e.vault().invoke_query_edited("zzz".into());
    assert_eq!(e.rows().len(), 0);
    assert_eq!(e.vault().get_empty_title(), "Nothing matches");
    e.vault().invoke_query_edited("".into());
    assert_eq!(e.rows().len(), 3);
}

#[test]
fn sorting_by_clicking_columns() {
    let e = env("sort");
    e.create_vault();
    e.add("b", "zed", "x1");
    e.add("a", "yan", "x2");
    e.add("c", "xia", "x3");
    assert_eq!(e.titles(), ["a", "b", "c"]);
    e.vault().invoke_sort_by("username".into());
    assert_eq!(e.titles(), ["c", "a", "b"]);
    assert_eq!(e.vault().get_sort_key(), "username");
    e.vault().invoke_sort_by("username".into());
    assert_eq!(e.titles(), ["b", "a", "c"]);
    assert!(e.vault().get_sort_descending());
    e.vault().invoke_sort_by("nonsense".into());
    assert_eq!(e.titles(), ["b", "a", "c"], "unknown columns are ignored");
}

#[test]
fn selection_with_click_ctrl_shift_and_arrows() {
    let e = env("selection");
    e.create_vault();
    for t in ["a", "b", "c", "d"] {
        e.add(t, "u", "pw-x");
    }
    e.vault().invoke_clear_selection();
    e.click("b", false, false);
    assert_eq!(e.selected_titles(), ["b"]);
    assert!(e.vault().get_has_detail());
    e.click("d", true, false);
    assert_eq!(e.selected_titles(), ["b", "d"]);
    assert!(!e.vault().get_has_detail(), "no single entry to show");
    assert_eq!(e.vault().get_selected_count(), 2);
    e.click("a", false, false);
    e.click("c", false, true);
    assert_eq!(e.selected_titles(), ["a", "b", "c"]);
    e.vault().invoke_clear_selection();
    e.vault().invoke_move_selection(1);
    assert_eq!(e.selected_titles(), ["a"]);
    e.vault().invoke_move_selection(1);
    e.vault().invoke_move_selection(1);
    assert_eq!(e.selected_titles(), ["c"]);
    let id = e.id_of("d");
    e.vault().invoke_toggle_checked(id);
    assert_eq!(e.selected_titles(), ["c", "d"]);
}

#[test]
fn groups_move_entries_and_the_sidebar_filters_by_group() {
    let e = env("groups");
    e.create_vault();
    e.add("Console", "root", "pw-1");
    // New group at the top level
    e.vault().invoke_add_group();
    let c = e.ui.global::<Confirm>();
    assert_eq!(c.get_input_label(), "Group name");
    c.set_input("Work".into());
    c.invoke_accepted();
    assert_eq!(e.vault().get_list_title(), "Work", "the new group is shown");
    assert_eq!(e.rows().len(), 0);
    // Move the entry in
    e.vault().invoke_nav_picked("all".into());
    e.click("Console", false, false);
    e.vault().invoke_move_selected();
    let gp = e.ui.global::<GroupPicker>();
    assert!(gp.get_open());
    let groups: Vec<_> = gp
        .get_groups()
        .iter()
        .map(|g| g.label.to_string())
        .collect();
    assert_eq!(groups, ["No group", "Work"]);
    gp.invoke_picked(1);
    assert!(!gp.get_open());
    let work = e
        .vault()
        .get_nav()
        .iter()
        .find(|n| n.label == "Work")
        .unwrap();
    assert_eq!(work.count, 1);
    e.vault().invoke_nav_picked(work.id.clone());
    assert_eq!(e.titles(), ["Console"]);
    // An empty group name is refused
    e.vault().invoke_add_group();
    c.set_input("  ".into());
    c.invoke_accepted();
    assert!(e.ui.global::<Shell>().get_toast_is_error());
}

#[test]
fn recycle_bin_restore_and_permanent_delete() {
    let e = env("bin");
    e.create_vault();
    e.add("keep", "u", "pw-1");
    e.add("drop", "u", "pw-2");
    e.click("drop", false, false);
    e.vault().invoke_delete_entries();
    assert_eq!(e.titles(), ["keep"]);
    let bin = e.vault().get_nav().iter().find(|n| n.kind == 4).unwrap();
    assert_eq!(bin.count, 1);
    e.vault().invoke_nav_picked("bin".into());
    assert!(e.vault().get_in_bin());
    assert_eq!(e.titles(), ["drop"]);
    // Restore
    e.click("drop", false, false);
    assert!(e.vault().get_detail().deleted);
    e.vault().invoke_restore_entries();
    assert_eq!(e.rows().len(), 0, "restored entries leave the bin");
    e.vault().invoke_nav_picked("all".into());
    assert_eq!(e.titles(), ["drop", "keep"]);
    // Delete again, then erase for good (with confirmation)
    e.click("drop", false, false);
    e.vault().invoke_delete_entries();
    e.vault().invoke_nav_picked("bin".into());
    e.click("drop", false, false);
    e.vault().invoke_purge_entries();
    assert!(e.ui.global::<Confirm>().get_open());
    e.ui.global::<Confirm>().invoke_cancelled();
    assert_eq!(e.rows().len(), 1, "cancelling deletes nothing");
    e.vault().invoke_empty_bin();
    e.ui.global::<Confirm>().invoke_accepted();
    assert_eq!(e.rows().len(), 0);
    e.lock();
    let s = read_vault(&e.vault_path(), PASSPHRASE);
    assert_eq!(s.vault().entries().len(), 1);
}

#[test]
fn favourites_and_duplicates() {
    let e = env("fav");
    e.create_vault();
    e.add("one", "u", "pw-1");
    let id = e.id_of("one");
    e.vault().invoke_toggle_favourite(id.clone());
    assert!(e.rows()[0].favourite);
    e.vault().invoke_nav_picked("fav".into());
    assert_eq!(e.titles(), ["one"]);
    e.vault().invoke_duplicate_entry(id);
    e.vault().invoke_nav_picked("all".into());
    assert_eq!(e.rows().len(), 2);
}

// ---- clipboard ---------------------------------------------------------------------------------------------------

#[test]
fn copying_a_password_hides_it_from_history_and_clears_it_later() {
    let e = env("clip");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    let id = e.id_of("Mail");
    e.vault().invoke_row_activated(id.clone());
    assert_eq!(e.clip.now().as_deref(), Some("hunter2-hunter2"));
    assert_eq!(*e.clip.hidden.borrow(), vec![true]);
    assert!(
        e.ui.global::<Shell>()
            .get_toast()
            .contains("cleared in 12 s")
    );
    assert_eq!(e.vault().get_flash(), format!("{id}:password"));
    e.tick(5, 5);
    assert_eq!(e.clip.now().as_deref(), Some("hunter2-hunter2"), "not yet");
    e.tick(13, 8);
    assert_eq!(e.clip.now(), None, "taken back after the delay");
    assert!(e.ui.global::<Shell>().get_toast().contains("cleared"));
}

#[test]
fn something_copied_by_the_user_afterwards_is_not_cleared() {
    let e = env("clip-other");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    let id = e.id_of("Mail");
    e.vault().invoke_copy(id, "password".into());
    e.clip.other_program_copies("a shopping list");
    e.tick(20, 20);
    assert_eq!(e.clip.now().as_deref(), Some("a shopping list"));
}

#[test]
fn locking_takes_the_password_back_from_the_clipboard() {
    let e = env("clip-lock");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    let id = e.id_of("Mail");
    e.vault().invoke_copy(id, "password".into());
    e.lock();
    assert_eq!(e.clip.now(), None);
}

#[test]
fn usernames_and_other_fields_are_copied_without_hiding_or_clearing() {
    let e = env("clip-plain");
    e.create_vault();
    e.add("Mail", "alex@example.com", "pw-pw-pw-1");
    let id = e.id_of("Mail");
    e.vault().invoke_copy(id.clone(), "username".into());
    assert_eq!(e.clip.now().as_deref(), Some("alex@example.com"));
    assert_eq!(*e.clip.hidden.borrow(), vec![false]);
    e.vault().invoke_copy(id.clone(), "url".into());
    assert!(
        e.ui.global::<Shell>().get_toast().contains("empty"),
        "{}",
        e.ui.global::<Shell>().get_toast()
    );
    e.tick(60, 60);
    assert_eq!(e.clip.now().as_deref(), Some("alex@example.com"));
    // A broken clipboard is reported, not hidden
    *e.clip.broken.borrow_mut() = true;
    e.vault().invoke_copy(id, "username".into());
    assert!(e.ui.global::<Shell>().get_toast_is_error());
}

#[test]
fn the_selected_entry_is_used_when_a_shortcut_passes_no_id() {
    let e = env("clip-shortcut");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    e.vault().invoke_copy("".into(), "password".into());
    assert_eq!(e.clip.now().as_deref(), Some("hunter2-hunter2"));
}

// ---- one-time codes, strength, reveal -----------------------------------------------------------------------------

#[test]
fn the_selected_entrys_one_time_code_counts_down() {
    let e = env("totp");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.set_title("Cloud".into());
    ed.set_totp("JBSWY3DPEHPK3PXP".into());
    ed.invoke_totp_edited("JBSWY3DPEHPK3PXP".into());
    assert_eq!(ed.get_totp_preview().len(), 7, "six digits and a space");
    ed.invoke_save();
    let code = e.vault().get_totp_code().to_string();
    assert_eq!(code.len(), 7);
    let seconds = e.vault().get_totp_seconds();
    assert!((1..=30).contains(&seconds));
    // Copy it: the raw digits, hidden
    let id = e.vault().get_detail().id;
    e.vault().invoke_copy(id, "totp".into());
    assert_eq!(e.clip.now().unwrap(), code.replace(' ', ""));
    assert_eq!(*e.clip.hidden.borrow(), vec![true]);
    // After 30+ seconds the code changes
    e.clock.set(e.clock.get() + 31);
    e.app.borrow_mut().tick(Instant::now());
    assert_ne!(e.vault().get_totp_code().to_string(), code);
}

#[test]
fn password_reveal_toggles_and_resets_on_selection_change() {
    let e = env("reveal");
    e.create_vault();
    e.add("a", "u", "first-pw-123");
    e.add("b", "u", "second-pw-456");
    e.click("a", false, false);
    assert_eq!(e.vault().get_revealed_password(), "");
    e.vault().invoke_toggle_reveal();
    assert_eq!(e.vault().get_revealed_password(), "first-pw-123");
    e.vault().invoke_toggle_reveal();
    assert_eq!(e.vault().get_revealed_password(), "");
    e.vault().invoke_toggle_reveal();
    e.click("b", false, false);
    assert_eq!(
        e.vault().get_revealed_password(),
        "",
        "a revealed password is hidden again when the selection moves"
    );
}

#[test]
fn row_strength_dots_fill_in_gradually() {
    let e = env("strength");
    e.create_vault();
    e.add("weak", "u", "password");
    e.add("strong", "u", "Zt4$kN8@wQe1-Vb6yH");
    e.lock();
    e.unlock(PASSPHRASE);
    assert!(
        e.rows().iter().all(|r| r.strength == -1),
        "not worked out yet"
    );
    e.app.borrow_mut().strength_step(Duration::from_secs(5));
    let by_title = |t: &str| {
        e.rows()
            .into_iter()
            .find(|r| r.title == t)
            .unwrap()
            .strength
    };
    assert_eq!(by_title("weak"), 0);
    assert_eq!(by_title("strong"), 4);
}

// ---- generator --------------------------------------------------------------------------------------------------

#[test]
fn the_generator_makes_passwords_and_passphrases_and_explains_bad_settings() {
    let e = env("generator");
    e.create_vault();
    e.vault().invoke_open_generator();
    let g = e.ui.global::<Generator>();
    assert!(g.get_open() && !g.get_for_editor());
    assert_eq!(g.get_result().chars().count(), 20);
    assert_eq!(g.get_rating(), 4);
    g.set_length(40);
    g.invoke_changed();
    assert_eq!(g.get_result().chars().count(), 40);
    g.set_lowercase(false);
    g.set_uppercase(false);
    g.set_digits(false);
    g.set_symbols(false);
    g.invoke_changed();
    assert_eq!(g.get_result(), "");
    assert!(g.get_note().contains("Cannot generate"), "{}", g.get_note());
    g.set_mode(1);
    g.set_words(6);
    g.invoke_changed();
    assert_eq!(g.get_result().split('-').count(), 6);
    assert_eq!(g.get_note(), "");
    g.invoke_copy();
    assert_eq!(e.clip.now().as_deref(), Some(g.get_result().as_str()));
    g.invoke_close();
    assert_eq!(
        g.get_result(),
        "",
        "the generated password is not left lying around"
    );
}

#[test]
fn a_generated_password_can_be_used_in_the_editor() {
    let e = env("generator-editor");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.invoke_generate();
    let g = e.ui.global::<Generator>();
    assert!(g.get_open() && g.get_for_editor());
    let made = g.get_result();
    g.invoke_use_password();
    assert!(!g.get_open());
    assert_eq!(ed.get_password(), made);
    assert_eq!(ed.get_rating(), 4);
    assert!(ed.get_open(), "the editor stays open");
}

// ---- locking ----------------------------------------------------------------------------------------------------

#[test]
fn idle_locking_uses_the_wall_clock_and_closes_every_dialog() {
    let e = env("idle");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    e.vault().invoke_new_entry(); // an editor open with a secret in it
    e.ui.global::<Editor>()
        .set_password("typed-but-unsaved".into());
    e.tick(1, 200);
    assert_eq!(
        e.screen(),
        Screen::Vault,
        "5 minutes is the default and 200 s have passed"
    );
    e.tick(1, 101);
    assert_eq!(e.screen(), Screen::Unlock);
    assert!(
        e.ui.global::<Gate>()
            .get_notice()
            .contains("without activity")
    );
    assert_eq!(
        e.ui.global::<Gate>().get_error(),
        "",
        "locking is not an error"
    );
    assert!(!e.ui.global::<Editor>().get_open());
    assert_eq!(e.ui.global::<Editor>().get_password(), "");
    assert_eq!(e.rows().len(), 0);
}

#[test]
fn activity_postpones_the_idle_lock() {
    let e = env("idle-activity");
    e.create_vault();
    e.tick(1, 250);
    e.app.borrow().touch_activity();
    e.tick(1, 250);
    assert_eq!(e.screen(), Screen::Vault);
    e.tick(1, 60);
    assert_eq!(e.screen(), Screen::Unlock);
}

#[test]
fn never_locking_is_respected() {
    let e = env("idle-never");
    e.create_vault();
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    p.set_auto_lock_index(5);
    p.invoke_changed();
    assert_eq!(e.vault().get_auto_lock_text(), "Auto-lock off");
    e.tick(1, 100_000);
    assert_eq!(e.screen(), Screen::Vault);
}

#[test]
fn minimising_locks_when_asked() {
    let e = env("minimise");
    e.create_vault();
    e.app.borrow_mut().on_minimized();
    assert_eq!(e.screen(), Screen::Unlock);
    e.unlock(PASSPHRASE);
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    p.set_lock_on_minimize(false);
    p.invoke_changed();
    e.app.borrow_mut().on_minimized();
    assert_eq!(e.screen(), Screen::Vault);
}

// ---- settings ------------------------------------------------------------------------------------------------------

#[test]
fn settings_are_applied_and_remembered() {
    let dir = scratch("settings");
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        e.vault().invoke_open_settings();
        let p = e.ui.global::<Prefs>();
        assert!(p.get_open() && p.get_vault_open());
        assert_eq!(p.get_auto_lock_options().row_count(), 6);
        p.set_theme(2);
        p.set_palette(5);
        p.set_clipboard_index(3);
        p.set_tray_icon(false);
        p.set_close_to_tray(true); // makes no sense without a tray icon
        p.invoke_changed();
        assert_eq!(e.ui.global::<vault_ui::Theme>().get_mode(), 2);
        assert_eq!(e.ui.global::<vault_ui::Theme>().get_palette(), 5);
        p.set_accent(4);
        p.invoke_changed();
        assert_eq!(e.ui.global::<vault_ui::Theme>().get_accent_index(), 4);
        // Another palette brings its own accent along.
        p.set_palette(8);
        p.invoke_changed();
        assert_eq!(p.get_accent(), 0);
        assert_eq!(e.ui.global::<vault_ui::Theme>().get_accent_index(), 0);
        p.set_accent(2);
        p.invoke_changed();
        assert!(
            !p.get_close_to_tray(),
            "tray options are switched off with the tray icon"
        );
        e.vault().invoke_view_picked(vault_ui::ViewMode::Table);
        e.lock();
    }
    // Slint allows one platform per thread, so the second start-up runs on its own thread.
    let check = std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        assert_eq!(e.ui.global::<vault_ui::Theme>().get_mode(), 2);
        let t = e.ui.global::<vault_ui::Theme>();
        assert_eq!(
            (t.get_palette(), t.get_accent_index()),
            (8, 2),
            "the palette and the accent are remembered"
        );
        assert_eq!(e.vault().get_view(), vault_ui::ViewMode::Table);
        assert_eq!(e.app.borrow().settings.clipboard_clear_seconds(), Some(60));
        assert_eq!(e.screen(), Screen::Unlock, "the last vault is offered");
    });
    check.join().unwrap();
}

#[test]
fn a_new_install_starts_with_the_sidebar_closed_and_the_usual_rows() {
    let e = env("fresh-look");
    assert!(
        !e.vault().get_sidebar_open(),
        "the sidebar must start closed"
    );
    assert_eq!(e.ui.global::<vault_ui::RowDensity>().get_mode(), 0);
}

#[test]
fn the_row_density_is_applied_at_once_and_remembered() {
    let dir = scratch("density");
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        let density = e.ui.global::<vault_ui::RowDensity>();
        e.vault().invoke_density_picked(2);
        assert_eq!(
            density.get_mode(),
            2,
            "the compact rows apply straight away"
        );
        e.vault().invoke_density_picked(1);
        assert_eq!(density.get_mode(), 1);
        // Nothing but a density from the interface's own menu can be stored: a wild number is "default".
        e.vault().invoke_density_picked(40);
        assert_eq!(density.get_mode(), 0);
        e.vault().invoke_density_picked(2);
        assert_eq!(
            e.app.borrow().settings.density,
            crate::settings::Density::Compact
        );
        e.lock();
    }
    // Slint allows one platform per thread, so the second start-up runs on its own thread.
    std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        assert_eq!(
            e.ui.global::<vault_ui::RowDensity>().get_mode(),
            2,
            "the density is back after a restart"
        );
    })
    .join()
    .unwrap();
}

#[test]
fn the_sidebar_is_remembered_as_the_user_left_it() {
    let dir = scratch("sidebar");
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        assert!(!e.vault().get_sidebar_open());
        // The handle in the header sets the property and then tells the program.
        e.vault().set_sidebar_open(true);
        e.vault().invoke_sidebar_toggled(true);
        assert!(e.app.borrow().settings.sidebar_open);
        e.lock();
    }
    let again = dir.clone();
    std::thread::spawn(move || {
        let e = env_in(again, Rc::new(Cell::new(START)));
        assert!(
            e.vault().get_sidebar_open(),
            "the sidebar was left open, so it is open"
        );
        e.unlock(PASSPHRASE);
        e.vault().set_sidebar_open(false);
        e.vault().invoke_sidebar_toggled(false);
    })
    .join()
    .unwrap();
    std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        assert!(
            !e.vault().get_sidebar_open(),
            "the sidebar was shut again, so it stays shut"
        );
    })
    .join()
    .unwrap();
}

#[test]
fn recycle_bin_retention_is_stored_in_the_vault() {
    let e = env("retention");
    e.create_vault();
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    p.set_bin_days_index(0);
    p.invoke_changed();
    e.lock();
    let s = read_vault(&e.vault_path(), PASSPHRASE);
    assert_eq!(s.vault().settings().recycle_bin_retention_days, 7);
}

#[test]
fn a_damaged_settings_file_falls_back_to_defaults_with_a_message() {
    let dir = scratch("settings-bad");
    std::fs::create_dir_all(dir.join("config")).unwrap();
    std::fs::write(dir.join("config").join("settings.json"), b"{{{ nope").unwrap();
    let e = env_in(dir, Rc::new(Cell::new(START)));
    assert!(
        e.ui.global::<Shell>()
            .get_toast()
            .contains("settings file could not be read")
    );
    assert_eq!(e.screen(), Screen::Welcome);
}

// ---- changing the master password -------------------------------------------------------------------------------------

#[test]
fn changing_the_master_password() {
    let e = env("master");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    e.vault().invoke_open_settings();
    e.ui.global::<Prefs>().invoke_change_master();
    let m = e.ui.global::<ChangeMaster>();
    assert!(m.get_open());
    let new = "a brand new passphrase 5521 lantern";
    m.invoke_submit("wrong".into(), new.into(), new.into());
    assert!(m.get_error().contains("not right"), "{}", m.get_error());
    m.invoke_submit(PASSPHRASE.into(), new.into(), "different".into());
    assert!(m.get_error().contains("different"));
    m.invoke_submit(PASSPHRASE.into(), new.into(), new.into());
    assert!(!m.get_open(), "{}", m.get_error());
    assert!(e.ui.global::<Shell>().get_toast().contains("changed"));
    // Still open and usable; saved with the new credentials
    assert_eq!(e.titles(), ["Mail"]);
    e.lock();
    e.unlock(PASSPHRASE);
    assert_eq!(
        e.screen(),
        Screen::Unlock,
        "the old password no longer works"
    );
    e.unlock(new);
    assert_eq!(e.screen(), Screen::Vault);
    assert_eq!(e.titles(), ["Mail"]);
}

// ---- trouble with the file --------------------------------------------------------------------------------------------

#[test]
fn a_file_changed_by_something_else_asks_before_overwriting() {
    let e = env("external");
    e.create_vault();
    e.add("one", "u", "pw-1");
    // Another program replaces the file behind our back.
    let path = e.vault_path();
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    e.add("two", "u", "pw-2");
    let c = e.ui.global::<Confirm>();
    assert!(c.get_open());
    assert!(c.get_heading().contains("changed by another program"));
    assert!(e.vault().get_status().contains("Not saved"));
    // Choosing to overwrite saves
    c.invoke_accepted();
    assert_eq!(e.vault().get_status(), "Saved locally");
    e.lock();
    let s = read_vault(&path, PASSPHRASE);
    assert_eq!(s.vault().entries().len(), 2);
}

#[test]
fn discarding_after_an_outside_change_locks_and_leaves_the_file_alone() {
    let e = env("external-discard");
    e.create_vault();
    let path = e.vault_path();
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    e.add("two", "u", "pw-2");
    e.ui.global::<Confirm>().invoke_alternate();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "the other program's file is untouched"
    );
}

#[test]
fn a_manual_lock_after_an_outside_change_goes_through_the_overwrite_question() {
    let e = env("save-external");
    e.create_vault();
    e.add("one", "u", "pw-1");
    let path = e.vault_path();
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    e.add("two", "u", "pw-2");
    e.ui.global::<Confirm>().invoke_cancelled(); // decide later
    e.vault().invoke_lock();
    assert_eq!(
        e.screen(),
        Screen::Vault,
        "not locked: the changes would be lost"
    );
    assert!(
        e.ui.global::<Confirm>()
            .get_heading()
            .contains("changed by another program")
    );
    e.ui.global::<Confirm>().invoke_alternate();
    assert_eq!(e.screen(), Screen::Unlock);
}

#[cfg(unix)]
#[test]
fn a_save_that_fails_for_another_reason_asks_before_a_manual_lock_discards_changes() {
    use std::os::unix::fs::PermissionsExt as _;
    let e = env("save-readonly");
    e.create_vault();
    e.add("one", "u", "pw-1");
    // Take away the right to write in the vault's folder.
    let dir = e.dir.clone();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    let writable = std::fs::File::create(dir.join("probe")).is_ok();
    if writable {
        // Running as a user that ignores permissions (root): the failure cannot be provoked here.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    e.add("two", "u", "pw-2");
    assert!(e.vault().get_status().contains("Not saved"));
    assert!(e.ui.global::<Shell>().get_toast_is_error());
    e.vault().invoke_lock();
    assert_eq!(e.screen(), Screen::Vault);
    assert!(e.ui.global::<Confirm>().get_heading().contains("not saved"));
    // Declining keeps working; once writing is possible again, the next change saves everything.
    e.ui.global::<Confirm>().invoke_cancelled();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    e.add("three", "u", "pw-3");
    assert_eq!(e.vault().get_status(), "Saved locally");
    e.lock();
    let s = read_vault(&e.vault_path(), PASSPHRASE);
    assert_eq!(s.vault().entries().len(), 3, "nothing was lost");
}

// ---- importing from KeePass ------------------------------------------------------------------------------------------------

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("vault-import")
        .join("tests")
        .join("fixtures")
}

#[test]
fn importing_a_keepass_database_shows_a_report() {
    let e = env("import");
    std::fs::copy(fixtures().join("basic-v4.kdbx"), e.dir.join("old.kdbx")).unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    assert!(c.get_importing());
    // Without choosing a file
    c.invoke_submit(
        PASSPHRASE.into(),
        PASSPHRASE.into(),
        "fixture-password".into(),
    );
    assert!(c.get_error().contains("KeePass file"));
    c.invoke_choose_source();
    let p = e.ui.global::<Picker>();
    let names: Vec<_> = p.get_items().iter().map(|i| i.name.to_string()).collect();
    assert_eq!(names, ["old.kdbx"], "only KeePass databases are listed");
    p.invoke_choose("old.kdbx".into());
    p.invoke_confirm();
    assert_eq!(c.get_source_label(), "old.kdbx");
    // The wrong KeePass password
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), "nope".into());
    assert_eq!(e.screen(), Screen::Create);
    assert!(
        c.get_error().contains("wrong password") || c.get_error().contains("Wrong"),
        "{}",
        c.get_error()
    );
    assert!(
        !e.vault_path().exists(),
        "nothing is created when the import fails"
    );
    // The right one
    c.invoke_submit(
        PASSPHRASE.into(),
        PASSPHRASE.into(),
        "fixture-password".into(),
    );
    assert_eq!(e.screen(), Screen::Vault, "{}", c.get_error());
    assert_eq!(e.vault().get_name(), "Personal");
    // The database holds 14 entries; 2 of them were already in KeePass's recycle bin.
    assert_eq!(e.vault().get_total(), 12);
    let n = e.ui.global::<Notice>();
    assert!(n.get_open() && n.get_heading() == "Import finished");
    assert!(n.get_body().contains("12 entries"), "{}", n.get_body());
    let bin = e.vault().get_nav().iter().find(|n| n.kind == 4).unwrap();
    assert_eq!(
        bin.count, 2,
        "KeePass's deleted entries arrive in the Recycle bin"
    );
    n.invoke_closed();
    assert!(!n.get_open());
    // It is a normal vault now: saved, protected by the new password
    e.lock();
    let s = read_vault(&e.vault_path(), PASSPHRASE);
    assert_eq!(
        s.vault()
            .entries()
            .iter()
            .filter(|e| !e.is_deleted())
            .count(),
        12
    );
}

const CSV_EXPORT: &str = "name,url,username,password,note\r\n\
Example,https://example.com,ann,pw-one-1,first\r\n\
Mail,https://mail.test,ann@mail.test,pw-two-2,\r\n\
Bank,https://bank.test,ann,pw-three-3,pin is in the safe\r\n";

/// The choice numbers of `CsvField::ALL`, as the form's drop-downs use them.
const SKIP: i32 = 0;
const TITLE: i32 = 1;
const USERNAME: i32 = 2;
const PASSWORD: i32 = 3;
const URL: i32 = 4;
const NOTES: i32 = 5;
const CUSTOM: i32 = 9;

fn csv_fields(e: &Env) -> Vec<i32> {
    e.ui.global::<Create>()
        .get_csv_columns()
        .iter()
        .map(|c| c.field)
        .collect()
}

/// Opens the import form, switches to CSV and chooses `name` in the picker.
fn choose_csv(e: &Env, name: &str) {
    let c = e.ui.global::<Create>();
    c.invoke_choose_csv();
    let p = e.ui.global::<Picker>();
    p.invoke_choose(name.into());
    p.invoke_confirm();
}

#[test]
fn importing_a_csv_file_guesses_the_columns_and_creates_a_vault() {
    let e = env("csv-import");
    std::fs::write(e.dir.join("export.csv"), CSV_EXPORT).unwrap();
    std::fs::write(e.dir.join("notes.txt"), "not an export\n").unwrap();
    std::fs::copy(fixtures().join("basic-v4.kdbx"), e.dir.join("old.kdbx")).unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    assert_eq!(c.get_format(), 0, "KeePass is the first choice");
    c.invoke_choose_format(1);
    assert_eq!(c.get_format(), 1);
    assert_eq!(c.get_csv_fields().row_count(), 10);

    // Nothing chosen yet
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), String::new().into());
    assert!(c.get_error().contains("CSV file"), "{}", c.get_error());

    c.invoke_choose_csv();
    let p = e.ui.global::<Picker>();
    let names: Vec<_> = p.get_items().iter().map(|i| i.name.to_string()).collect();
    assert_eq!(
        names,
        ["export.csv", "notes.txt"],
        "text files are listed, KeePass databases are not"
    );
    p.invoke_choose("export.csv".into());
    p.invoke_confirm();

    assert_eq!(c.get_csv_label(), "export.csv");
    assert!(
        c.get_csv_summary().contains("3 rows"),
        "{}",
        c.get_csv_summary()
    );
    assert_eq!(
        csv_fields(&e),
        [TITLE, URL, USERNAME, PASSWORD, NOTES],
        "the headings are understood"
    );
    let columns: Vec<_> = c.get_csv_columns().iter().collect();
    assert_eq!(columns[0].sample, "Example");
    assert_eq!(columns[3].header, "password");
    assert_eq!(columns[3].sample, "••••••••", "a password is never shown");
    assert!(
        !columns.iter().any(|col| col.sample.contains("pw-one-1")),
        "no secret reaches the screen"
    );

    // The person turns the notes off, then gives the title to the address column: only one column can
    // be the title, so the old one is kept as a custom field.
    c.invoke_csv_choose(4, SKIP);
    assert_eq!(csv_fields(&e)[4], SKIP);
    c.invoke_csv_choose(1, TITLE);
    assert_eq!(csv_fields(&e), [CUSTOM, TITLE, USERNAME, PASSWORD, SKIP]);
    c.invoke_csv_choose(1, URL);
    c.invoke_csv_choose(0, TITLE);
    c.invoke_csv_choose(4, NOTES);
    assert_eq!(csv_fields(&e), [TITLE, URL, USERNAME, PASSWORD, NOTES]);
    // Choices that do not exist change nothing
    c.invoke_csv_choose(99, TITLE);
    c.invoke_csv_choose(0, 99);
    c.invoke_csv_choose(-1, -1);
    assert_eq!(csv_fields(&e), [TITLE, URL, USERNAME, PASSWORD, NOTES]);

    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), String::new().into());
    assert_eq!(e.screen(), Screen::Vault, "{}", c.get_error());
    assert_eq!(e.vault().get_total(), 3);
    let n = e.ui.global::<Notice>();
    assert!(n.get_open() && n.get_heading() == "Import finished");
    assert!(n.get_body().contains("3 entries"), "{}", n.get_body());
    assert!(
        n.get_body().contains("plain text"),
        "the person is told to delete the file: {}",
        n.get_body()
    );
    assert!(
        std::fs::read(e.dir.join("export.csv")).unwrap() == CSV_EXPORT.as_bytes(),
        "the CSV file is only read"
    );
    // It is a normal vault: saved, and protected by the password just chosen
    e.lock();
    let s = read_vault(&e.vault_path(), PASSPHRASE);
    let bank = s
        .vault()
        .entries()
        .iter()
        .find(|e| e.fields.title == "Bank")
        .unwrap();
    assert_eq!(bank.fields.password.expose(), "pw-three-3");
    assert_eq!(bank.fields.username, "ann");
    assert_eq!(bank.fields.url, "https://bank.test");
    assert_eq!(bank.fields.notes, "pin is in the safe");
}

#[test]
fn a_csv_file_that_cannot_be_read_says_why_and_creates_nothing() {
    let e = env("csv-bad");
    std::fs::write(e.dir.join("latin1.csv"), b"name,password\nCaf\xe9,1\n").unwrap();
    std::fs::write(e.dir.join("header-only.csv"), "name,password\n").unwrap();
    std::fs::write(e.dir.join("ok.csv"), "name,password\nA,1\n").unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    c.invoke_choose_format(1);

    choose_csv(&e, "latin1.csv");
    assert!(c.get_error().contains("UTF-8"), "{}", c.get_error());
    assert_eq!(c.get_csv_label(), "No file chosen");
    choose_csv(&e, "header-only.csv");
    assert!(c.get_error().contains("no rows"), "{}", c.get_error());
    assert_eq!(c.get_csv_columns().row_count(), 0);

    // Every column skipped: nothing to import
    choose_csv(&e, "ok.csv");
    assert_eq!(c.get_error(), "", "a good file clears the old complaint");
    c.invoke_csv_choose(0, SKIP);
    c.invoke_csv_choose(1, SKIP);
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), String::new().into());
    assert!(
        c.get_error().contains("at least one column"),
        "{}",
        c.get_error()
    );
    assert_eq!(e.screen(), Screen::Create);
    assert!(!e.vault_path().exists());

    // A file that has been removed since it was chosen
    c.invoke_csv_choose(0, TITLE);
    std::fs::remove_file(e.dir.join("ok.csv")).unwrap();
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), String::new().into());
    assert_eq!(e.screen(), Screen::Create);
    assert!(c.get_error().contains("Cannot read"), "{}", c.get_error());
    assert!(!e.vault_path().exists());
}

#[test]
fn the_import_form_keeps_each_kind_of_import_apart() {
    let e = env("csv-apart");
    std::fs::write(e.dir.join("export.csv"), CSV_EXPORT).unwrap();
    std::fs::copy(fixtures().join("basic-v4.kdbx"), e.dir.join("old.kdbx")).unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    // A KeePass file is chosen, then the person switches to CSV and back
    c.invoke_choose_source();
    let p = e.ui.global::<Picker>();
    p.invoke_choose("old.kdbx".into());
    p.invoke_confirm();
    c.invoke_choose_format(1);
    choose_csv(&e, "export.csv");
    c.invoke_choose_format(0);
    assert_eq!(
        c.get_source_label(),
        "old.kdbx",
        "the KeePass choice is still there"
    );
    assert_eq!(c.get_csv_label(), "export.csv");

    // With KeePass showing, the CSV file is not what gets imported
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), String::new().into());
    assert!(
        c.get_error().contains("KeePass password"),
        "{}",
        c.get_error()
    );
    // Leaving and coming back starts from a clean form
    c.invoke_cancel();
    e.ui.global::<Gate>().invoke_import_keepass();
    assert_eq!(c.get_format(), 0);
    assert_eq!(c.get_csv_label(), "No file chosen");
    assert_eq!(c.get_csv_columns().row_count(), 0);
}

#[test]
fn a_key_file_that_does_not_belong_can_be_removed_and_the_error_says_so() {
    // What happened to a real person: the KeePass database itself was chosen as the key file.
    let e = env("keepass-keyfile");
    std::fs::copy(fixtures().join("basic-v4.kdbx"), e.dir.join("old.kdbx")).unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    let p = e.ui.global::<Picker>();
    c.invoke_choose_source();
    p.invoke_choose("old.kdbx".into());
    p.invoke_confirm();
    c.invoke_choose_source_keyfile();
    p.invoke_choose("old.kdbx".into());
    p.invoke_confirm();
    assert_eq!(c.get_source_keyfile_label(), "old.kdbx");

    let password = "fixture-password";
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), password.into());
    assert_eq!(e.screen(), Screen::Create);
    assert!(
        c.get_error().contains("wrong password"),
        "{}",
        c.get_error()
    );
    assert!(
        c.get_error().contains("remove the key file"),
        "the likely cause is named: {}",
        c.get_error()
    );

    c.invoke_clear_source_keyfile();
    assert_eq!(c.get_source_keyfile_label(), "None");
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), password.into());
    assert_eq!(e.screen(), Screen::Vault, "{}", c.get_error());
}

#[test]
fn a_wrong_password_without_a_key_file_suggests_one() {
    let e = env("keepass-hint");
    std::fs::copy(fixtures().join("basic-v4.kdbx"), e.dir.join("old.kdbx")).unwrap();
    e.ui.global::<Gate>().invoke_import_keepass();
    let c = e.ui.global::<Create>();
    c.invoke_choose_source();
    let p = e.ui.global::<Picker>();
    p.invoke_choose("old.kdbx".into());
    p.invoke_confirm();
    c.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), "nope".into());
    assert!(c.get_error().contains("choose it"), "{}", c.get_error());
}

// ---- the table's cell copy -------------------------------------------------------------------------------------------------

#[test]
fn table_cells_copy_their_own_content() {
    let e = env("cells");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.set_title("Router".into());
    ed.set_username("admin".into());
    ed.set_url("192.168.1.1".into());
    ed.set_password("pw-router-1".into());
    ed.invoke_save();
    let id = e.id_of("Router");
    for (cell, expected) in [
        ("title", "Router"),
        ("username", "admin"),
        ("url", "192.168.1.1"),
        ("password", "pw-router-1"),
    ] {
        e.vault().invoke_copy(id.clone(), cell.into());
        assert_eq!(e.clip.now().as_deref(), Some(expected), "{cell}");
    }
    e.vault().invoke_copy(id.clone(), "modified".into());
    assert_eq!(e.clip.now().as_deref(), Some("2026-11-08"));
    // Unknown cells copy nothing and change nothing
    e.clip.other_program_copies("untouched");
    e.vault().invoke_copy(id, "bogus".into());
    assert_eq!(e.clip.now().as_deref(), Some("untouched"));
}

#[allow(dead_code)]
fn _keep(_: Fields, _: Secret) {}

#[test]
fn table_columns_are_chosen_in_the_table_and_remembered() {
    let dir = scratch("columns");
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        e.add("Mail", "me", "pw-1");
        let columns = |e: &Env| -> Vec<(String, bool)> {
            e.vault()
                .get_columns()
                .iter()
                .map(|c| (c.key.to_string(), c.visible))
                .collect()
        };
        let before = columns(&e);
        assert!(before.contains(&("url".to_owned(), true)));
        assert!(before.contains(&("tags".to_owned(), false)));
        e.vault().invoke_toggle_column("tags".into());
        e.vault().invoke_toggle_column("url".into());
        let after = columns(&e);
        assert!(after.contains(&("tags".to_owned(), true)));
        assert!(after.contains(&("url".to_owned(), false)));
        // Sorting by a new column works.
        e.vault().invoke_sort_by("created".into());
        assert_eq!(e.vault().get_sort_key(), "created");
        e.lock();
    }
    let check = std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        let s = &e.app.borrow().settings;
        assert!(s.shows_column("tags") && !s.shows_column("url"));
    });
    check.join().unwrap();
}

/// The width the user gave a column in the table (0: it shares the free space), by key; "title" is the Title column.
fn fixed_width(e: &Env, key: &str) -> i32 {
    if key == "title" {
        return e.vault().get_title_column().fixed;
    }
    e.vault()
        .get_columns()
        .iter()
        .find(|c| c.key == key)
        .unwrap()
        .fixed
}

#[test]
fn dragged_column_widths_reach_the_table_and_are_remembered() {
    let dir = scratch("widths");
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        e.add("Mail", "me", "pw-1");
        let usual = e.vault().get_table_min_width();
        assert_eq!(fixed_width(&e, "url"), 0, "no column starts out fixed");
        e.vault().invoke_resize_column("url".into(), 320);
        e.vault().invoke_resize_column("title".into(), 10);
        e.vault().invoke_resize_column("no-such-column".into(), 300);
        assert_eq!(fixed_width(&e, "url"), 320);
        assert_eq!(
            fixed_width(&e, "title"),
            120,
            "the Title column keeps some room"
        );
        // A fixed column's least width is the width itself, and the table needs room for it.
        let url = e
            .vault()
            .get_columns()
            .iter()
            .find(|c| c.key == "url")
            .unwrap();
        assert_eq!((url.min, url.narrowest), (320, 56));
        assert_eq!(e.vault().get_title_column().min, 120);
        assert_eq!(
            e.vault().get_table_min_width(),
            usual - 80 + 320 - 200 + 120
        );
        // Hiding the column leaves the width alone, so it is there when the column comes back.
        e.vault().invoke_toggle_column("url".into());
        e.vault().invoke_toggle_column("url".into());
        assert_eq!(fixed_width(&e, "url"), 320);
        // Sorting, which refreshes the rows, keeps the widths too.
        e.vault().invoke_sort_by("created".into());
        assert_eq!(fixed_width(&e, "url"), 320);
        e.lock();
    }
    let check = std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        {
            // (Not kept past this block: a borrowed app ignores the interface's callbacks.)
            let app = e.app.borrow();
            let s = &app.settings;
            assert_eq!((s.column_width("url"), s.column_width("title")), (320, 120));
            assert_eq!(s.column_width("no-such-column"), 0);
        }
        e.unlock(PASSPHRASE);
        assert_eq!(
            e.screen(),
            Screen::Vault,
            "{}",
            e.ui.global::<Gate>().get_error()
        );
        assert_eq!(
            fixed_width(&e, "url"),
            320,
            "the table starts with the saved widths"
        );
    });
    check.join().unwrap();
}

#[test]
fn column_widths_can_be_handed_back_one_at_a_time_or_all_at_once() {
    let e = env("widths-reset");
    e.create_vault();
    for (key, width) in [("url", 300), ("group", 200), ("title", 400)] {
        e.vault().invoke_resize_column(key.into(), width);
    }
    // Zero hands one column back to the layout (this is what double-clicking a border does).
    e.vault().invoke_resize_column("url".into(), 0);
    assert_eq!(fixed_width(&e, "url"), 0);
    assert_eq!(fixed_width(&e, "group"), 200);
    e.vault().invoke_reset_widths();
    assert_eq!(fixed_width(&e, "group"), 0);
    assert_eq!(fixed_width(&e, "title"), 0);
    // "Back to usual columns" gives the widths back as well as the choice of columns.
    e.vault().invoke_resize_column("notes".into(), 500);
    e.vault().invoke_toggle_column("notes".into());
    e.vault().invoke_reset_columns();
    assert_eq!(fixed_width(&e, "notes"), 0);
    assert!(e.app.borrow().settings.table_widths.is_empty());
}

#[test]
fn going_back_to_the_usual_columns_works() {
    let e = env("columns-reset");
    e.create_vault();
    e.vault().invoke_toggle_column("notes".into());
    e.vault().invoke_toggle_column("username".into());
    e.vault().invoke_reset_columns();
    let shown: Vec<String> = e
        .vault()
        .get_columns()
        .iter()
        .filter(|c| c.visible)
        .map(|c| c.key.to_string())
        .collect();
    assert_eq!(
        shown,
        [
            "username", "password", "url", "group", "expires", "modified"
        ]
    );
}

#[test]
fn start_at_sign_in_follows_the_switch_and_the_computer() {
    let e = env("autostart");
    e.create_vault();
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    assert!(p.get_autostart_available());
    assert!(!p.get_start_at_login(), "off until the user asks");
    p.set_start_at_login(true);
    p.invoke_changed();
    assert!(e.autostart.on.get(), "the entry is written");
    p.set_start_at_login(false);
    p.invoke_changed();
    assert!(!e.autostart.on.get(), "and removed again");
    // The switch shows what is really there when the dialog opens, even if it changed behind our back.
    e.autostart.on.set(true);
    e.vault().invoke_open_settings();
    assert!(e.ui.global::<Prefs>().get_start_at_login());
}

#[test]
fn a_failed_startup_entry_puts_the_switch_back_and_says_why() {
    let e = env("autostart-fail");
    e.create_vault();
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    e.autostart.fail.set(true);
    p.set_start_at_login(true);
    p.invoke_changed();
    assert!(!e.autostart.on.get());
    assert!(!p.get_start_at_login(), "the switch goes back to off");
    let shell = e.ui.global::<Shell>();
    assert!(shell.get_toast_is_error());
    assert!(shell.get_toast().contains("startup entry"));
}

#[test]
fn portable_mode_never_writes_a_startup_entry() {
    let dir = scratch("autostart-portable");
    let headless = Headless::new(1280, 800);
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let autostart = FakeAutostart::default();
    let config = Config {
        paths: Paths {
            settings_file: dir.join("passvault-settings.json"),
            portable: true,
        },
        clipboard: Box::new(Fake::new()),
        clock: Box::new(|| START),
        kdf: [fast(); 3],
        inline_jobs: true,
        start_folder: Some(dir.clone()),
        autostart: Box::new(autostart.clone()),
    };
    let app = Rc::new_cyclic(|me| RefCell::new(App::new(&ui, config, me.clone())));
    install(&app, &ui);
    ui.global::<VaultUi>().invoke_open_settings();
    let p = ui.global::<Prefs>();
    assert!(!p.get_autostart_available());
    p.set_start_at_login(true);
    p.invoke_changed();
    assert!(!autostart.on.get());
    drop(headless);
}

// ---- Escape ------------------------------------------------------------------------------------------------

impl Env {
    /// Presses Escape on the window, as the keyboard would: the focused part of the screen sees it first.
    fn escape(&self) {
        use slint::platform::{Key, WindowEvent};
        let text: slint::SharedString = Key::Escape.into();
        let window = self.ui.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }

    /// Records what the window is asked to do, in order.
    fn watch_window(&self) -> Rc<RefCell<Vec<&'static str>>> {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = self.app.borrow_mut();
        let log = Rc::clone(&asked);
        app.hooks.hide_window = Some(Box::new(move || log.borrow_mut().push("hide")));
        let log = Rc::clone(&asked);
        app.hooks.minimize_window = Some(Box::new(move || log.borrow_mut().push("minimise")));
        asked
    }
}

#[test]
fn escape_locks_the_vault_and_minimises() {
    let e = env("esc-lock");
    e.create_vault();
    e.add("Cloud Console", "root", "s3cret-one");
    let asked = e.watch_window();
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(e.rows().len(), 0);
    assert_eq!(*asked.borrow(), ["minimise"]);
    // On the unlock screen, where the password box has the keyboard, it still gets out of the way.
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(*asked.borrow(), ["minimise", "minimise"]);
}

#[test]
fn escape_goes_to_the_tray_when_minimising_does() {
    let e = env("esc-tray");
    e.create_vault();
    let asked = e.watch_window();
    e.app.borrow_mut().settings.minimize_to_tray = true;
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(*asked.borrow(), ["hide"]);
}

#[test]
fn escape_closes_what_is_open_before_it_locks() {
    let e = env("esc-dialog");
    e.create_vault();
    e.add("Cloud Console", "root", "s3cret-one");
    let asked = e.watch_window();

    e.vault().invoke_open_settings();
    assert!(e.ui.global::<Prefs>().get_open());
    e.escape();
    assert!(!e.ui.global::<Prefs>().get_open());
    assert_eq!(e.screen(), Screen::Vault);
    assert!(asked.borrow().is_empty());

    e.vault().invoke_new_entry();
    e.escape();
    assert!(!e.ui.global::<Editor>().get_open());
    assert_eq!(e.screen(), Screen::Vault);
    assert!(asked.borrow().is_empty());

    // Nothing left to close: now it locks.
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(*asked.borrow(), ["minimise"]);
}

#[test]
fn escape_undoes_a_selection_of_several_entries_before_it_locks() {
    let e = env("esc-selection");
    e.create_vault();
    e.add("Alpha", "a", "s3cret-one");
    e.add("Bravo", "b", "s3cret-two");
    let asked = e.watch_window();
    e.click("Alpha", false, false);
    e.click("Bravo", true, false);
    assert_eq!(e.selected_titles().len(), 2);
    e.escape();
    assert!(e.selected_titles().len() < 2);
    assert_eq!(e.screen(), Screen::Vault);
    assert!(asked.borrow().is_empty());
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
}

#[test]
fn escape_on_the_welcome_screen_only_minimises() {
    let e = env("esc-welcome");
    assert_eq!(e.screen(), Screen::Welcome);
    let asked = e.watch_window();
    e.escape();
    assert_eq!(e.screen(), Screen::Welcome);
    assert_eq!(*asked.borrow(), ["minimise"]);
}

#[test]
fn escape_clears_the_search_box_before_it_locks() {
    use slint::platform::{Key, WindowEvent};
    let e = env("esc-search");
    e.create_vault();
    let asked = e.watch_window();
    let window = e.ui.window();
    let ctrl: slint::SharedString = Key::Control.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
    window.dispatch_event(WindowEvent::KeyPressed { text: "f".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: "f".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: ctrl });
    for letter in ["a", "b"] {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: letter.into(),
        });
        window.dispatch_event(WindowEvent::KeyReleased {
            text: letter.into(),
        });
    }
    assert_eq!(e.vault().get_query(), "ab");
    e.escape();
    assert_eq!(e.vault().get_query(), "");
    assert_eq!(e.screen(), Screen::Vault);
    assert!(asked.borrow().is_empty());
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
}

// ---- nothing is lost by accident -----------------------------------------------------------------------------------

/// Makes the vault's file differ from what the program last wrote, as another program would.
fn meddle(path: &Path) -> Vec<u8> {
    let mut bytes = std::fs::read(path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(path, &bytes).unwrap();
    bytes
}

#[test]
fn the_interface_has_the_palettes_the_settings_know() {
    let e = env("palettes");
    let keys: Vec<String> =
        e.ui.global::<vault_ui::Palettes>()
            .get_keys()
            .iter()
            .map(|k| k.to_string())
            .collect();
    assert_eq!(keys, crate::settings::PALETTES);
}

#[test]
fn closing_the_editor_asks_only_when_something_was_typed() {
    let e = env("discard");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    let ed = e.ui.global::<Editor>();
    let c = e.ui.global::<Confirm>();
    // Opened and closed again: nothing to ask.
    e.vault().invoke_edit_entry(e.id_of("Mail"));
    ed.invoke_cancel();
    assert!(!ed.get_open() && !c.get_open());
    // Something typed: the first answer goes back to it, the second throws it away.
    e.vault().invoke_edit_entry(e.id_of("Mail"));
    ed.set_notes("a long recovery code".into());
    ed.invoke_cancel();
    assert!(ed.get_open() && c.get_open() && c.get_dangerous());
    c.invoke_cancelled();
    assert!(ed.get_open() && !c.get_open());
    assert_eq!(ed.get_notes(), "a long recovery code");
    ed.invoke_cancel();
    c.invoke_accepted();
    assert!(!ed.get_open());
    // A custom field counts too, and typing something and taking it back does not.
    e.vault().invoke_new_entry();
    ed.invoke_add_custom();
    ed.invoke_cancel();
    assert!(c.get_open());
    c.invoke_cancelled();
    ed.invoke_remove_custom(0);
    ed.set_title("x".into());
    ed.set_title("".into());
    ed.invoke_cancel();
    assert!(!ed.get_open() && !c.get_open());
}

#[test]
fn a_custom_field_without_a_name_is_not_dropped_silently() {
    let e = env("unnamed");
    e.create_vault();
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.set_title("Bank".into());
    ed.invoke_add_custom();
    ed.invoke_custom_edited(0, "".into(), "4821".into());
    ed.invoke_save();
    assert!(
        ed.get_open() && ed.get_error().contains("name"),
        "{}",
        ed.get_error()
    );
    ed.invoke_custom_edited(0, "PIN".into(), "4821".into());
    // An empty row is only an empty row.
    ed.invoke_add_custom();
    ed.invoke_save();
    assert!(!ed.get_open(), "{}", ed.get_error());
    e.click("Bank", false, false);
    assert_eq!(e.vault().get_detail().custom.row_count(), 1);
}

#[test]
fn closing_the_window_asks_when_an_entry_is_being_edited() {
    use super::Closing;
    let e = env("close-editing");
    e.create_vault();
    e.app.borrow_mut().settings.tray_icon = false;
    let quits = Rc::new(Cell::new(0));
    let q = Rc::clone(&quits);
    e.app.borrow_mut().hooks.quit = Some(Box::new(move || q.set(q.get() + 1)));
    e.vault().invoke_new_entry();
    let ed = e.ui.global::<Editor>();
    ed.set_title("half typed".into());
    let closing = e.app.borrow_mut().on_close_requested();
    assert_eq!(closing, Closing::Stay);
    let c = e.ui.global::<Confirm>();
    assert!(c.get_open());
    c.invoke_cancelled();
    assert!(ed.get_open(), "the editor is still there");
    assert_eq!(quits.get(), 0);
    let closing = e.app.borrow_mut().on_close_requested();
    assert_eq!(closing, Closing::Stay);
    c.invoke_accepted();
    assert_eq!(quits.get(), 1);
    assert!(!e.app.borrow().is_open(), "the vault is closed first");
}

#[test]
fn closing_the_window_quits_or_hides() {
    use super::Closing;
    let e = env("close");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    let asked = e.watch_window();
    e.app.borrow_mut().settings.close_to_tray = true;
    let closing = e.app.borrow_mut().on_close_requested();
    assert_eq!(closing, Closing::Hide);
    assert_eq!(*asked.borrow(), ["hide"]);
    assert_eq!(e.screen(), Screen::Unlock, "hiding counts as minimising");
    e.app.borrow_mut().settings.close_to_tray = false;
    let closing = e.app.borrow_mut().on_close_requested();
    assert_eq!(closing, Closing::Quit);
}

#[test]
fn quitting_with_changes_that_cannot_be_saved_asks_first() {
    use super::Closing;
    let e = env("close-unsaved");
    e.create_vault();
    let before = meddle(&e.vault_path());
    e.add("two", "u", "pw-2");
    let c = e.ui.global::<Confirm>();
    c.invoke_cancelled();
    let closing = e.app.borrow_mut().request_quit();
    assert_eq!(closing, Closing::Stay);
    assert!(c.get_open() && c.get_heading().contains("another program"));
    assert_eq!(std::fs::read(e.vault_path()).unwrap(), before);
}

#[test]
fn an_idle_lock_that_cannot_save_keeps_a_copy_and_says_where() {
    let e = env("rescue");
    e.create_vault();
    e.add("one", "u", "pw-1");
    let before = meddle(&e.vault_path());
    e.add("two", "u", "pw-2");
    e.ui.global::<Confirm>().invoke_cancelled(); // and the user walks away
    e.vault().invoke_new_entry();
    e.ui.global::<Editor>().set_title("three".into());
    e.tick(1, 400);
    assert_eq!(e.screen(), Screen::Unlock);
    let notice = e.ui.global::<Gate>().get_notice();
    for part in ["without activity", "was not saved", "(recovered).pvault"] {
        assert!(notice.contains(part), "{part:?} is not in {notice:?}");
    }
    assert_eq!(
        std::fs::read(e.vault_path()).unwrap(),
        before,
        "the other program's file is left alone"
    );
    let copy = read_vault(&e.dir.join("Personal (recovered).pvault"), PASSPHRASE);
    assert_eq!(
        copy.vault().entries().len(),
        2,
        "both entries are in the copy"
    );
}

#[test]
fn discarding_on_purpose_leaves_no_copy_behind() {
    let e = env("no-rescue");
    e.create_vault();
    let _ = meddle(&e.vault_path());
    e.add("two", "u", "pw-2");
    e.ui.global::<Confirm>().invoke_alternate();
    assert_eq!(e.screen(), Screen::Unlock);
    assert!(!e.dir.join("Personal (recovered).pvault").exists());
}

#[test]
fn a_failed_save_can_be_tried_again() {
    let e = env("save-now");
    e.create_vault();
    let _ = meddle(&e.vault_path());
    e.add("one", "u", "pw-1");
    assert!(e.vault().get_save_failed());
    e.ui.global::<Confirm>().invoke_cancelled();
    e.vault().invoke_save_now();
    let c = e.ui.global::<Confirm>();
    assert!(c.get_open(), "it asks again");
    c.invoke_accepted();
    assert!(!e.vault().get_save_failed());
    assert_eq!(e.vault().get_status(), "Saved locally");
}

// ---- groups ----------------------------------------------------------------------------------------------------------

#[test]
fn groups_can_be_renamed_nested_and_deleted() {
    let e = env("group-actions");
    e.create_vault();
    let c = e.ui.global::<Confirm>();
    let id = |name: &str| {
        e.vault()
            .get_nav()
            .iter()
            .find(|n| n.label == name)
            .map(|n| n.id)
    };
    e.vault().invoke_add_group();
    c.set_input("Work".into());
    c.invoke_accepted();
    // A new entry goes into the group that is showing.
    e.add("Console", "root", "pw-1");
    e.vault().invoke_add_group_in(id("Work").unwrap());
    assert!(c.get_body().contains("Work"));
    c.set_input("Cloud".into());
    c.invoke_accepted();
    e.vault().invoke_rename_group(id("Work").unwrap());
    assert_eq!(c.get_input(), "Work", "the old name is there to edit");
    c.set_input("Office".into());
    c.invoke_accepted();
    assert!(id("Work").is_none() && id("Office").is_some() && id("Cloud").is_some());
    // Deleting asks, takes the groups inside along, and shows something that still exists.
    e.vault().invoke_nav_picked(id("Cloud").unwrap());
    e.vault().invoke_delete_group(id("Office").unwrap());
    assert!(c.get_open() && c.get_dangerous() && c.get_body().contains("1 entry"));
    assert_eq!(c.get_input_label(), "", "a question, not a text box");
    c.invoke_accepted();
    assert!(id("Office").is_none() && id("Cloud").is_none());
    assert_eq!(e.vault().get_nav_id(), "all");
    assert_eq!(e.rows().len(), 0);
    e.vault().invoke_nav_picked("bin".into());
    assert_eq!(e.titles(), ["Console"]);
    e.click("Console", false, false);
    e.vault().invoke_restore_entries();
    assert!(id("Office").is_some(), "its group came back with it");
}

// ---- finding and selecting -------------------------------------------------------------------------------------------

#[test]
fn a_search_in_one_group_can_be_widened() {
    let e = env("widen");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2");
    assert_eq!(e.vault().get_search_hint(), "Search all entries");
    e.vault().invoke_nav_picked("fav".into());
    assert_eq!(e.vault().get_search_hint(), "Search in Favourites");
    assert!(!e.vault().get_can_widen());
    e.vault().set_query("mail".into());
    e.vault().invoke_query_edited("mail".into());
    assert_eq!(e.rows().len(), 0);
    assert!(e.vault().get_can_widen());
    e.vault().invoke_search_everywhere();
    assert_eq!(e.titles(), ["Mail"]);
    assert_eq!(e.vault().get_query(), "mail", "the words are kept");
    // Enter goes to the first result.
    e.vault().invoke_search_accepted();
    assert_eq!(e.selected_titles(), ["Mail"]);
    assert_eq!(e.vault().get_cursor(), 0);
}

#[test]
fn everything_can_be_selected_and_the_ends_reached() {
    let e = env("select-all");
    e.create_vault();
    for title in ["Alpha", "Bravo", "Charlie"] {
        e.add(title, "u", "pw-123456");
    }
    e.vault().invoke_select_all();
    assert_eq!(e.vault().get_selected_count(), 3);
    assert!(!e.vault().get_has_detail());
    e.vault().invoke_jump(true);
    assert_eq!(e.selected_titles(), ["Charlie"]);
    assert_eq!(e.vault().get_cursor(), 2);
    e.vault().invoke_jump(false);
    assert_eq!(e.selected_titles(), ["Alpha"]);
    e.vault().invoke_clear_selection();
    assert_eq!(e.vault().get_cursor(), -1);
    // A shortcut with nothing selected says so instead of doing nothing.
    e.vault().invoke_copy("".into(), "password".into());
    assert!(e.ui.global::<Shell>().get_toast().contains("Select"));
}

#[test]
fn a_duplicate_gets_its_strength_too() {
    let e = env("dup-strength");
    e.create_vault();
    e.add("Mail", "alex", "hunter2-hunter2-lantern");
    let settle = || {
        for _ in 0..50 {
            e.app.borrow_mut().strength_step(Duration::from_millis(50));
        }
    };
    settle();
    e.vault().invoke_duplicate_entry(e.id_of("Mail"));
    settle();
    let strengths: Vec<i32> = e.rows().iter().map(|r| r.strength).collect();
    assert_eq!(strengths.len(), 2);
    assert!(strengths.iter().all(|s| *s >= 0), "{strengths:?}");
}

// ---- the unlock and create screens -----------------------------------------------------------------------------------

#[test]
fn a_vault_can_be_taken_off_the_recent_list() {
    let e = env("forget");
    e.create_vault();
    e.lock();
    let g = e.ui.global::<Gate>();
    let recent = g.get_recents().row_data(0).unwrap();
    assert_eq!(recent.name, "Personal");
    g.invoke_forget_recent(recent.path);
    assert_eq!(e.screen(), Screen::Welcome);
    assert!(e.vault_path().is_file(), "only the list forgets it");
}

#[test]
fn the_file_is_named_after_the_vault_until_a_place_is_chosen() {
    let e = env("file-name");
    e.ui.global::<Gate>().invoke_create_new();
    let c = e.ui.global::<Create>();
    let named = |name: &str| {
        c.set_name(name.into());
        c.invoke_name_edited(name.into());
        c.get_location().to_string()
    };
    assert!(named("Work").ends_with("Work.pvault"));
    assert!(named("Home/Office").ends_with("Home-Office.pvault"));
    assert!(
        named("").ends_with("Home-Office.pvault"),
        "nothing to go by"
    );
    c.invoke_browse_location();
    let p = e.ui.global::<Picker>();
    assert!(!p.get_hint().contains("key file"), "{}", p.get_hint());
    p.set_file_name("mine".into());
    p.invoke_confirm();
    assert!(named("Another name").ends_with("mine.pvault"));
}

#[test]
fn the_window_comes_back_at_the_size_it_had() {
    let dir = scratch("window-remembered");
    let size = |e: &Env| {
        let _ = window_size(e);
        let s = e.ui.window().size();
        (s.width, s.height)
    };
    {
        let e = env_in(dir.clone(), Rc::new(Cell::new(START)));
        e.create_vault();
        let _ = window_size(&e); // the resize that comes with the screen is over
        e.ui.window().set_size(slint::PhysicalSize::new(1300, 850));
        e.app.borrow_mut().on_resized(1300, 850);
        e.lock();
    }
    let check = std::thread::spawn(move || {
        let e = env_in(dir, Rc::new(Cell::new(START)));
        let small = size(&e);
        assert!(small.0 < 1300);
        e.unlock(PASSPHRASE);
        assert_eq!(size(&e), (1300, 850));
    });
    check.join().unwrap();
}

// ---- odds and ends ---------------------------------------------------------------------------------------------------

#[test]
fn a_retention_that_is_not_on_the_list_is_left_alone() {
    let e = env("retention-odd");
    e.create_vault();
    e.app
        .borrow_mut()
        .change(|v, now| {
            let settings = *v.settings();
            v.set_settings(
                vault_core::Settings {
                    recycle_bin_retention_days: 45,
                    ..settings
                },
                now,
            )
        })
        .unwrap();
    e.vault().invoke_open_settings();
    let p = e.ui.global::<Prefs>();
    assert_eq!(p.get_bin_days_index(), -1, "none of the choices is marked");
    p.set_theme(2);
    p.invoke_changed();
    let days = |e: &Env| {
        let app = e.app.borrow();
        app.open_vault()
            .unwrap()
            .session
            .vault()
            .settings()
            .recycle_bin_retention_days
    };
    assert_eq!(days(&e), 45);
    p.set_bin_days_index(2);
    p.invoke_changed();
    assert_eq!(days(&e), 90);
}

#[test]
fn a_question_after_a_text_box_has_no_text_box() {
    let e = env("confirm-leak");
    e.create_vault();
    e.vault().invoke_add_group();
    let c = e.ui.global::<Confirm>();
    c.set_input("half a name".into());
    e.app.borrow_mut().lock(None); // while the box is open
    assert_eq!(c.get_input(), "");
    e.unlock(PASSPHRASE);
    e.add("Mail", "alex", "hunter2-hunter2");
    e.click("Mail", false, false);
    e.vault().invoke_delete_entries();
    e.vault().invoke_empty_bin();
    assert!(c.get_open());
    assert_eq!((c.get_input_label(), c.get_input()), ("".into(), "".into()));
}

#[test]
fn a_clock_that_was_set_back_does_not_keep_the_vault_open() {
    let e = env("clock-back");
    e.create_vault();
    e.app.borrow().touch_activity();
    e.tick(1, -7200);
    assert_eq!(e.screen(), Screen::Vault);
    e.tick(1, 301);
    assert_eq!(e.screen(), Screen::Unlock, "five minutes are five minutes");
}

#[test]
fn a_second_enter_does_not_unlock_twice() {
    let e = env("double-enter");
    e.create_vault();
    e.lock();
    e.app.borrow_mut().jobs = super::jobs::Jobs::new(false); // real threads, as in the program
    e.unlock(PASSPHRASE);
    assert!(e.app.borrow().jobs.is_waiting());
    e.unlock("typed by accident");
    let give_up = Instant::now() + Duration::from_secs(20);
    while e.app.borrow().jobs.is_waiting() && Instant::now() < give_up {
        std::thread::sleep(Duration::from_millis(5));
        e.app.borrow_mut().poll_jobs();
    }
    assert_eq!(e.screen(), Screen::Vault);
    assert_eq!(e.ui.global::<Gate>().get_error(), "");
}

#[test]
fn the_encryption_strength_can_be_changed_with_the_master_password() {
    let e = env("kdf");
    let stronger =
        KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS + 1, 1).unwrap();
    e.create_vault();
    e.app.borrow_mut().kdf[1] = stronger;
    e.vault().invoke_open_settings();
    e.ui.global::<Prefs>().invoke_change_master();
    let m = e.ui.global::<ChangeMaster>();
    assert_eq!(m.get_preset_options().row_count(), 3);
    assert_eq!(m.get_preset(), 0, "the strength it has now is marked");
    m.set_preset(1);
    // The same password again is fine: only the strength changes.
    m.invoke_submit(PASSPHRASE.into(), PASSPHRASE.into(), PASSPHRASE.into());
    assert!(!m.get_open(), "{}", m.get_error());
    e.lock();
    assert_eq!(
        read_vault(&e.vault_path(), PASSPHRASE).kdf_params(),
        stronger
    );
}

#[test]
fn an_opened_dialog_puts_the_keyboard_in_its_first_box() {
    use slint::platform::WindowEvent;
    let e = env("dialog-focus");
    e.create_vault();
    let typed = |text: &str| {
        for c in text.chars() {
            let text: slint::SharedString = c.into();
            let window = e.ui.window();
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.dispatch_event(WindowEvent::KeyReleased { text });
        }
    };
    e.vault().invoke_new_entry();
    typed("Mail");
    let ed = e.ui.global::<Editor>();
    assert_eq!(ed.get_title(), "Mail");
    // Ctrl+Enter saves, also from inside a box.
    let ctrl: slint::SharedString = slint::platform::Key::Control.into();
    let window = e.ui.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
    typed("\n");
    window.dispatch_event(WindowEvent::KeyReleased { text: ctrl });
    assert!(!ed.get_open());
    assert_eq!(e.titles(), ["Mail"]);
    // A text box in a question, too.
    e.vault().invoke_add_group();
    typed("Work");
    let c = e.ui.global::<Confirm>();
    assert_eq!(c.get_input(), "Work");
    c.invoke_accepted();
    e.vault().invoke_new_entry();
    e.escape();
    assert!(!ed.get_open());
}

#[test]
fn escape_leaves_the_window_the_size_it_was() {
    let e = env("esc-size");
    e.create_vault();
    let before = window_size(&e);
    let _asked = e.watch_window();
    e.escape();
    assert_eq!(e.screen(), Screen::Unlock);
    assert_eq!(window_size(&e), before, "resized on its way out");
    e.unlock(PASSPHRASE);
    assert_eq!(window_size(&e), before);
    // Locking without minimising still makes it small.
    e.lock();
    assert_ne!(window_size(&e), before);
}
