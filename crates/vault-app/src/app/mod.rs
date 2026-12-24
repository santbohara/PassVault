//! The controller: connects the interface to the vault.
//!
//! [`App`] owns everything that changes while the program runs: which vault is open, what is selected,
//! what the clipboard is holding, which dialog is up. The interface calls it through callbacks (see
//! [`install`]); it answers by setting properties. Heavy work (key derivation, importing) runs on a worker
//! thread so the window stays responsive, and its result comes back through a channel that a timer
//! drains on the interface thread.

mod editor;
mod gate;
mod jobs;
mod prefs;
mod vault_view;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use vault_core::kdf::KdfParams;
use vault_core::search::SearchIndex;
use vault_core::{EntryId, Session, Timestamp};
use vault_store::VaultFile;
use vault_ui::{
    AppWindow, ChangeMaster, Choice, Confirm, Create, CustomRow, Editor, EntryRow, Gate, Generator,
    GroupPicker, NavItem, Notice, Picker, PickerItem, Prefs, RecentVault, Screen, Shell, Theme,
    VaultUi,
};
use zeroize::Zeroizing;

use crate::browse::{Nav, Selection, Sort};
use crate::clipboard::{Clipboard, Keeper};
use crate::settings::{self, Paths, Settings};
use crate::timefmt;

use self::jobs::Jobs;

use self::jobs::Outcome;

/// Everything the controller needs from outside, so tests can substitute the clipboard, the clock, the
/// key-derivation cost and the thread model.
pub struct Config {
    /// Where settings live.
    pub paths: Paths,
    /// The clipboard.
    pub clipboard: Box<dyn Clipboard>,
    /// The current time as Unix seconds.
    pub clock: Box<dyn Fn() -> Timestamp>,
    /// Costs for the three encryption presets (balanced, strong, paranoid).
    pub kdf: [KdfParams; 3],
    /// Run heavy work immediately on the calling thread (tests) instead of on a worker.
    pub inline_jobs: bool,
    /// Where the file picker starts the first time.
    pub start_folder: Option<PathBuf>,
    /// The list of programs that start when the user signs in.
    pub autostart: Box<dyn crate::autostart::Autostart>,
}

