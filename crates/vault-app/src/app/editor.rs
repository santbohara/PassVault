//! The entry editor and the password generator.

use std::hash::{Hash as _, Hasher as _};
use std::time::{Duration, Instant};

use slint::ComponentHandle as _;
use slint::{Model as _, ModelRc, SharedString, VecModel};
use vault_core::generator::{PassphraseSpec, PasswordSpec, generate_passphrase, generate_password};
use vault_core::totp::base32_encode;
use vault_core::{CustomField, EntryId, Fields, Secret, Totp};
use vault_ui::{CustomRow, Editor, Generator};

use super::vault_view::core_message;
use super::{App, Prompt, choice};
use crate::browse::{self, GroupChoice, Nav};
use crate::{strength, timefmt};

/// What is being edited.
pub(crate) struct EditorSession {
    /// The entry, or `None` for a new one.
    entry: Option<EntryId>,
    /// The one-time-password settings the entry had, kept if the text is left alone.
    original_totp: Option<(String, Totp)>,
    groups: Vec<GroupChoice>,
    /// The colour that was derived from the title when it was last set automatically.
    auto_color: i32,
    /// What the form held when it opened, to tell whether anything was typed. Only a hash is kept, so there
    /// is no second copy of the secrets.
    opened_as: u64,
}

/// Turns the text in the one-time-code box into settings: empty is none, `otpauth://` is a link, anything
/// else is a base32 secret.
fn parse_totp(text: &str) -> Result<Option<Totp>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let parsed = if text.starts_with("otpauth://") {
        Totp::from_uri(text)
    } else {
        Totp::from_base32(text)
    };
    parsed
        .map(Some)
        .map_err(|_| "The one-time-code secret is not valid. Paste the secret key or the otpauth:// link from the service.".to_owned())
}

/// How a stored one-time-code is shown for editing: the plain secret when it uses the usual settings,
/// the full link when it does not (so nothing is lost on save).
fn totp_text(totp: &Totp) -> String {
    if totp == &Totp::new(totp.secret.expose().to_vec()).unwrap_or_else(|_| totp.clone()) {
        base32_encode(totp.secret.expose())
    } else {
        totp.to_uri().expose().to_owned()
    }
}

