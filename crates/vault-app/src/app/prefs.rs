//! The settings dialog and changing the master password.

use std::mem;

use slint::ComponentHandle as _;
use slint::{ModelRc, VecModel};
use vault_core::{Credentials, Session, Settings as VaultSettings};
use vault_ui::{ChangeMaster, Prefs};
use zeroize::Zeroizing;

use super::gate::{KeyFile, store_error};
use super::{App, OpenVault, Outcome, State};
use crate::settings::{AUTO_LOCK_LABELS, BIN_DAYS, BIN_LABELS, CLIPBOARD_LABELS, ThemeMode};
use crate::strength;

fn strings(labels: &[&str]) -> ModelRc<slint::SharedString> {
    ModelRc::new(VecModel::from(
        labels
            .iter()
            .map(|s| slint::SharedString::from(*s))
            .collect::<Vec<_>>(),
    ))
}

impl App {
    pub(crate) fn open_settings(&mut self) {
        let bin_days = self
            .open_vault()
            .map(|ov| ov.session.vault().settings().recycle_bin_retention_days);
        let s = self.settings.clone();
        let at_login = self.autostart.is_enabled();
        // A portable copy may sit on a USB stick; an entry pointing there would be wrong most days.
        let autostart_available = self.autostart.is_supported() && !self.paths.portable;
        let note = self.paths.note();
        let path = self.paths.settings_file.display().to_string();
        self.with_ui(|ui| {
            let p = ui.global::<Prefs>();
            p.set_theme(s.theme.index());
            p.set_light_style(i32::try_from(s.light_style).unwrap_or(0));
            p.set_dark_style(i32::try_from(s.dark_style).unwrap_or(0));
            p.set_accent(i32::try_from(s.accent).unwrap_or(0));
            p.set_auto_lock_index(i32::try_from(s.auto_lock).unwrap_or(2));
            p.set_clipboard_index(i32::try_from(s.clipboard_clear).unwrap_or(1));
            p.set_lock_on_minimize(s.lock_on_minimize);
            p.set_tray_icon(s.tray_icon);
            p.set_minimize_to_tray(s.minimize_to_tray);
            p.set_close_to_tray(s.close_to_tray);
            p.set_start_minimized(s.start_minimized);
            p.set_start_at_login(at_login);
            p.set_autostart_available(autostart_available);
            p.set_auto_lock_options(strings(&AUTO_LOCK_LABELS));
            p.set_clipboard_options(strings(&CLIPBOARD_LABELS));
            p.set_bin_days_options(strings(&BIN_LABELS));
            p.set_vault_open(bin_days.is_some());
            if let Some(days) = bin_days {
                let index = BIN_DAYS.iter().position(|d| *d == days).unwrap_or(1);
                p.set_bin_days_index(i32::try_from(index).unwrap_or(1));
            }
            p.set_portable_note(note.into());
            p.set_settings_path(path.into());
            p.set_version(env!("CARGO_PKG_VERSION").into());
            p.set_open(true);
        });
    }

    pub(crate) fn close_settings(&mut self) {
        self.with_ui(|ui| ui.global::<Prefs>().set_open(false));
    }

    /// Adds or removes the start-at-sign-in entry if the switch no longer matches the computer. If the
    /// change fails, the switch goes back to what is really there and the user is told why.
    fn apply_autostart(&mut self, wanted: bool) {
        if self.paths.portable
            || !self.autostart.is_supported()
            || wanted == self.autostart.is_enabled()
        {
            return;
        }
        if let Err(message) = self.autostart.set(wanted) {
            let actual = self.autostart.is_enabled();
            self.with_ui(|ui| ui.global::<Prefs>().set_start_at_login(actual));
            self.toast(&message, true);
        }
    }

    /// The user changed something in the settings dialog: apply and store everything.
    pub(crate) fn prefs_changed(&mut self) {
        let read = self.with_ui_value(|ui| {
            let p = ui.global::<Prefs>();
            Some((
                p.get_theme(),
                (p.get_light_style(), p.get_dark_style(), p.get_accent()),
                p.get_auto_lock_index(),
                p.get_clipboard_index(),
                p.get_lock_on_minimize(),
                p.get_tray_icon(),
                p.get_minimize_to_tray(),
                p.get_close_to_tray(),
                p.get_start_minimized(),
                p.get_bin_days_index(),
                p.get_start_at_login(),
            ))
        });
        let Some((
            theme,
            (light_style, dark_style, accent),
            auto_lock,
            clipboard,
            lock_min,
            tray,
            min_tray,
            close_tray,
            start_min,
            bin,
            at_login,
        )) = read
        else {
            return;
        };
        let s = &mut self.settings;
        s.theme = ThemeMode::from_index(theme);
        s.light_style = usize::try_from(light_style).unwrap_or(0).min(2);
        s.dark_style = usize::try_from(dark_style).unwrap_or(0).min(3);
        s.accent = usize::try_from(accent).unwrap_or(0).min(5);
        s.auto_lock = usize::try_from(auto_lock).unwrap_or(2);
        s.clipboard_clear = usize::try_from(clipboard).unwrap_or(1);
        s.lock_on_minimize = lock_min;
        s.tray_icon = tray;
        // Without a tray icon these would hide the window with no way to bring it back.
        s.minimize_to_tray = tray && min_tray;
        s.close_to_tray = tray && close_tray;
        s.start_minimized = tray && start_min;
        self.apply_autostart(at_login);
        self.apply_theme();
        self.update_auto_lock_text();
        self.touch_activity();
        self.save_settings();
        let (mt, ct, sm) = (
            self.settings.minimize_to_tray,
            self.settings.close_to_tray,
            self.settings.start_minimized,
        );
        self.with_ui(|ui| {
            let p = ui.global::<Prefs>();
            p.set_minimize_to_tray(mt);
            p.set_close_to_tray(ct);
            p.set_start_minimized(sm);
        });
        // The recycle-bin setting belongs to the vault, not to the app.
        let days = usize::try_from(bin)
            .ok()
            .and_then(|i| BIN_DAYS.get(i))
            .copied();
        if let Some(days) = days {
            let now = self.now();
            let changed = self.open_vault_mut().and_then(|ov| {
                let current = *ov.session.vault().settings();
                (current.recycle_bin_retention_days != days).then(|| {
                    ov.session.vault_mut().set_settings(
                        VaultSettings {
                            recycle_bin_retention_days: days,
                            ..current
                        },
                        now,
                    )
                })
            });
            match changed {
                Some(Ok(())) => {
                    self.save_vault();
                }
                Some(Err(e)) => self.toast(&super::vault_view::core_message(&e), true),
                None => {}
            }
        }
    }