impl Config {
    /// The real thing.
    #[must_use]
    pub fn system() -> Self {
        Self {
            paths: Paths::detect(),
            clipboard: Box::new(crate::clipboard::SystemClipboard::new()),
            clock: Box::new(timefmt::now),
            kdf: [KdfParams::BALANCED, KdfParams::STRONG, KdfParams::PARANOID],
            inline_jobs: false,
            start_folder: None,
            autostart: Box::new(crate::autostart::SystemAutostart),
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("paths", &self.paths)
            .finish_non_exhaustive()
    }
}

/// Called with the new settings.
pub type SettingsHook = Box<dyn Fn(&Settings)>;

/// Things the program shell (window, tray) wants to hear about.
#[derive(Default)]
pub struct Hooks {
    /// Called after the app's settings changed (the tray reads them).
    pub settings_changed: Option<SettingsHook>,
    /// Called when the vault locks or unlocks, with whether it is open.
    pub open_changed: Option<Box<dyn Fn(bool)>>,
    /// Called when the user asks to hide the window to the tray (minimise or close with that setting on).
    pub hide_window: Option<Box<dyn Fn()>>,
    /// Minimises the window to the taskbar.
    pub minimize_window: Option<Box<dyn Fn()>>,
    /// Ends the program (the user confirmed it after being asked).
    pub quit: Option<Box<dyn Fn()>>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

/// An open vault and everything that describes how it is being looked at.
pub(crate) struct OpenVault {
    file: VaultFile,
    session: Session,
    /// The key file used to unlock, kept so the current credentials can be checked before changing them.
    keyfile: Option<Zeroizing<Vec<u8>>>,
    index: SearchIndex,
    nav: Nav,
    sort: Sort,
    query: String,
    /// The entries shown, in order.
    order: Vec<EntryId>,
    selection: Selection,
    /// Whether the selected entry's password is on screen.
    revealed: bool,
    /// Password strength per entry, filled in gradually after unlocking.
    strength: std::collections::HashMap<EntryId, i32>,
    /// Entries whose strength is still to be worked out (a stack: the last is next).
    strength_todo: Vec<EntryId>,
    /// Where each shown entry is in `order`.
    position: std::collections::HashMap<EntryId, usize>,
    /// What was shown as selected last time, so only changed rows are redrawn.
    shown_selected: Vec<EntryId>,
    /// The last attempt to save failed.
    save_failed: bool,
}

pub(crate) enum State {
    Closed,
    Open(Box<OpenVault>),
    /// The vault was handed to a worker thread (changing the master password).
    Working,
}

/// A question or message the user is looking at, and what to do with the answer.
pub(crate) enum Prompt {
    DeleteForever(Vec<EntryId>),
    EmptyBin,
    /// The master password looks weak; the form values are kept to continue with.
    WeakMaster,
    /// The vault file changed on disk while we had it open.
    ExternalChange,
    /// Locking while a save is failing would lose changes.
    LockUnsaved,
    /// Nothing to do on acceptance; just a message.
    Info,
    /// Waiting for the name of a new group (inside this parent).
    NewGroup(vault_core::GroupId),
    /// Waiting for a group's new name.
    RenameGroup(vault_core::GroupId),
    /// A group and what is in it go to the recycle bin.
    DeleteGroup(vault_core::GroupId),
    /// Closing the editor would throw away what was typed.
    DiscardEdit,
    /// Quitting would lose something.
    Quit,
}

/// What to do about a request to close the window or quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    /// End the program; everything is cleaned up.
    Quit,
    /// Only hide the window (it stays in the tray).
    Hide,
    /// Do nothing yet: the user is being asked about something that would be lost.
    Stay,
}

/// The controller.
pub struct App {
    pub(crate) ui: slint::Weak<AppWindow>,
    pub(crate) me: Weak<RefCell<App>>,
    pub(crate) paths: Paths,
    pub(crate) settings: Settings,
    pub(crate) clock: Box<dyn Fn() -> Timestamp>,
    pub(crate) clip: Keeper<Box<dyn Clipboard>>,
    pub(crate) autostart: Box<dyn crate::autostart::Autostart>,
    pub(crate) kdf: [KdfParams; 3],
    pub(crate) jobs: Jobs,
    pub(crate) state: State,
    pub(crate) gate: gate::GateState,
    pub(crate) create: gate::CreateForm,
    pub(crate) picker: Option<gate::PickerSession>,
    pub(crate) last_folder: Option<PathBuf>,
    pub(crate) editor: Option<editor::EditorSession>,
    pub(crate) prompt: Option<Prompt>,
    pub(crate) move_ids: Vec<EntryId>,
    pub(crate) move_targets: Vec<crate::browse::GroupChoice>,
    /// The key file chosen in the change-master dialog.
    pub(crate) change_key: Option<gate::KeyFile>,
    pub(crate) rows: Rc<VecModel<EntryRow>>,
    pub(crate) custom: Rc<VecModel<CustomRow>>,
    /// The time of the last key press or mouse movement, shared with the window hook.
    pub(crate) activity: Rc<std::cell::Cell<Timestamp>>,
    pub(crate) hooks: Hooks,
    toast_timer: Timer,
    flash_timer: Timer,
    tick_timer: Timer,
    pub(crate) poll_timer: Timer,
    pub(crate) strength_timer: Timer,
    pub(crate) kdf_time: Option<Duration>,
    /// Resizes the window when the screen changes (small for unlock, full for the rest).
    window: crate::window::Fitter,
}

impl App {
    /// Builds the controller and shows the first screen.
    #[must_use]
    pub fn new(ui: &AppWindow, config: Config, me: Weak<RefCell<Self>>) -> Self {
        let loaded = settings::load(&config.paths.settings_file);
        let damaged = matches!(loaded, settings::Loaded::Damaged(_));
        let settings = loaded.into_settings();
        let now = (config.clock)();
        let window = crate::window::Fitter::new(remembered_window(&settings));
        let mut app = Self {
            ui: ui.as_weak(),
            me,
            paths: config.paths,
            settings,
            clock: config.clock,
            clip: Keeper::new(config.clipboard),
            autostart: config.autostart,
            kdf: config.kdf,
            jobs: Jobs::new(config.inline_jobs),
            state: State::Closed,
            gate: gate::GateState::default(),
            create: gate::CreateForm::default(),
            picker: None,
            last_folder: config.start_folder,
            editor: None,
            prompt: None,
            move_ids: Vec::new(),
            move_targets: Vec::new(),
            change_key: None,
            rows: Rc::new(VecModel::default()),
            custom: Rc::new(VecModel::default()),
            activity: Rc::new(std::cell::Cell::new(now)),
            hooks: Hooks::default(),
            toast_timer: Timer::default(),
            flash_timer: Timer::default(),
            tick_timer: Timer::default(),
            poll_timer: Timer::default(),
            strength_timer: Timer::default(),
            kdf_time: None,
            window,
        };
        app.initialise(damaged);
        app
    }