fn split_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text
        .split([',', ';'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if !tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

impl App {
    // ---- opening and closing -------------------------------------------------------------------------------

    pub(crate) fn new_entry(&mut self) {
        if !self.is_open() || self.editor.is_some() {
            return;
        }
        let Some(ov) = self.open_vault() else { return };
        let groups = browse::group_choices(ov.session.vault());
        let group_index = match &ov.nav {
            Nav::Group(g) => groups.iter().position(|c| c.id == *g).unwrap_or(0),
            _ => 0,
        };
        let color = i32::from(browse::default_color(""));
        self.begin_edit(None, groups, group_index);
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_is_new(true);
            e.set_heading("New entry".into());
            e.set_subheading("Nothing is saved until you press Save.".into());
            e.set_initial(browse::initial("").into());
            e.set_color(color);
            e.set_open(true);
        });
        self.note_opened();
    }

    pub(crate) fn edit_entry(&mut self, id: &str) {
        if self.editor.is_some() {
            return;
        }
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        let Some(ov) = self.open_vault() else { return };
        let vault = ov.session.vault();
        let Some(entry) = vault.entry(id) else { return };
        if entry.is_deleted() {
            return self.toast(
                "Restore this entry from the Recycle bin before editing it.",
                false,
            );
        }
        let groups = browse::group_choices(vault);
        let group_index = groups.iter().position(|c| c.id == entry.group).unwrap_or(0);
        let fields = entry.fields.clone();
        let color = i32::from(
            entry
                .color
                .unwrap_or_else(|| browse::default_color(&fields.title)),
        );
        let subheading = fields.title.clone();
        let totp = fields.totp.as_ref().map(|t| (totp_text(t), t.clone()));
        let initial = browse::initial(&fields.title);
        self.begin_edit(Some(id), groups, group_index);
        if let Some(session) = &mut self.editor {
            session.original_totp.clone_from(&totp);
        }
        let custom: Vec<CustomRow> = fields
            .custom
            .iter()
            .map(|c| CustomRow {
                name: c.name.as_str().into(),
                value: c.value.expose().into(),
                protected: c.protected,
            })
            .collect();
        self.custom.set_vec(custom);
        let has_expiry = fields.expires_at.is_some();
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_is_new(false);
            e.set_heading("Edit entry".into());
            e.set_subheading(subheading.into());
            e.set_title(fields.title.as_str().into());
            e.set_initial(initial.into());
            e.set_username(fields.username.as_str().into());
            e.set_password(fields.password.expose().into());
            e.set_url(fields.url.as_str().into());
            e.set_notes(fields.notes.as_str().into());
            e.set_totp(totp.as_ref().map_or_default(|(t, _)| t.as_str()).into());
            e.set_tags_text(fields.tags.join(", ").into());
            e.set_has_expiry(has_expiry);
            e.set_expires(fields.expires_at.map_or_default(timefmt::iso_date).into());
            e.set_color(color);
            e.set_open(true);
        });
        self.editor_password_edited(fields.password.expose());
        if let Some((text, _)) = &totp {
            self.editor_totp_edited(text);
        }
        self.note_opened();
    }

    /// Remembers what the form holds now as "nothing changed yet".
    fn note_opened(&mut self) {
        let now = self.form_hash();
        if let Some(session) = &mut self.editor {
            session.opened_as = now;
        }
    }

    /// Everything on the form, as one number.
    fn form_hash(&self) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            for text in [
                e.get_title(),
                e.get_username(),
                e.get_password(),
                e.get_url(),
                e.get_notes(),
                e.get_totp(),
                e.get_tags_text(),
                e.get_expires(),
            ] {
                text.as_str().hash(&mut hasher);
            }
            (e.get_has_expiry(), e.get_color(), e.get_group()).hash(&mut hasher);
        });
        for row in self.custom.iter() {
            (row.name.as_str(), row.value.as_str(), row.protected).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Whether the editor is open and something in it was changed.
    pub(crate) fn editor_changed(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|session| session.opened_as != self.form_hash())
    }

    /// Resets every field and records what is being edited.
    fn begin_edit(&mut self, entry: Option<EntryId>, groups: Vec<GroupChoice>, group_index: usize) {
        let items: Vec<_> = groups.iter().map(choice).collect();
        let group_index = i32::try_from(group_index).unwrap_or(0);
        let auto_color = i32::from(browse::default_color(""));
        self.editor = Some(EditorSession {
            entry,
            original_totp: None,
            groups,
            auto_color,
            opened_as: 0,
        });
        self.custom.set_vec(Vec::new());
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_title("".into());
            e.set_username("".into());
            e.set_password("".into());
            e.set_url("".into());
            e.set_notes("".into());
            e.set_totp("".into());
            e.set_totp_preview("".into());
            e.set_tags_text("".into());
            e.set_expires("".into());
            e.set_has_expiry(false);
            e.set_color(0);
            e.set_error("".into());
            e.set_rating(-1);
            e.set_rating_text("".into());
            e.set_password_visible(false);
            e.set_groups(ModelRc::new(VecModel::from(items)));
            e.set_group(group_index);
        });
    }

    pub(crate) fn close_editor(&mut self) {
        self.editor = None;
        self.custom.set_vec(Vec::new());
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_open(false);
            // Do not leave secrets sitting in the interface after the dialog is gone.
            e.set_password("".into());
            e.set_notes("".into());
            e.set_totp("".into());
            e.set_totp_preview("".into());
            e.set_password_visible(false);
        });
    }

    /// Cancel, Escape or a click outside: asks first if something was typed.
    pub(crate) fn cancel_editor(&mut self) {
        if !self.editor_changed() {
            return self.close_editor();
        }
        self.ask(
            Prompt::DiscardEdit,
            "Discard your changes?",
            "What you typed in this entry has not been saved.",
            "Discard",
            "",
            true,
        );
    }

    // ---- live feedback while typing ------------------------------------------------------------------------

    pub(crate) fn editor_title_edited(&mut self, text: &str) {
        let Some(session) = &mut self.editor else {
            return;
        };
        let current = self
            .ui
            .upgrade()
            .map_or(0, |ui| ui.global::<Editor>().get_color());
        // Keep following the title for as long as the user has not picked a colour themselves.
        let follow = current == session.auto_color;
        session.auto_color = i32::from(browse::default_color(text));
        let new_color = session.auto_color;
        let initial = browse::initial(text);
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_initial(initial.into());
            if follow {
                e.set_color(new_color);
            }
        });
    }

    pub(crate) fn editor_password_edited(&mut self, text: &str) {
        let context = self.with_ui_value(|ui| {
            let e = ui.global::<Editor>();
            vec![e.get_title().to_string(), e.get_username().to_string()]
        });
        let context: Vec<&str> = context.iter().map(String::as_str).collect();
        let rating = strength::rate(text, &context);
        let label = if rating >= 0 {
            strength::label(rating)
        } else {
            ""
        };
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_rating(rating);
            e.set_rating_text(label.into());
        });
    }

    pub(crate) fn editor_totp_edited(&mut self, text: &str) {
        let preview = match parse_totp(text) {
            Ok(Some(totp)) => {
                let code = totp.code_at(u64::try_from(self.now()).unwrap_or(0));
                format!("{} {}", &code[..code.len() / 2], &code[code.len() / 2..])
            }
            _ => String::new(),
        };
        self.with_ui(|ui| ui.global::<Editor>().set_totp_preview(preview.into()));
    }

    pub(crate) fn add_custom(&mut self) {
        self.custom.push(CustomRow {
            name: SharedString::new(),
            value: SharedString::new(),
            protected: false,
        });
    }

    pub(crate) fn remove_custom(&mut self, index: i32) {
        if let Ok(i) = usize::try_from(index)
            && i < self.custom.row_count()
        {
            self.custom.remove(i);
        }
    }

    pub(crate) fn edit_custom(&mut self, index: i32, name: &str, value: &str) {
        if let Ok(i) = usize::try_from(index)
            && let Some(mut row) = self.custom.row_data(i)
        {
            row.name = name.into();
            row.value = value.into();
            self.custom.set_row_data(i, row);
        }
    }

    pub(crate) fn protect_custom(&mut self, index: i32, protected: bool) {
        if let Ok(i) = usize::try_from(index)
            && let Some(mut row) = self.custom.row_data(i)
        {
            row.protected = protected;
            self.custom.set_row_data(i, row);
        }
    }

    // ---- saving --------------------------------------------------------------------------------------------

    fn editor_error(&self, text: &str) {
        self.with_ui(|ui| ui.global::<Editor>().set_error(text.into()));
    }

    pub(crate) fn save_editor(&mut self) {
        let Some(session) = &self.editor else { return };
        let (entry, groups) = (session.entry, session.groups.clone());
        let original_totp = session.original_totp.clone();
        let form = self.with_ui_value(|ui| {
            let e = ui.global::<Editor>();
            (
                e.get_title().trim().to_owned(),
                e.get_username().to_string(),
                e.get_password().to_string(),
                e.get_url().trim().to_owned(),
                e.get_notes().to_string(),
                e.get_totp().to_string(),
                e.get_tags_text().to_string(),
                e.get_has_expiry(),
                e.get_expires().to_string(),
                e.get_color(),
                e.get_group(),
            )
        });
        let (
            title,
            username,
            password,
            url,
            notes,
            totp_text_now,
            tags_text,
            has_expiry,
            expires,
            color,
            group,
        ) = form;
        if title.is_empty() {
            return self.editor_error("Give the entry a title.");
        }
        let totp = match &original_totp {
            Some((original_text, original)) if original_text == totp_text_now.trim() => {
                Some(original.clone())
            }
            _ => match parse_totp(&totp_text_now) {
                Ok(t) => t,
                Err(e) => return self.editor_error(&e),
            },
        };
        let expires_at = if has_expiry {
            match timefmt::parse_date_end_of_day(&expires) {
                Ok(t) => Some(t),
                Err(e) => return self.editor_error(&e),
            }
        } else {
            None
        };
        let Some(target) = usize::try_from(group)
            .ok()
            .and_then(|i| groups.get(i))
            .map(|g| g.id)
        else {
            return self.editor_error("Choose a group.");
        };
        if self
            .custom
            .iter()
            .any(|r| r.name.trim().is_empty() && !r.value.is_empty())
        {
            return self.editor_error("Give every custom field a name, or remove it.");
        }
        let custom: Vec<CustomField> = self
            .custom
            .iter()
            .filter(|r| !r.name.trim().is_empty())
            .map(|r| CustomField {
                name: r.name.trim().to_owned(),
                value: Secret::new(r.value.to_string()),
                protected: r.protected,
            })
            .collect();
        let fields = Fields {
            title: title.clone(),
            username,
            password: Secret::new(password),
            url,
            notes,
            tags: split_tags(&tags_text),
            custom,
            totp,
            expires_at,
        };
        // A colour equal to the title's automatic one means "automatic".
        let colour = (color != i32::from(browse::default_color(&title)))
            .then(|| u8::try_from(color).unwrap_or(0));
        let now = self.now();
        let result = {
            let Some(ov) = self.open_vault_mut() else {
                return;
            };
            let vault = ov.session.vault_mut();
            match entry {
                None => vault
                    .add_entry(target, fields, now)
                    .and_then(|id| vault.set_color(id, colour, now).map(|()| id)),
                Some(id) => (|| {
                    let moved = vault.entry(id).is_some_and(|e| e.group != target);
                    vault.update_entry(id, now, |f| *f = fields)?;
                    vault.set_color(id, colour, now)?;
                    if moved {
                        vault.move_entry(id, target, now)?;
                    }
                    Ok(id)
                })(),
            }
        };
        match result {
            Err(e) => self.editor_error(&core_message(&e)),
            Ok(id) => {
                self.close_editor();
                self.save_vault();
                self.refresh_all();
                // Make sure the saved entry can be seen, even if a filter or search would hide it.
                if self
                    .open_vault()
                    .is_some_and(|ov| !ov.position.contains_key(&id))
                {
                    if let Some(ov) = self.open_vault_mut() {
                        ov.nav = Nav::All;
                        ov.query.clear();
                    }
                    self.with_ui(|ui| {
                        ui.global::<vault_ui::VaultUi>()
                            .set_query(SharedString::new());
                    });
                    self.refresh_all();
                }
                self.select_only(id);
                self.recheck_strength(id);
                self.toast_saved(if entry.is_some() {
                    "Entry saved."
                } else {
                    "Entry added."
                });
            }
        }
    }

    // ---- the generator -------------------------------------------------------------------------------------

    pub(crate) fn open_generator(&mut self, for_editor: bool) {
        self.with_ui(|ui| {
            let g = ui.global::<Generator>();
            g.set_for_editor(for_editor);
            g.set_open(true);
        });
        self.generate();
    }

    pub(crate) fn generate(&mut self) {
        let params = self.with_ui_value(|ui| {
            let g = ui.global::<Generator>();
            (
                g.get_mode(),
                usize::try_from(g.get_length()).unwrap_or(20),
                (
                    g.get_lowercase(),
                    g.get_uppercase(),
                    g.get_digits(),
                    g.get_symbols(),
                    g.get_exclude_ambiguous(),
                ),
                usize::try_from(g.get_words()).unwrap_or(5),
                (g.get_capitalize(), g.get_append_number()),
            )
        });
        let (mode, length, (lower, upper, digits, symbols, ambiguous), words, (capitalize, number)) =
            params;
        let made = if mode == 0 {
            let spec = PasswordSpec {
                length,
                lowercase: lower,
                uppercase: upper,
                digits,
                symbols,
                exclude_ambiguous: ambiguous,
                ..PasswordSpec::default()
            };
            spec.entropy_bits()
                .and_then(|bits| generate_password(&spec).map(|s| (s, bits)))
        } else {
            let spec = PassphraseSpec {
                words,
                separator: "-".to_owned(),
                capitalize,
                append_number: number,
            };
            spec.entropy_bits()
                .and_then(|bits| generate_passphrase(&spec).map(|s| (s, bits)))
        };
        match made {
            Ok((secret, bits)) => {
                let (rating, text) = strength::from_bits(bits);
                self.with_ui(|ui| {
                    let g = ui.global::<Generator>();
                    g.set_result(secret.expose().into());
                    g.set_rating(rating);
                    g.set_rating_text(text.into());
                    g.set_note("".into());
                });
            }
            Err(e) => {
                let note = match e {
                    vault_core::Error::Generator(what) => format!("Cannot generate: {what}."),
                    other => other.to_string(),
                };
                self.with_ui(|ui| {
                    let g = ui.global::<Generator>();
                    g.set_result("".into());
                    g.set_rating(-1);
                    g.set_rating_text("".into());
                    g.set_note(note.into());
                });
            }
        }
    }

    pub(crate) fn copy_generated(&mut self) {
        let result = self.with_ui_value(|ui| ui.global::<Generator>().get_result().to_string());
        if result.is_empty() {
            return;
        }
        let after = self
            .settings
            .clipboard_clear_seconds()
            .map(|s| Duration::from_secs(u64::from(s)));
        match self.clip.copy_secret(&result, Instant::now(), after) {
            Ok(()) => {
                let tail = self
                    .settings
                    .clipboard_clear_seconds()
                    .map_or_else(String::new, |s| format!(" It will be cleared in {s} s."));
                self.toast(&format!("Password copied.{tail}"), false);
            }
            Err(e) => self.toast(&format!("Could not use the clipboard: {e}"), true),
        }
    }

    pub(crate) fn use_generated(&mut self) {
        let result = self.with_ui_value(|ui| ui.global::<Generator>().get_result().to_string());
        if result.is_empty() {
            return;
        }
        self.with_ui(|ui| {
            let e = ui.global::<Editor>();
            e.set_password(result.as_str().into());
            e.set_password_visible(true);
        });
        self.editor_password_edited(&result);
        self.close_generator();
    }

    pub(crate) fn close_generator(&mut self) {
        self.with_ui(|ui| {
            let g = ui.global::<Generator>();
            g.set_open(false);
            g.set_result("".into());
        });
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn totp_text_parsing() {
        assert!(parse_totp("").unwrap().is_none());
        assert!(parse_totp("   ").unwrap().is_none());
        let plain = parse_totp("JBSW Y3DP EHPK 3PXP").unwrap().unwrap();
        assert_eq!(plain.period, 30);
        let link = parse_totp("otpauth://totp/Example:alex?secret=JBSWY3DPEHPK3PXP&issuer=Example&digits=8&period=60&algorithm=SHA256").unwrap().unwrap();
        assert_eq!((link.digits, link.period), (8, 60));
        assert!(parse_totp("not base32 !!!").is_err());
        assert!(parse_totp("otpauth://garbage").is_err());
    }

    #[test]
    fn stored_codes_round_trip_through_their_text() {
        let plain = Totp::from_base32("JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(parse_totp(&totp_text(&plain)).unwrap().unwrap(), plain);
        let custom = parse_totp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=8&period=60")
            .unwrap()
            .unwrap();
        let text = totp_text(&custom);
        assert!(
            text.starts_with("otpauth://"),
            "non-default settings keep the full link"
        );
        assert_eq!(parse_totp(&text).unwrap().unwrap(), custom);
    }

    #[test]
    fn tags_are_trimmed_and_deduplicated() {
        assert_eq!(
            split_tags(" work, 2FA ;work,, Work ,x"),
            ["work", "2FA", "x"]
        );
        assert!(split_tags("").is_empty());
    }
}