    // ---- changing the master password --------------------------------------------------------------------

    pub(crate) fn open_change_master(&mut self) {
        let Some(ov) = self.open_vault() else { return };
        self.change_key = ov.keyfile.as_ref().map(|k| KeyFile {
            bytes: k.clone(),
            label: "Current key file".to_owned(),
        });
        let label = if self.change_key.is_some() {
            "Current key file"
        } else {
            "None"
        };
        self.with_ui(|ui| {
            let c = ui.global::<ChangeMaster>();
            c.set_error("".into());
            c.set_rating(-1);
            c.set_rating_text("".into());
            c.set_keyfile_label(label.into());
            c.set_open(true);
        });
    }

    pub(crate) fn close_change_master(&mut self) {
        self.change_key = None;
        self.with_ui(|ui| ui.global::<ChangeMaster>().set_open(false));
    }

    pub(crate) fn change_master_edited(&mut self, text: &str) {
        let rating = strength::rate(text, &[]);
        self.with_ui(|ui| {
            let c = ui.global::<ChangeMaster>();
            c.set_rating(rating);
            c.set_rating_text(strength::label(rating).into());
        });
    }

    pub(crate) fn clear_change_keyfile(&mut self) {
        self.change_key = None;
        self.with_ui(|ui| ui.global::<ChangeMaster>().set_keyfile_label("None".into()));
    }

    pub(crate) fn picked_change_keyfile(&mut self, key: Result<KeyFile, String>) {
        match key {
            Ok(k) => {
                let label = k.label.clone();
                self.change_key = Some(k);
                self.with_ui(|ui| {
                    let c = ui.global::<ChangeMaster>();
                    c.set_keyfile_label(label.into());
                    c.set_error("".into());
                });
            }
            Err(e) => self.with_ui(|ui| ui.global::<ChangeMaster>().set_error(e.into())),
        }
    }

    pub(crate) fn submit_change_master(&mut self, current: &str, new: &str, confirmation: &str) {
        let error = |app: &Self, text: &str| {
            app.with_ui(|ui| ui.global::<ChangeMaster>().set_error(text.into()));
        };
        if new.is_empty() && self.change_key.is_none() {
            return error(self, "Choose a new master password, or a key file.");
        }
        if new != confirmation {
            return error(self, "The two new passwords are different.");
        }
        if current.is_empty() && self.open_vault().is_some_and(|ov| ov.keyfile.is_none()) {
            return error(self, "Type your current master password.");
        }
        error(self, "");
        let State::Open(ov) = mem::replace(&mut self.state, State::Working) else {
            return;
        };
        let current = Zeroizing::new(current.to_owned());
        let new = Zeroizing::new(new.to_owned());
        let new_key = self.change_key.as_ref().map(|k| k.bytes.clone());
        self.run_job("Re-encrypting your vault…", move || {
            change_master(ov, &current, &new, new_key)
        });
    }

    pub(crate) fn finish_master(
        &mut self,
        ov: Box<OpenVault>,
        keyfile: Option<Zeroizing<Vec<u8>>>,
        result: Result<(), String>,
    ) {
        self.state = State::Open(ov);
        self.touch_activity();
        match result {
            Ok(()) => {
                if let Some(ov) = self.open_vault_mut() {
                    ov.keyfile = keyfile;
                }
                self.close_change_master();
                self.with_ui(|ui| {
                    ui.global::<vault_ui::VaultUi>()
                        .set_status("Saved locally".into());
                });
                self.toast("Master password changed. Older copies and backups of the vault still use the old one.", false);
            }
            Err(message) => {
                self.with_ui(|ui| ui.global::<ChangeMaster>().set_error(message.into()));
            }
        }
    }
}

/// Runs on a worker thread: checks the current credentials against the file, switches to the new ones,
/// and saves.
fn change_master(
    mut ov: Box<OpenVault>,
    current: &str,
    new: &str,
    new_key: Option<Zeroizing<Vec<u8>>>,
) -> Outcome {
    let result = (|| {
        let bytes = std::fs::read(ov.file.path())
            .map_err(|e| format!("Cannot read the vault file: {e}"))?;
        let old = Credentials::new(current, ov.keyfile.as_ref().map(|k| k.as_slice()));
        Session::open(&bytes, &old)
            .map_err(|_| "The current master password is not right.".to_owned())?;
        let credentials = Credentials::new(new, new_key.as_ref().map(|k| k.as_slice()));
        let params = ov.session.kdf_params();
        ov.session
            .change_credentials(&credentials, params)
            .map_err(|e| e.to_string())?;
        ov.file.save_session(&mut ov.session).map(|_| ()).map_err(|e| {
            format!(
                "{} The new password will take effect the next time the vault is saved successfully.",
                store_error(&e)
            )
        })
    })();
    Outcome::MasterChanged {
        ov,
        keyfile: new_key,
        result,
    }
}