    fn initialise(&mut self, damaged_settings: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.global::<Shell>()
            .set_version(env!("CARGO_PKG_VERSION").into());
        ui.global::<Shell>().set_title("PassVault".into());
        ui.global::<VaultUi>()
            .set_rows(ModelRc::from(Rc::clone(&self.rows)));
        ui.global::<Editor>()
            .set_custom(ModelRc::from(Rc::clone(&self.custom)));
        self.apply_theme();
        ui.global::<VaultUi>()
            .set_view(if self.settings.table_view {
                vault_ui::ViewMode::Table
            } else {
                vault_ui::ViewMode::List
            });
        ui.global::<VaultUi>()
            .set_sidebar_open(self.settings.sidebar_open);
        ui.global::<vault_ui::RowDensity>()
            .set_mode(self.settings.density.index());
        self.show_gate(None);
        if damaged_settings {
            self.toast(
                "Your settings file could not be read, so the defaults are in use.",
                true,
            );
        }
    }

    // ---- small helpers -------------------------------------------------------------------------------

    pub(crate) fn now(&self) -> Timestamp {
        (self.clock)()
    }

    pub(crate) fn with_ui(&self, f: impl FnOnce(&AppWindow)) {
        if let Some(ui) = self.ui.upgrade() {
            f(&ui);
        }
    }

    /// Changes the screen, and the size of the window with it.
    pub(crate) fn show_screen(&mut self, s: Screen) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.global::<Shell>().set_screen(s);
        self.window.screen_changed(&ui, s);
    }

    pub(crate) fn apply_theme(&self) {
        let mode = self.settings.theme.index();
        let palette = self.settings.palette_index();
        let accent = i32::try_from(self.settings.accent).unwrap_or(0);
        self.with_ui(|ui| {
            let t = ui.global::<Theme>();
            t.set_mode(mode);
            t.set_palette(palette);
            t.set_accent_index(accent);
            crate::window::sync_title_bar(ui);
        });
    }

    /// The window has a new inner size, in physical pixels (or was maximised or restored).
    pub fn on_resized(&mut self, width: u32, height: u32) {
        if let Some(ui) = self.ui.upgrade() {
            self.window.note(&ui, width, height);
        }
    }

    /// Keeps the size of the vault window for the next start. Not worth a message if it cannot be written.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a window's size, checked on reading
    pub(crate) fn remember_window(&mut self) {
        let (size, maximized) = self.window.remembered();
        let (width, height) = size.map_or((0, 0), |s| {
            (s.width.round() as u32, s.height.round() as u32)
        });
        let s = &mut self.settings;
        if (s.window_width, s.window_height, s.window_maximized) != (width, height, maximized) {
            (s.window_width, s.window_height, s.window_maximized) = (width, height, maximized);
            let _ = settings::save(&self.paths.settings_file, &self.settings);
        }
    }

