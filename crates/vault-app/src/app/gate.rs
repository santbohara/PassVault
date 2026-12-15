//! Before a vault is open: the welcome and unlock screens, creating and importing, key files, and the
//! built-in file picker that all of those use.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use slint::ComponentHandle as _;
use vault_core::{Credentials, Session, Vault};
use vault_import::{KdbxKey, import_kdbx};
use vault_store::{Options, VaultFile};
use vault_ui::{Create, Gate, Picker, Preset, Screen};
use zeroize::Zeroizing;

use super::{App, Outcome, Prompt, picker_item, recent_detail, recent_item, screen};
use crate::picker::{Browser, Show};
use crate::{strength, timefmt};

/// Key files are small; anything bigger is almost certainly the wrong file.
const MAX_KEYFILE: u64 = 64 << 20;
/// KeePass databases above this are refused before reading (the importer has its own, lower limits).
const MAX_SOURCE: u64 = 512 << 20;

/// A key file's contents, and the name shown for it.
pub(crate) struct KeyFile {
    pub(crate) bytes: Zeroizing<Vec<u8>>,
    pub(crate) label: String,
}

impl Clone for KeyFile {
    fn clone(&self) -> Self {
        Self {
            bytes: Zeroizing::new(self.bytes.to_vec()),
            label: self.label.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct GateState {
    pub(crate) path: Option<PathBuf>,
    pub(crate) keyfile: Option<KeyFile>,
}

pub(crate) struct CreateForm {
    pub(crate) importing: bool,
    pub(crate) location: Option<PathBuf>,
    pub(crate) keyfile: Option<KeyFile>,
    pub(crate) preset: usize,
    pub(crate) source: Option<PathBuf>,
    pub(crate) source_keyfile: Option<KeyFile>,
    pub(crate) rating: i32,
    /// Passwords held while the user decides whether a weak one is acceptable.
    pub(crate) pending: Option<(Zeroizing<String>, Zeroizing<String>)>,
}

impl Default for CreateForm {
    fn default() -> Self {
        Self {
            importing: false,
            location: None,
            keyfile: None,
            preset: 1,
            source: None,
            source_keyfile: None,
            rating: -1,
            pending: None,
        }
    }
}

/// Which key file is being generated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyfileFor {
    Create,
    Change,
}

/// What the open picker is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerFor {
    OpenVault,
    GateKeyfile,
    CreateLocation,
    CreateKeyfile,
    GenerateKeyfile(KeyfileFor),
    ImportSource,
    ImportKeyfile,
    ChangeKeyfile,
}

impl PickerFor {
    const fn saves(self) -> bool {
        matches!(self, Self::CreateLocation | Self::GenerateKeyfile(_))
    }
}

pub(crate) struct PickerSession {
    pub(crate) browser: Browser,
    pub(crate) purpose: PickerFor,
}

/// A message for the user for a failure while opening or saving a vault file.
pub(crate) fn store_error(error: &vault_store::Error) -> String {
    use vault_store::Error as E;
    match error {
        E::Locked => {
            "This vault is already open in another PassVault window or process.".to_owned()
        }
        E::Exists => "A file with that name already exists there.".to_owned(),
        E::Missing => {
            "The vault file is no longer there. It may have been moved or deleted.".to_owned()
        }
        E::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
            "The vault file is no longer there. It may have been moved or deleted.".to_owned()
        }
        E::NotAFile => "That is not a regular file.".to_owned(),
        E::TooLarge => "That file is too large to be a vault.".to_owned(),
        E::ExternalChange => "The vault file was changed by another program.".to_owned(),
        E::Core(vault_core::Error::Authentication) => {
            "Wrong password or key file, or the file is damaged.".to_owned()
        }
        E::Core(vault_core::Error::BadMagic) => "That file is not a PassVault vault.".to_owned(),
        E::Core(vault_core::Error::UnsupportedVersion(_)) => {
            "That vault was made by a newer version of PassVault. Update PassVault to open it."
                .to_owned()
        }
        other => other.to_string(),
    }
}