    pub(crate) fn save_settings(&mut self) {
        if let Err(e) = settings::save(&self.paths.settings_file, &self.settings) {
            self.toast(&format!("Could not save your settings: {e}"), true);
        }
        if let Some(hook) = &self.hooks.settings_changed {
            hook(&self.settings);
        }
    }

    /// Shows a short message at the bottom of the window for a few seconds.
    pub(crate) fn toast(&mut self, text: &str, is_error: bool) {
        self.with_ui(|ui| {
            let shell = ui.global::<Shell>();
            shell.set_toast(text.into());
            shell.set_toast_is_error(is_error);
        });
        let me = self.me.clone();
        let secs = if is_error { 6 } else { 3 };
        self.toast_timer.start(
            TimerMode::SingleShot,
            Duration::from_secs(secs),
            move || {
                if let Some(app) = me.upgrade()
                    && let Ok(app) = app.try_borrow()
                {
                    app.with_ui(|ui| ui.global::<Shell>().set_toast(SharedString::new()));
                }
            },
        );
    }

    /// A "done" message for a change to the vault: held back when the save failed, so the error stays visible.
    pub(crate) fn toast_saved(&mut self, text: &str) {
        if self.open_vault().is_some_and(|ov| ov.save_failed) {
            return;
        }
        self.toast(text, false);
    }

    pub(crate) fn set_busy(&self, text: &str) {
        self.with_ui(|ui| ui.global::<Shell>().set_busy_text(text.into()));
    }

    /// Shows a message dialog.
    pub(crate) fn notice(&mut self, heading: &str, body: &str, is_error: bool) {
        self.prompt = Some(Prompt::Info);
        self.with_ui(|ui| {
            let n = ui.global::<Notice>();
            n.set_heading(heading.into());
            n.set_body(body.into());
            n.set_is_error(is_error);
            n.set_open(true);
        });
    }

    /// Shows a yes/no dialog.
    pub(crate) fn ask(
        &mut self,
        prompt: Prompt,
        heading: &str,
        body: &str,
        accept: &str,
        alternate: &str,
        dangerous: bool,
    ) {
        self.prompt = Some(prompt);
        self.with_ui(|ui| {
            let c = ui.global::<Confirm>();
            c.set_heading(heading.into());
            c.set_body(body.into());
            c.set_accept_label(accept.into());
            c.set_alternate_label(alternate.into());
            c.set_dangerous(dangerous);
            c.set_input_label(SharedString::new());
            c.set_input(SharedString::new());
            c.set_open(true);
        });
    }

    /// Shows a dialog that asks for a line of text.
    pub(crate) fn ask_for_text(
        &mut self,
        prompt: Prompt,
        heading: &str,
        body: &str,
        accept: &str,
        label: &str,
        text: &str,
    ) {
        self.ask(prompt, heading, body, accept, "", false);
        self.with_ui(|ui| {
            let c = ui.global::<Confirm>();
            c.set_input(text.into());
            c.set_input_label(label.into());
        });
    }

    pub(crate) fn close_confirm(&mut self) {
        self.with_ui(|ui| ui.global::<Confirm>().set_open(false));
    }

    pub(crate) fn open_vault(&self) -> Option<&OpenVault> {
        match &self.state {
            State::Open(ov) => Some(ov),
            _ => None,
        }
    }

    pub(crate) fn open_vault_mut(&mut self) -> Option<&mut OpenVault> {
        match &mut self.state {
            State::Open(ov) => Some(ov),
            _ => None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// The wall-clock time of the latest input.
    pub(crate) fn touch_activity(&self) {
        self.activity.set(self.now());
    }

    // ---- the once-a-second tick ----------------------------------------------------------------------

    /// Starts the one-second timer (only while a vault is open).
    pub(crate) fn start_tick(&mut self) {
        let me = self.me.clone();
        self.tick_timer
            .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                if let Some(app) = me.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    app.tick(Instant::now());
                }
            });
    }

    pub(crate) fn stop_tick(&mut self) {
        self.tick_timer.stop();
    }

    /// Clipboard expiry, idle locking, and the one-time-code countdown.
    pub fn tick(&mut self, now: Instant) {
        // A clock that was set back must not keep the vault open until it has caught up again.
        if self.now() < self.activity.get() {
            self.touch_activity();
        }
        // Idle locking first: after the computer slept, the wall clock has moved on even if the
        // monotonic one has not, and locking also takes the clipboard back.
        if let Some(limit) = self.settings.auto_lock_seconds()
            && self.is_open()
            && self.now() - self.activity.get() >= i64::from(limit)
        {
            let minutes = limit / 60;
            self.lock(Some(&format!(
                "Locked after {minutes} minute{} without activity.",
                if minutes == 1 { "" } else { "s" }
            )));
            return;
        }
        if self.clip.tick(now) == crate::clipboard::Cleared::Wiped {
            self.toast("Clipboard cleared.", false);
        }
        self.refresh_totp();
    }

    /// Whether minimising should hide the window to the tray.
    #[must_use]
    pub fn settings_minimize_to_tray(&self) -> bool {
        self.settings.tray_icon && self.settings.minimize_to_tray
    }

    /// Whether to start with the window hidden in the tray.
    #[must_use]
    pub fn settings_start_minimized(&self) -> bool {
        self.settings.tray_icon && self.settings.start_minimized
    }

    /// The tray's "Password generator" item.
    pub fn show_generator_from_tray(&mut self) {
        self.open_generator(false);
    }

    /// The window was minimised (or hidden to the tray).
    pub fn on_minimized(&mut self) {
        if self.is_open() && self.settings.lock_on_minimize {
            self.lock(None);
        }
    }

    /// Escape, when nothing on screen has a use for it: lock the vault and get the window out of sight, to
    /// the tray if "minimise to tray" is on and to the taskbar otherwise. On the form for a new vault it goes
    /// back instead. Does nothing while a dialog is open or work is running.
    pub fn on_escape(&mut self) {
        if self.jobs.is_waiting() || self.dialog_open() {
            return;
        }
        if self.with_ui_value(|ui| Some(ui.global::<Shell>().get_screen())) == Some(Screen::Create)
        {
            self.cancel_create();
            return;
        }
        // Changes that cannot be saved must not be thrown away unseen: locking asks first.
        if self.is_open() && !self.save_vault() {
            self.lock_checked();
            return;
        }
        if self.settings_minimize_to_tray() {
            if let Some(hide) = &self.hooks.hide_window {
                hide();
            }
        } else if let Some(minimize) = &self.hooks.minimize_window {
            // Minimised first, and locking must not resize a window on its way out: some desktops would
            // then bring it back in another place.
            minimize();
            self.window.set_leaving(true);
        }
        self.lock(None);
        self.window.set_leaving(false);
    }

    fn dialog_open(&self) -> bool {
        let mut open = false;
        self.with_ui(|ui| {
            open = ui.global::<Editor>().get_open()
                || ui.global::<Generator>().get_open()
                || ui.global::<Prefs>().get_open()
                || ui.global::<ChangeMaster>().get_open()
                || ui.global::<Picker>().get_open()
                || ui.global::<Confirm>().get_open()
                || ui.global::<Notice>().get_open()
                || ui.global::<GroupPicker>().get_open();
        });
        open
    }

    /// The user asked to close the window.
    pub fn on_close_requested(&mut self) -> Closing {
        if self.settings.tray_icon && self.settings.close_to_tray {
            self.on_minimized();
            if let Some(hide) = &self.hooks.hide_window {
                hide();
            }
            return Closing::Hide;
        }
        self.request_quit()
    }

    /// The user wants to end the program. If that would lose something, asks first.
    pub fn request_quit(&mut self) -> Closing {
        // The vault is being re-encrypted; that takes a moment and is not something to cut short.
        if matches!(self.state, State::Working) {
            return Closing::Stay;
        }
        let saved = !self.is_open() || self.save_vault();
        let editing = self.editor_changed();
        if saved && !editing {
            self.shutdown();
            return Closing::Quit;
        }
        // Saving may have asked its own question (the file was changed by something else).
        if !matches!(self.prompt, Some(Prompt::ExternalChange)) {
            let (heading, body) = if saved {
                (
                    "Quit without saving this entry?",
                    "You are still editing an entry. What you typed is lost if you quit now.",
                )
            } else {
                (
                    "Quit without saving?",
                    "The vault could not be written to its file. If you quit now, your latest changes are lost.",
                )
            };
            self.ask(Prompt::Quit, heading, body, "Quit and discard", "", true);
        }
        Closing::Stay
    }

    /// Cleans up before the program exits: takes the clipboard back and drops the vault.
    pub fn shutdown(&mut self) {
        let _ = self.clip.take_back();
        self.state = State::Closed;
        self.remember_window();
    }
}