/// The file is gone (the store reports that either as `Missing` or as a not-found I/O error).
fn is_missing(error: &vault_store::Error) -> bool {
    match error {
        vault_store::Error::Missing => true,
        vault_store::Error::Io { source, .. } => source.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

pub(crate) fn read_keyfile(path: &Path) -> Result<KeyFile, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read that file: {e}"))?;
    if !meta.is_file() {
        return Err("That is not a file.".to_owned());
    }
    if meta.len() > MAX_KEYFILE {
        return Err("That file is too large to be a key file.".to_owned());
    }
    let bytes = fs::read(path).map_err(|e| format!("Cannot read that file: {e}"))?;
    if bytes.is_empty() {
        return Err("That file is empty, so it cannot be a key file.".to_owned());
    }
    let label = path.file_name().map_or_else(
        || "key file".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    Ok(KeyFile {
        bytes: Zeroizing::new(bytes),
        label,
    })
}

/// Writes 32 random bytes to a new file that only the owner can read, and returns them.
fn write_new_keyfile(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    let bytes = vault_core::credentials::generate_keyfile().map_err(|e| e.to_string())?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("Cannot create the key file: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Cannot write the key file: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("Cannot write the key file: {e}"))?;
    Ok(bytes)
}

fn unique_file(folder: &Path, stem: &str) -> PathBuf {
    let first = folder.join(format!("{stem}.pvault"));
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    (2..1000)
        .map(|n| folder.join(format!("{stem} {n}.pvault")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap_or(first)
}

impl App {
    // ---- welcome and unlock --------------------------------------------------------------------------

    /// Shows the unlock screen for the remembered vault, or the welcome screen if there is none.
    pub(crate) fn show_gate(&mut self, message: Option<&str>) {
        if self.gate.path.as_ref().is_none_or(|p| !p.is_file()) {
            self.gate.path = self
                .settings
                .recents
                .iter()
                .find(|r| r.path.is_file())
                .map(|r| r.path.clone());
            self.gate.keyfile = None;
        }
        let now = self.now();
        let recents: Vec<_> = self
            .settings
            .recents
            .iter()
            .map(|r| recent_item(&r.name, &r.path, recent_detail(&r.path, r.last_opened, now)))
            .collect();
        let chosen = self.gate.path.as_ref().map(|p| {
            let recent = self.settings.recents.iter().find(|r| &r.path == p);
            let name = recent.map_or_else(
                || {
                    p.file_stem()
                        .map_or_else(|| "Vault".to_owned(), |s| s.to_string_lossy().into_owned())
                },
                |r| r.name.clone(),
            );
            let detail = recent_detail(p, recent.map_or(now, |r| r.last_opened), now);
            (name, detail, p.display().to_string())
        });
        let key_label = self
            .gate
            .keyfile
            .as_ref()
            .map_or_else(|| "None".to_owned(), |k| k.label.clone());
        let has_vault = chosen.is_some();
        let message = message.unwrap_or("").to_owned();
        self.with_ui(|ui| {
            let g = ui.global::<Gate>();
            g.set_recents(slint::ModelRc::new(slint::VecModel::from(recents)));
            let (name, detail, path) = chosen.unwrap_or_default();
            g.set_vault_name(name.into());
            g.set_vault_detail(detail.into());
            g.set_vault_path(path.into());
            g.set_keyfile_label(key_label.into());
            g.set_error(message.into());
            g.set_kdf_note(
                "Unlocking takes a moment on purpose: it makes guessing passwords slow.".into(),
            );
            screen(
                ui,
                if has_vault {
                    Screen::Unlock
                } else {
                    Screen::Welcome
                },
            );
        });
    }

    pub(crate) fn pick_recent(&mut self, path: &str) {
        self.gate.path = Some(PathBuf::from(path));
        self.gate.keyfile = None;
        self.show_gate(None);
    }

    pub(crate) fn forget_recent(&mut self, path: &str) {
        self.settings.forget(Path::new(path));
        self.save_settings();
        if self.gate.path.as_deref() == Some(Path::new(path)) {
            self.gate.path = None;
        }
        self.show_gate(None);
    }

    pub(crate) fn clear_gate_keyfile(&mut self) {
        self.gate.keyfile = None;
        self.with_ui(|ui| ui.global::<Gate>().set_keyfile_label("None".into()));
    }

    pub(crate) fn unlock(&mut self, password: &str) {
        let Some(path) = self.gate.path.clone() else {
            return;
        };
        if password.is_empty() && self.gate.keyfile.is_none() {
            self.with_ui(|ui| {
                ui.global::<Gate>()
                    .set_error("Type your master password.".into());
            });
            return;
        }
        self.with_ui(|ui| ui.global::<Gate>().set_error("".into()));
        let keyfile = self.gate.keyfile.as_ref().map(|k| k.bytes.clone());
        let password = Zeroizing::new(password.to_owned());
        self.run_job("Unlocking…", move || {
            let credentials = Credentials::new(&password, keyfile.as_ref().map(|k| k.as_slice()));
            let result = VaultFile::open_session(&path, &credentials, Options::default());
            Outcome::Unlocked {
                path,
                keyfile,
                result,
            }
        });
    }

    pub(crate) fn finish_unlock(
        &mut self,
        path: PathBuf,
        keyfile: Option<Zeroizing<Vec<u8>>>,
        result: Result<(VaultFile, vault_core::Session), vault_store::Error>,
    ) {
        match result {
            Ok((file, session)) => {
                self.gate.keyfile = None;
                self.enter_vault(file, session, keyfile, false);
            }
            Err(error) => {
                if is_missing(&error) {
                    self.settings.forget(&path);
                    self.save_settings();
                }
                let text = store_error(&error);
                let hint = if keyfile.is_some()
                    || !matches!(
                        error,
                        vault_store::Error::Core(vault_core::Error::Authentication)
                    ) {
                    text
                } else {
                    format!("{text} If this vault uses a key file, choose it first.")
                };
                self.with_ui(|ui| ui.global::<Gate>().set_error(hint.into()));
            }
        }
    }

    // ---- creating and importing ---------------------------------------------------------------------

    pub(crate) fn start_create(&mut self, importing: bool) {
        self.create = CreateForm {
            importing,
            ..CreateForm::default()
        };
        let folder = self
            .last_folder
            .clone()
            .filter(|p| p.is_dir())
            .or_else(dirs::document_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let name = "Personal";
        self.create.location = Some(unique_file(&folder, name));
        let location = self
            .create
            .location
            .as_ref()
            .map_or_default(|p| p.display().to_string());
        self.with_ui(|ui| {
            let c = ui.global::<Create>();
            c.set_importing(importing);
            c.set_name(name.into());
            c.set_location(location.into());
            c.set_keyfile_label("None".into());
            c.set_rating(-1);
            c.set_rating_text("".into());
            c.set_hint(strength::advice(-1).into());
            c.set_error("".into());
            c.set_source_label("No file chosen".into());
            c.set_source_keyfile_label("None".into());
            screen(ui, Screen::Create);
        });
        self.refresh_presets();
        if self.kdf_time.is_none() {
            let params = self.kdf[0];
            self.run_job("", move || {
                let started = Instant::now();
                if let Ok(vault) = Vault::new("benchmark", 0) {
                    let _ = Session::create(vault, &Credentials::new("benchmark", None), params);
                }
                Outcome::Benchmark(started.elapsed())
            });
        }
    }

    pub(crate) fn finish_benchmark(&mut self, time: std::time::Duration) {
        self.kdf_time = Some(time);
        self.refresh_presets();
    }

    /// Fills in the three encryption choices, with a time estimate once it has been measured.
    pub(crate) fn refresh_presets(&self) {
        let names = ["Balanced", "Strong", "Maximum"];
        let base = self.kdf[0];
        let presets: Vec<Preset> = self
            .kdf
            .iter()
            .zip(names)
            .map(|(p, name)| {
                let cost = |k: &vault_core::kdf::KdfParams| {
                    f64::from(k.mem_kib()) * f64::from(k.iterations())
                };
                let time = self.kdf_time.map_or_else(
                    || "measuring…".to_owned(),
                    |t| {
                        format!(
                            "about {:.1} s",
                            (t.as_secs_f64() * cost(p) / cost(&base)).max(0.1)
                        )
                    },
                );
                Preset {
                    name: name.into(),
                    memory: format!("{} MiB", p.mem_kib() / 1024).into(),
                    time: time.into(),
                }
            })
            .collect();
        let chosen = i32::try_from(self.create.preset).unwrap_or(1);
        self.with_ui(|ui| {
            let c = ui.global::<Create>();
            c.set_presets(slint::ModelRc::new(slint::VecModel::from(presets)));
            c.set_preset(chosen);
        });
    }

    pub(crate) fn choose_preset(&mut self, index: i32) {
        self.create.preset = usize::try_from(index).unwrap_or(1).min(2);
        self.refresh_presets();
    }

    pub(crate) fn create_password_edited(&mut self, text: &str) {
        let name = self.with_ui_value(|ui| ui.global::<Create>().get_name().to_string());
        let rating = strength::rate(text, &[name.as_str()]);
        self.create.rating = rating;
        self.with_ui(|ui| {
            let c = ui.global::<Create>();
            c.set_rating(rating);
            c.set_rating_text(strength::label(rating).into());
            c.set_hint(strength::advice(rating).into());
        });
    }

    pub(crate) fn with_ui_value<T: Default>(&self, f: impl FnOnce(&vault_ui::AppWindow) -> T) -> T {
        self.ui.upgrade().map_or_default(|ui| f(&ui))
    }

    pub(crate) fn cancel_create(&mut self) {
        self.create = CreateForm::default();
        self.show_gate(None);
    }

    fn create_error(&self, text: &str) {
        self.with_ui(|ui| ui.global::<Create>().set_error(text.into()));
    }

    pub(crate) fn clear_create_keyfile(&mut self) {
        self.create.keyfile = None;
        self.with_ui(|ui| ui.global::<Create>().set_keyfile_label("None".into()));
    }

    pub(crate) fn submit_create(
        &mut self,
        password: &str,
        confirmation: &str,
        source_password: &str,
    ) {
        let name = self.with_ui_value(|ui| ui.global::<Create>().get_name().trim().to_owned());
        self.create_error("");
        if name.is_empty() {
            return self.create_error("Give the vault a name.");
        }
        if self.create.location.is_none() {
            return self.create_error("Choose where to save the vault.");
        }
        if self.create.importing {
            if self.create.source.is_none() {
                return self.create_error("Choose the KeePass file to import.");
            }
            if source_password.is_empty() && self.create.source_keyfile.is_none() {
                return self.create_error("Enter the KeePass password, or choose its key file.");
            }
        }
        if password.is_empty() && self.create.keyfile.is_none() {
            return self.create_error("Choose a master password for the new vault.");
        }
        if password != confirmation {
            return self.create_error("The two master passwords are different.");
        }
        let weak = !password.is_empty()
            && self.create.keyfile.is_none()
            && strength::rate(password, &[name.as_str()]) <= 1;
        if weak && !matches!(self.prompt, Some(Prompt::WeakMaster)) {
            self.create.pending = Some((
                Zeroizing::new(password.to_owned()),
                Zeroizing::new(source_password.to_owned()),
            ));
            self.ask(
                Prompt::WeakMaster,
                "This master password is easy to guess",
                "Anyone who gets a copy of your vault file can try guesses offline, as fast as their computer allows. A passphrase of four or more unrelated words is much safer.",
                "Use it anyway",
                "",
                true,
            );
            return;
        }
        self.begin_create(
            &name,
            Zeroizing::new(password.to_owned()),
            Zeroizing::new(source_password.to_owned()),
        );
    }

    pub(crate) fn begin_create(
        &mut self,
        name: &str,
        password: Zeroizing<String>,
        source_password: Zeroizing<String>,
    ) {
        let (Some(path), params) = (
            self.create.location.clone(),
            self.kdf[self.create.preset.min(2)],
        ) else {
            return;
        };
        let keyfile = self.create.keyfile.as_ref().map(|k| k.bytes.clone());
        let source = self.create.source.clone().filter(|_| self.create.importing);
        let source_keyfile = self.create.source_keyfile.as_ref().map(|k| k.bytes.clone());
        let name = name.to_owned();
        let now = self.now();
        let busy = if source.is_some() {
            "Importing and encrypting…"
        } else {
            "Creating your vault…"
        };
        self.run_job(busy, move || {
            let result = build_vault(
                &name,
                &path,
                &password,
                keyfile.as_ref(),
                params,
                now,
                source.as_deref(),
                &source_password,
                source_keyfile.as_ref(),
            );
            Outcome::Created {
                path,
                keyfile,
                result,
            }
        });
    }

    pub(crate) fn finish_create(
        &mut self,
        _path: PathBuf,
        keyfile: Option<Zeroizing<Vec<u8>>>,
        result: Result<(VaultFile, Session, Option<String>), String>,
    ) {
        match result {
            Ok((file, session, report)) => {
                self.create = CreateForm::default();
                let in_bin = session
                    .vault()
                    .entries()
                    .iter()
                    .any(vault_core::Entry::is_deleted);
                let days = session.vault().settings().recycle_bin_retention_days;
                self.enter_vault(file, session, keyfile, true);
                if let Some(mut report) = report {
                    if in_bin && days > 0 {
                        report.push_str(&format!(
                            "\n\nThe Recycle bin keeps entries for {days} days after they were deleted. Entries KeePass deleted longer ago than that are removed the next time you unlock. Change this in Settings."
                        ));
                    }
                    self.notice("Import finished", &report, false);
                }
            }
            Err(message) => self.create_error(&message),
        }
    }

    // ---- the built-in file picker --------------------------------------------------------------------

    fn start_folder(&self) -> PathBuf {
        self.last_folder
            .clone()
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.settings
                    .recents
                    .first()
                    .and_then(|r| r.path.parent().map(Path::to_path_buf))
            })
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn open_picker(&mut self, purpose: PickerFor) {
        let show = match purpose {
            PickerFor::OpenVault | PickerFor::CreateLocation => Show::Vaults,
            PickerFor::ImportSource => Show::KeePass,
            _ => Show::Anything,
        };
        let browser = Browser::new(&self.start_folder(), show);
        let (heading, confirm, default_name) = match purpose {
            PickerFor::OpenVault => ("Open a vault", "Open", String::new()),
            PickerFor::GateKeyfile | PickerFor::CreateKeyfile | PickerFor::ChangeKeyfile => {
                ("Choose a key file", "Use this file", String::new())
            }
            PickerFor::ImportSource => ("Choose the KeePass database", "Choose", String::new()),
            PickerFor::ImportKeyfile => (
                "Choose the KeePass key file",
                "Use this file",
                String::new(),
            ),
            PickerFor::CreateLocation => (
                "Choose where to save the vault",
                "Save here",
                self.create
                    .location
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or_default(|n| n.to_string_lossy().into_owned()),
            ),
            PickerFor::GenerateKeyfile(_) => (
                "Save the new key file",
                "Create key file",
                "passvault.key".to_owned(),
            ),
        };
        let hint = if purpose.saves() {
            "Keep key files on a different device than the vault, such as a USB stick.".to_owned()
        } else {
            show.hint().to_owned()
        };
        self.picker = Some(PickerSession { browser, purpose });
        self.with_ui(|ui| {
            let p = ui.global::<Picker>();
            p.set_heading(heading.into());
            p.set_mode(i32::from(purpose.saves()));
            p.set_confirm_label(confirm.into());
            p.set_file_name(default_name.into());
            p.set_hint(hint.into());
            p.set_error("".into());
            p.set_open(true);
        });
        self.fill_picker();
    }

    fn fill_picker(&self) {
        let Some(session) = &self.picker else { return };
        let items: Vec<_> = session.browser.items().iter().map(picker_item).collect();
        let label = session.browser.label();
        self.with_ui(|ui| {
            let p = ui.global::<Picker>();
            p.set_items(slint::ModelRc::new(slint::VecModel::from(items)));
            p.set_folder(label.into());
        });
    }

    fn picker_error(&self, text: &str) {
        self.with_ui(|ui| ui.global::<Picker>().set_error(text.into()));
    }

    pub(crate) fn picker_up(&mut self) {
        if let Some(s) = &mut self.picker {
            s.browser.up();
        }
        self.picker_error("");
        self.fill_picker();
    }

    pub(crate) fn picker_home(&mut self) {
        if let Some(s) = &mut self.picker {
            s.browser.go_home();
        }
        self.picker_error("");
        self.fill_picker();
    }

    pub(crate) fn picker_enter(&mut self, name: &str) {
        let result = self
            .picker
            .as_mut()
            .map_or(Ok(()), |s| s.browser.enter(name));
        match result {
            Ok(()) => self.picker_error(""),
            Err(e) => self.picker_error(&e),
        }
        self.fill_picker();
    }

    pub(crate) fn picker_choose(&mut self, name: &str) {
        self.with_ui(|ui| ui.global::<Picker>().set_file_name(name.into()));
        self.picker_error("");
    }

    pub(crate) fn picker_cancel(&mut self) {
        self.picker = None;
        self.with_ui(|ui| ui.global::<Picker>().set_open(false));
    }

    pub(crate) fn picker_confirm(&mut self) {
        let name = self.with_ui_value(|ui| ui.global::<Picker>().get_file_name().to_string());
        let Some(session) = &self.picker else { return };
        let purpose = session.purpose;
        let extension = if matches!(purpose, PickerFor::GenerateKeyfile(_)) {
            "key"
        } else {
            "pvault"
        };
        let chosen = if purpose.saves() {
            session.browser.new_file(&name, extension)
        } else {
            session.browser.existing(&name)
        };
        match chosen {
            Err(message) => self.picker_error(&message),
            Ok(path) => {
                self.last_folder = path.parent().map(Path::to_path_buf);
                self.picker_cancel();
                self.picked(purpose, &path);
            }
        }
    }

    fn picked(&mut self, purpose: PickerFor, path: &Path) {
        match purpose {
            PickerFor::OpenVault => {
                self.gate.path = Some(path.to_path_buf());
                self.gate.keyfile = None;
                self.show_gate(None);
            }
            PickerFor::GateKeyfile => match read_keyfile(path) {
                Ok(k) => {
                    let label = k.label.clone();
                    self.gate.keyfile = Some(k);
                    self.with_ui(|ui| ui.global::<Gate>().set_keyfile_label(label.into()));
                }
                Err(e) => self.with_ui(|ui| ui.global::<Gate>().set_error(e.into())),
            },
            PickerFor::CreateLocation => {
                self.create.location = Some(path.to_path_buf());
                let shown = path.display().to_string();
                self.with_ui(|ui| ui.global::<Create>().set_location(shown.into()));
            }
            PickerFor::CreateKeyfile => match read_keyfile(path) {
                Ok(k) => {
                    let label = k.label.clone();
                    self.create.keyfile = Some(k);
                    self.with_ui(|ui| ui.global::<Create>().set_keyfile_label(label.into()));
                }
                Err(e) => self.create_error(&e),
            },
            PickerFor::ImportSource => {
                let ok = fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_SOURCE);
                if ok {
                    self.create.source = Some(path.to_path_buf());
                    let label = path
                        .file_name()
                        .map_or_default(|n| n.to_string_lossy().into_owned());
                    self.with_ui(|ui| ui.global::<Create>().set_source_label(label.into()));
                } else {
                    self.create_error("That file cannot be imported (it is missing or too large).");
                }
            }
            PickerFor::ImportKeyfile => match read_keyfile(path) {
                Ok(k) => {
                    let label = k.label.clone();
                    self.create.source_keyfile = Some(k);
                    self.with_ui(|ui| ui.global::<Create>().set_source_keyfile_label(label.into()));
                }
                Err(e) => self.create_error(&e),
            },
            PickerFor::ChangeKeyfile => self.picked_change_keyfile(read_keyfile(path)),
            PickerFor::GenerateKeyfile(target) => match write_new_keyfile(path) {
                Ok(bytes) => {
                    let label = path
                        .file_name()
                        .map_or_default(|n| n.to_string_lossy().into_owned());
                    let key = KeyFile { bytes, label };
                    match target {
                        KeyfileFor::Create => {
                            let shown = key.label.clone();
                            self.create.keyfile = Some(key);
                            self.with_ui(|ui| {
                                ui.global::<Create>().set_keyfile_label(shown.into());
                            });
                        }
                        KeyfileFor::Change => self.picked_change_keyfile(Ok(key)),
                    }
                    self.toast("Key file saved. Keep a copy somewhere safe: without it, the vault cannot be opened.", false);
                }
                Err(e) => match target {
                    KeyfileFor::Create => self.create_error(&e),
                    KeyfileFor::Change => {
                        self.with_ui(|ui| {
                            ui.global::<vault_ui::ChangeMaster>().set_error(e.into());
                        });
                    }
                },
            },
        }
    }

    pub(crate) fn pick_vault_file(&mut self) {
        self.open_picker(PickerFor::OpenVault);
    }
    pub(crate) fn pick_gate_keyfile(&mut self) {
        self.open_picker(PickerFor::GateKeyfile);
    }
    pub(crate) fn pick_create_location(&mut self) {
        self.open_picker(PickerFor::CreateLocation);
    }
    pub(crate) fn pick_create_keyfile(&mut self) {
        self.open_picker(PickerFor::CreateKeyfile);
    }
    pub(crate) fn pick_import_source(&mut self) {
        self.open_picker(PickerFor::ImportSource);
    }
    pub(crate) fn pick_import_keyfile(&mut self) {
        self.open_picker(PickerFor::ImportKeyfile);
    }
    pub(crate) fn pick_change_keyfile(&mut self) {
        self.open_picker(PickerFor::ChangeKeyfile);
    }
    pub(crate) fn pick_generated_keyfile(&mut self, target: KeyfileFor) {
        self.open_picker(PickerFor::GenerateKeyfile(target));
    }
}

/// Builds and writes a new vault (empty, or converted from a KeePass database). Runs on a worker thread.
#[allow(clippy::too_many_arguments)] // one call site; a struct would only rename the arguments
fn build_vault(
    name: &str,
    path: &Path,
    password: &str,
    keyfile: Option<&Zeroizing<Vec<u8>>>,
    params: vault_core::kdf::KdfParams,
    now: vault_core::Timestamp,
    source: Option<&Path>,
    source_password: &str,
    source_keyfile: Option<&Zeroizing<Vec<u8>>>,
) -> Result<(VaultFile, Session, Option<String>), String> {
    let (mut vault, report) = if let Some(source) = source {
        let bytes = fs::read(source).map_err(|e| format!("Cannot read the KeePass file: {e}"))?;
        let key = KdbxKey {
            password: (!source_password.is_empty()).then_some(source_password),
            keyfile: source_keyfile.map(|k| k.as_slice()),
        };
        let imported = import_kdbx(&bytes, &key, now).map_err(|e| e.to_string())?;
        (imported.vault, Some(imported.report.to_string()))
    } else {
        (Vault::new(name, now).map_err(|e| e.to_string())?, None)
    };
    vault.set_name(name, now).map_err(|e| e.to_string())?;
    let credentials = Credentials::new(password, keyfile.map(|k| k.as_slice()));
    let mut session = Session::create(vault, &credentials, params).map_err(|e| e.to_string())?;
    let file = VaultFile::create_session(path, &mut session, Options::default())
        .map_err(|e| store_error(&e))?;
    Ok((file, session, report))
}

#[allow(dead_code)]
fn _unused(_: i64) -> String {
    timefmt::iso_date(0)
}