/// The vault window's size from the last run. Sizes no window can have (an edited file) are ignored.
fn remembered_window(settings: &Settings) -> crate::window::Memory {
    let usable = |n: u32| (200..=20_000).contains(&n);
    #[allow(clippy::cast_precision_loss)] // at most 20,000
    let size = (usable(settings.window_width) && usable(settings.window_height)).then_some(
        crate::window::Size {
            width: settings.window_width as f32,
            height: settings.window_height as f32,
        },
    );
    crate::window::Memory::restored(size, settings.window_maximized)
}

/// Connects every interface callback to the controller. Call once after [`App::new`].
pub fn install(app: &Rc<RefCell<App>>, ui: &AppWindow) {
    macro_rules! on {
        ($g:ty, $reg:ident, |$a:ident $(, $p:ident)*| $body:expr) => {{
            let app = Rc::clone(app);
            ui.global::<$g>().$reg(move |$($p),*| {
                if let Ok(mut $a) = app.try_borrow_mut() {
                    $body
                }
            });
        }};
    }

    // Unlock / welcome
    on!(Shell, on_escape_pressed, |a| a.on_escape());
    on!(Gate, on_unlock, |a, pw| a.unlock(&pw));
    on!(Gate, on_pick_recent, |a, path| a.pick_recent(&path));
    on!(Gate, on_forget_recent, |a, path| a.forget_recent(&path));
    on!(Gate, on_choose_keyfile, |a| a.pick_gate_keyfile());
    on!(Gate, on_clear_keyfile, |a| a.clear_gate_keyfile());
    on!(Gate, on_open_other, |a| a.pick_vault_file());
    on!(Gate, on_create_new, |a| a.start_create(false));
    on!(Gate, on_import_keepass, |a| a.start_create(true));

    // Create / import
    on!(Create, on_name_edited, |a, t| a.create_name_edited(&t));
    on!(Create, on_password_edited, |a, t| a
        .create_password_edited(&t));
    on!(Create, on_browse_location, |a| a.pick_create_location());
    on!(Create, on_choose_preset, |a, i| a.choose_preset(i));
    on!(Create, on_generate_keyfile, |a| a
        .pick_generated_keyfile(gate::KeyfileFor::Create));
    on!(Create, on_choose_keyfile, |a| a.pick_create_keyfile());
    on!(Create, on_clear_keyfile, |a| a.clear_create_keyfile());
    on!(Create, on_choose_source, |a| a.pick_import_source());
    on!(Create, on_choose_source_keyfile, |a| a
        .pick_import_keyfile());
    on!(Create, on_clear_source_keyfile, |a| a
        .clear_import_keyfile());
    on!(Create, on_choose_format, |a, format| a
        .choose_import_format(format));
    on!(Create, on_choose_csv, |a| a.pick_import_csv());
    on!(Create, on_csv_choose, |a, column, field| a
        .choose_csv_field(column, field));
    on!(Create, on_submit, |a, pw, confirm, src| a
        .submit_create(&pw, &confirm, &src));
    on!(Create, on_cancel, |a| a.cancel_create());

    // Picker and prompts
    on!(Picker, on_go_up, |a| a.picker_up());
    on!(Picker, on_enter, |a, name| a.picker_enter(&name));
    on!(Picker, on_choose, |a, name| a.picker_choose(&name));
    on!(Picker, on_go_home, |a| a.picker_home());
    on!(Picker, on_confirm, |a| a.picker_confirm());
    on!(Picker, on_cancel, |a| a.picker_cancel());
    on!(Confirm, on_accepted, |a| a.prompt_accepted());
    on!(Confirm, on_alternate, |a| a.prompt_alternate());
    on!(Confirm, on_cancelled, |a| a.prompt_cancelled());
    on!(Notice, on_closed, |a| a.notice_closed());
    on!(GroupPicker, on_picked, |a, i| a
        .move_to_group(usize::try_from(i).unwrap_or(usize::MAX)));
    on!(GroupPicker, on_cancelled, |a| a.cancel_move());

    // The open vault
    on!(VaultUi, on_query_edited, |a, q| a.set_query(&q));
    on!(VaultUi, on_nav_picked, |a, id| a.pick_nav(&id));
    on!(VaultUi, on_view_picked, |a, v| a.pick_view(v));
    on!(VaultUi, on_sidebar_toggled, |a, open| a
        .remember_sidebar(open));
    on!(VaultUi, on_density_picked, |a, i| a.pick_density(i));
    on!(VaultUi, on_sort_by, |a, k| a.sort_by(&k));
    on!(VaultUi, on_toggle_column, |a, k| a.toggle_column(&k));
    on!(VaultUi, on_reset_columns, |a| a.reset_columns());
    on!(VaultUi, on_resize_column, |a, k, w| a.resize_column(&k, w));
    on!(VaultUi, on_reset_widths, |a| a.reset_widths());
    on!(VaultUi, on_row_clicked, |a, id, ctrl, shift| a
        .row_clicked(&id, ctrl, shift));
    on!(VaultUi, on_row_activated, |a, id| a.copy(&id, "password"));
    on!(VaultUi, on_move_selection, |a, d| a.move_selection(d));
    on!(VaultUi, on_toggle_checked, |a, id| a.toggle_checked(&id));
    on!(VaultUi, on_copy, |a, id, what| a.copy(&id, &what));
    on!(VaultUi, on_toggle_reveal, |a| a.toggle_reveal());
    on!(VaultUi, on_toggle_favourite, |a, id| a
        .toggle_favourite(&id));
    on!(VaultUi, on_new_entry, |a| a.new_entry());
    on!(VaultUi, on_edit_entry, |a, id| a.edit_entry(&id));
    on!(VaultUi, on_duplicate_entry, |a, id| a.duplicate_entry(&id));
    on!(VaultUi, on_delete_entries, |a| a.delete_selected());
    on!(VaultUi, on_restore_entries, |a| a.restore_selected());
    on!(VaultUi, on_purge_entries, |a| a.purge_selected());
    on!(VaultUi, on_empty_bin, |a| a.empty_bin());
    on!(VaultUi, on_move_selected, |a| a.start_move());
    on!(VaultUi, on_add_group, |a| a.add_group());
    on!(VaultUi, on_add_group_in, |a, id| a.add_group_in(&id));
    on!(VaultUi, on_rename_group, |a, id| a.rename_group(&id));
    on!(VaultUi, on_delete_group, |a, id| a.delete_group(&id));
    on!(VaultUi, on_save_now, |a| a.save_now());
    on!(VaultUi, on_select_all, |a| a.select_all());
    on!(VaultUi, on_jump, |a, to_end| a.jump_selection(to_end));
    on!(VaultUi, on_search_accepted, |a| a.search_accepted());
    on!(VaultUi, on_search_everywhere, |a| a.search_everywhere());
    on!(VaultUi, on_open_url, |a, id| a.copy(&id, "url"));
    on!(VaultUi, on_lock, |a| a.lock_checked());
    on!(VaultUi, on_open_settings, |a| a.open_settings());
    on!(VaultUi, on_open_generator, |a| a.open_generator(false));
    on!(VaultUi, on_clear_selection, |a| a.clear_selection());

    // Editor and generator
    on!(Editor, on_title_edited, |a, t| a.editor_title_edited(&t));
    on!(Editor, on_password_edited, |a, t| a
        .editor_password_edited(&t));
    on!(Editor, on_totp_edited, |a, t| a.editor_totp_edited(&t));
    on!(Editor, on_generate, |a| a.open_generator(true));
    on!(Editor, on_add_custom, |a| a.add_custom());
    on!(Editor, on_remove_custom, |a, i| a.remove_custom(i));
    on!(Editor, on_custom_edited, |a, i, n, v| a
        .edit_custom(i, &n, &v));
    on!(Editor, on_custom_protected, |a, i, p| a
        .protect_custom(i, p));
    on!(Editor, on_save, |a| a.save_editor());
    on!(Editor, on_cancel, |a| a.cancel_editor());
    on!(Generator, on_changed, |a| a.generate());
    on!(Generator, on_regenerate, |a| a.generate());
    on!(Generator, on_copy, |a| a.copy_generated());
    on!(Generator, on_use_password, |a| a.use_generated());
    on!(Generator, on_close, |a| a.close_generator());

    // Settings
    on!(Prefs, on_changed, |a| a.prefs_changed());
    on!(Prefs, on_change_master, |a| a.open_change_master());
    on!(Prefs, on_close, |a| a.close_settings());
    on!(ChangeMaster, on_password_edited, |a, t| a
        .change_master_edited(&t));
    on!(ChangeMaster, on_choose_keyfile, |a| a.pick_change_keyfile());
    on!(ChangeMaster, on_clear_keyfile, |a| a.clear_change_keyfile());
    on!(ChangeMaster, on_generate_keyfile, |a| a
        .pick_generated_keyfile(gate::KeyfileFor::Change));
    on!(ChangeMaster, on_submit, |a, cur, new, conf| a
        .submit_change_master(&cur, &new, &conf));
    on!(ChangeMaster, on_close, |a| a.close_change_master());
}

/// A path as a person would write it. Windows gives some paths a `\\?\` prefix that its own programs
/// never show (`\\?\C:\Users\Alex` is `C:\Users\Alex`, `\\?\UNC\host\share` is `\\host\share`).
pub(crate) fn plain_path(path: &std::path::Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// The folder a vault is in, written the short way ("~" for the home folder).
pub(crate) fn short_folder(path: &std::path::Path) -> String {
    let path = plain_path(path);
    let Some(folder) = path.parent() else {
        return String::new();
    };
    match dirs::home_dir().and_then(|home| folder.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => folder.display().to_string(),
    }
}

/// The line under a vault's name: where it is and when it was last opened.
pub(crate) fn recent_detail(
    path: &std::path::Path,
    last_opened: Timestamp,
    now: Timestamp,
) -> String {
    format!(
        "{} · opened {}",
        short_folder(path),
        timefmt::ago(last_opened, now)
    )
}

pub(crate) fn nav_item(l: &crate::browse::NavLine) -> NavItem {
    NavItem {
        id: l.id.as_str().into(),
        label: l.label.as_str().into(),
        count: l.count,
        kind: l.kind,
        depth: l.depth,
        icon: l.icon.into(),
    }
}

pub(crate) fn choice(c: &crate::browse::GroupChoice) -> Choice {
    Choice {
        id: c.id.to_string().into(),
        label: c.label.as_str().into(),
        path: c.path.as_str().into(),
        depth: c.depth,
    }
}

pub(crate) fn picker_item(i: &crate::picker::Item) -> PickerItem {
    PickerItem {
        name: i.name.as_str().into(),
        kind: i.kind,
        detail: i.detail.as_str().into(),
    }
}

pub(crate) fn recent_item(name: &str, path: &std::path::Path, detail: String) -> RecentVault {
    RecentVault {
        name: name.into(),
        path: path.display().to_string().into(),
        detail: detail.into(),
    }
}
