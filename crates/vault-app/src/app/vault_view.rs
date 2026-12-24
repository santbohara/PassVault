//! While a vault is open: what the list and detail panel show, what clicks do, saving, and locking.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use slint::ComponentHandle as _;
use slint::{Model as _, ModelRc, SharedString, TimerMode, VecModel};
use vault_core::{Entry, EntryId, GroupId, Session, Timestamp};
use vault_store::{Options, VaultFile};
use vault_ui::{
    ChangeMaster, Confirm, CustomRow, DetailData, Editor, EntryRow, Generator, GroupPicker, Notice,
    Picker, Prefs, RowDensity, Screen, VaultUi, ViewMode,
};
use zeroize::Zeroizing;

use super::gate::{store_error, unique_file};
use super::{App, OpenVault, Prompt, State, choice, nav_item, plain_path};
use crate::browse::{self, GroupNames, Nav, Selection, Sort, SortKey};
use crate::settings::{
    DEFAULT_COLUMNS, Density, Settings, TABLE_COLUMNS, TITLE_COLUMN, WIDEST_COLUMN, auto_min_width,
    narrowest,
};
use crate::{strength, timefmt};

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 0 {
        return format!("No {many}");
    }
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What the table needs to know about one column.
fn column_info(
    settings: &Settings,
    key: &str,
    title: &str,
    weight: i32,
    sortable: bool,
    visible: bool,
) -> vault_ui::ColumnInfo {
    let int = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    let fixed = settings.column_width(key);
    vault_ui::ColumnInfo {
        key: key.into(),
        title: title.into(),
        sortable,
        visible,
        width: weight,
        fixed: int(fixed),
        min: int(if fixed > 0 {
            fixed
        } else {
            auto_min_width(key)
        }),
        narrowest: int(narrowest(key)),
        widest: int(WIDEST_COLUMN),
    }
}

/// Every optional column with whether it is shown.
fn columns_model(settings: &Settings) -> ModelRc<vault_ui::ColumnInfo> {
    ModelRc::new(VecModel::from(
        TABLE_COLUMNS
            .iter()
            .map(|(key, title, weight, sortable)| {
                column_info(
                    settings,
                    key,
                    title,
                    *weight,
                    *sortable,
                    settings.shows_column(key),
                )
            })
            .collect::<Vec<_>>(),
    ))
}

/// Gives the table its columns, the Title column, and the width it needs, all from the settings.
fn push_columns(v: &VaultUi<'_>, settings: &Settings) {
    v.set_columns(columns_model(settings));
    v.set_title_column(column_info(
        settings,
        TITLE_COLUMN,
        "Title",
        240,
        true,
        true,
    ));
    v.set_table_min_width(i32::try_from(settings.table_min_width()).unwrap_or(i32::MAX));
}

fn entry_row(r: &browse::Row, selected: bool, strength: i32) -> EntryRow {
    EntryRow {
        id: r.id.to_string().into(),
        title: r.title.as_str().into(),
        initial: r.initial.as_str().into(),
        username: r.username.as_str().into(),
        url: r.url.as_str().into(),
        group: r.group.as_str().into(),
        expires: r.expires.as_str().into(),
        expiry_level: r.expiry_level,
        modified: r.modified.as_str().into(),
        tags: r.tags.as_str().into(),
        created: r.created.as_str().into(),
        notes: r.notes.as_str().into(),
        attachments: r.attachments,
        has_totp: r.has_totp,
        favourite: r.favourite,
        color: r.color,
        selected,
        strength,
    }
}

/// `482913` as `482 913`.
fn spaced(code: &str) -> String {
    let half = code.len() / 2;
    format!("{} {}", &code[..half], &code[half..])
}

/// A row's place in the list as the interface counts, or -1 for none.
fn row_index(position: Option<usize>) -> i32 {
    position.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

impl OpenVault {
    /// The row the keyboard is on: the one selected last, or -1.
    fn cursor(&self) -> i32 {
        row_index(
            self.selection
                .ids()
                .last()
                .and_then(|id| self.position.get(id))
                .copied(),
        )
    }
}

impl App {
    // ---- opening ---------------------------------------------------------------------------------------

    pub(crate) fn enter_vault(
        &mut self,
        file: VaultFile,
        mut session: Session,
        keyfile: Option<Zeroizing<Vec<u8>>>,
        just_created: bool,
    ) {
        let now = self.now();
        self.settings
            .remember(file.path(), session.vault().name(), now);
        self.save_settings();
        // The store may know the file by another spelling of its path (on Windows it always does). The
        // unlock screen looks the vault up in the recent list, so it has to use the same one.
        self.gate.path = Some(file.path().to_path_buf());
        // A freshly imported vault is not purged: its old KeePass deletions were promised as restorable.
        let purged = if just_created {
            0
        } else {
            session.vault_mut().purge_expired_deleted(now)
        };
        let index = vault_core::search::SearchIndex::build(session.vault());
        let file_label = file
            .path()
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let name = session.vault().name().to_owned();
        self.state = State::Open(Box::new(OpenVault {
            file,
            session,
            keyfile,
            index,
            nav: Nav::All,
            sort: Sort::default(),
            query: String::new(),
            order: Vec::new(),
            selection: Selection::default(),
            revealed: false,
            strength: HashMap::new(),
            strength_todo: Vec::new(),
            position: HashMap::new(),
            shown_selected: Vec::new(),
            save_failed: false,
        }));
        if purged > 0 {
            self.save_vault();
        }
        self.touch_activity();
        self.start_tick();
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_name(name.into());
            v.set_file_label(file_label.into());
            v.set_query("".into());
        });
        self.show_saved(true);
        self.show_screen(Screen::Vault);
        self.update_auto_lock_text();
        self.refresh_all();
        self.start_strength();
        if let Some(hook) = &self.hooks.open_changed {
            hook(true);
        }
    }

    pub(crate) fn update_auto_lock_text(&self) {
        let text = match self.settings.auto_lock_seconds() {
            Some(s) if s < 3600 => format!("Auto-lock after {} min idle", s / 60),
            Some(s) => format!("Auto-lock after {} h idle", s / 3600),
            None => "Auto-lock off".to_owned(),
        };
        self.with_ui(|ui| ui.global::<VaultUi>().set_auto_lock_text(text.into()));
    }

    // ---- refreshing what is shown ----------------------------------------------------------------------

    pub(crate) fn refresh_all(&mut self) {
        self.refresh_nav();
        self.refresh_rows();
    }

    pub(crate) fn refresh_nav(&mut self) {
        let now = self.now();
        let Some(ov) = self.open_vault_mut() else {
            return;
        };
        let lines = browse::nav_lines(ov.session.vault(), now);
        // The group or tag being looked at may be gone (deleted, or its last entry was).
        if !lines.iter().any(|l| l.id == ov.nav.id()) {
            ov.nav = Nav::All;
        }
        let items: Vec<_> = lines.iter().map(nav_item).collect();
        let id = ov.nav.id();
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_nav(ModelRc::new(VecModel::from(items)));
            v.set_nav_id(id.into());
        });
    }

    pub(crate) fn refresh_rows(&mut self) {
        let now = self.now();
        let State::Open(ov) = &mut self.state else {
            return;
        };
        if !ov.index.is_current_for(ov.session.vault()) {
            ov.index = vault_core::search::SearchIndex::build(ov.session.vault());
        }
        let vault = ov.session.vault();
        let names = GroupNames::new(vault);
        let filter = ov.nav.filter(&ov.query, now);
        let mut ids = ov.index.query(&filter);
        let searching = !ov.query.trim().is_empty();
        if ov.sort.explicit || !searching {
            browse::sort_ids(vault, &mut ids, ov.sort, &names);
        }
        ov.position = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        ov.selection.keep_only(&ids);
        let rows: Vec<EntryRow> = ids
            .iter()
            .filter_map(|id| vault.entry(*id))
            .map(|e| {
                let st = ov.strength.get(&e.id).copied().unwrap_or(-1);
                entry_row(
                    &browse::row(e, &names, now),
                    ov.selection.contains(e.id),
                    st,
                )
            })
            .collect();
        ov.order = ids;
        ov.shown_selected = ov.selection.ids().to_vec();

        let live_total = vault.entries().iter().filter(|e| !e.is_deleted()).count();
        let n = rows.len();
        let title = ov.nav.title(vault);
        let count_text = if searching {
            let base = format!(
                "{} for “{}”",
                plural(n, "match", "matches"),
                ov.query.trim()
            );
            if n == 0 {
                base
            } else if ov.sort.explicit {
                format!("{base} · sorted by {}", ov.sort.key.label())
            } else {
                format!("{base} · best matches first")
            }
        } else if n == 0 {
            plural(n, "entry", "entries")
        } else {
            format!(
                "{} · sorted by {}{}",
                plural(n, "entry", "entries"),
                ov.sort.key.label(),
                if ov.sort.descending {
                    " (descending)"
                } else {
                    ""
                }
            )
        };
        let (empty_title, empty_hint) = empty_text(&ov.nav, searching);
        let in_bin = ov.nav.is_bin();
        let sort_key = ov.sort.key.key();
        let descending = ov.sort.descending;
        let selected = i32::try_from(ov.selection.len()).unwrap_or(i32::MAX);
        let cursor = ov.cursor();
        let search_hint = match &ov.nav {
            Nav::All => "Search all entries".to_owned(),
            Nav::Bin => "Search the Recycle bin".to_owned(),
            _ => format!("Search in {title}"),
        };
        // A search that finds nothing in one group can be tried again everywhere.
        let can_widen = searching && n == 0 && ov.nav != Nav::All;
        self.rows.set_vec(rows);
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_list_title(title.into());
            v.set_count_text(count_text.into());
            v.set_empty_title(empty_title.into());
            v.set_empty_hint(empty_hint.into());
            v.set_total(i32::try_from(live_total).unwrap_or(i32::MAX));
            v.set_in_bin(in_bin);
            v.set_sort_key(sort_key.into());
            push_columns(&v, &self.settings);
            v.set_sort_descending(descending);
            v.set_selected_count(selected);
            v.set_cursor(cursor);
            v.set_search_hint(search_hint.into());
            v.set_can_widen(can_widen);
        });
        self.refresh_detail();
    }

    /// After the selection changed: redraws only the rows whose highlight changed, then the detail panel.
    pub(crate) fn refresh_selection(&mut self) {
        let State::Open(ov) = &mut self.state else {
            return;
        };
        let now_selected = ov.selection.ids().to_vec();
        let changed: Vec<EntryId> = ov
            .shown_selected
            .iter()
            .filter(|id| !now_selected.contains(id))
            .chain(
                now_selected
                    .iter()
                    .filter(|id| !ov.shown_selected.contains(id)),
            )
            .copied()
            .collect();
        for id in changed {
            if let Some(&pos) = ov.position.get(&id)
                && let Some(mut row) = self.rows.row_data(pos)
            {
                row.selected = now_selected.contains(&id);
                self.rows.set_row_data(pos, row);
            }
        }
        let count = i32::try_from(now_selected.len()).unwrap_or(i32::MAX);
        ov.shown_selected = now_selected;
        ov.revealed = false;
        let cursor = ov.cursor();
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_selected_count(count);
            v.set_cursor(cursor);
        });
        self.refresh_detail();
    }

    pub(crate) fn refresh_detail(&mut self) {
        let now = self.now();
        let State::Open(ov) = &mut self.state else {
            return;
        };
        ov.revealed = false;
        let vault = ov.session.vault();
        let detail = ov
            .selection
            .single()
            .and_then(|id| vault.entry(id))
            .map(|e| detail_data(vault, e, now));
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_revealed_password(SharedString::new());
            v.set_has_detail(detail.is_some());
            v.set_detail(detail.unwrap_or_default());
        });
        self.refresh_totp();
    }

    /// The one-time code for the selected entry, and how long it has left.
    pub(crate) fn refresh_totp(&mut self) {
        let unix = u64::try_from(self.now()).unwrap_or(0);
        let shown = self.open_vault().and_then(|ov| {
            let e = ov.session.vault().entry(ov.selection.single()?)?;
            let totp = e.fields.totp.as_ref()?;
            Some((
                spaced(&totp.code_at(unix)),
                totp.seconds_remaining(unix),
                totp.period,
            ))
        });
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            match shown {
                Some((code, left, period)) => {
                    v.set_totp_code(code.into());
                    v.set_totp_seconds(i32::try_from(left).unwrap_or(0));
                    v.set_totp_period(i32::try_from(period).unwrap_or(30));
                }
                None => v.set_totp_code(SharedString::new()),
            }
        });
    }

    // ---- searching, filtering, sorting, selecting -------------------------------------------------------

    pub(crate) fn set_query(&mut self, text: &str) {
        self.touch_activity();
        if let Some(ov) = self.open_vault_mut() {
            text.clone_into(&mut ov.query);
        }
        self.refresh_rows();
    }

    pub(crate) fn pick_nav(&mut self, id: &str) {
        let Some(nav) = Nav::parse(id) else { return };
        if let Some(ov) = self.open_vault_mut() {
            ov.nav = nav;
            ov.selection.clear();
        }
        self.refresh_nav();
        self.refresh_rows();
    }

    pub(crate) fn pick_view(&mut self, view: ViewMode) {
        self.settings.table_view = view == ViewMode::Table;
        self.save_settings();
        self.with_ui(|ui| ui.global::<VaultUi>().set_view(view));
    }

    /// The handle in the header opened or closed the sidebar: remember it for the next start.
    pub(crate) fn remember_sidebar(&mut self, open: bool) {
        if self.settings.sidebar_open != open {
            self.settings.sidebar_open = open;
            self.save_settings();
        }
    }

    /// Chooses how tight the rows of the list and the table are, and remembers the choice.
    pub(crate) fn pick_density(&mut self, index: i32) {
        let density = Density::from_index(index);
        self.settings.density = density;
        self.save_settings();
        self.with_ui(|ui| ui.global::<RowDensity>().set_mode(density.index()));
    }

    /// Shows or hides a table column and remembers the choice.
    pub(crate) fn toggle_column(&mut self, key: &str) {
        self.settings.toggle_column(key);
        self.save_settings();
        self.with_ui(|ui| push_columns(&ui.global::<VaultUi>(), &self.settings));
    }

    /// Goes back to the usual columns.
    pub(crate) fn reset_columns(&mut self) {
        self.settings.table_columns = DEFAULT_COLUMNS.iter().map(|c| (*c).to_owned()).collect();
        self.settings.reset_column_widths();
        self.save_settings();
        self.with_ui(|ui| push_columns(&ui.global::<VaultUi>(), &self.settings));
    }

    /// Remembers the width the user dragged a column to (0: back to sharing the free space).
    pub(crate) fn resize_column(&mut self, key: &str, pixels: i32) {
        self.settings.set_column_width(key, pixels);
        self.save_settings();
        self.with_ui(|ui| push_columns(&ui.global::<VaultUi>(), &self.settings));
    }

    /// Every column goes back to sharing the free space.
    pub(crate) fn reset_widths(&mut self) {
        self.settings.reset_column_widths();
        self.save_settings();
        self.with_ui(|ui| push_columns(&ui.global::<VaultUi>(), &self.settings));
    }

    pub(crate) fn sort_by(&mut self, key: &str) {
        let Some(key) = SortKey::parse(key) else {
            return;
        };
        if let Some(ov) = self.open_vault_mut() {
            ov.sort.click(key);
        }
        self.refresh_rows();
    }

    pub(crate) fn row_clicked(&mut self, id: &str, ctrl: bool, shift: bool) {
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        if let Some(ov) = self.open_vault_mut() {
            let order = ov.order.clone();
            ov.selection.click(id, ctrl, shift, &order);
        }
        self.refresh_selection();
    }

    pub(crate) fn toggle_checked(&mut self, id: &str) {
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        if let Some(ov) = self.open_vault_mut() {
            ov.selection.toggle(id);
        }
        self.refresh_selection();
    }

    pub(crate) fn move_selection(&mut self, delta: i32) {
        if let Some(ov) = self.open_vault_mut() {
            let order = ov.order.clone();
            ov.selection.step(delta, &order);
        }
        self.refresh_selection();
    }

    /// Selects every entry shown (Ctrl+A).
    pub(crate) fn select_all(&mut self) {
        if let Some(ov) = self.open_vault_mut() {
            let order = ov.order.clone();
            ov.selection.select_all(&order);
        }
        self.refresh_selection();
    }

    /// Selects the first or the last entry shown (Home and End).
    pub(crate) fn jump_selection(&mut self, to_end: bool) {
        if let Some(ov) = self.open_vault_mut() {
            let order = ov.order.clone();
            ov.selection.jump(to_end, &order);
        }
        self.refresh_selection();
    }

    /// Enter in the search box: go to the results, starting at the first one.
    pub(crate) fn search_accepted(&mut self) {
        if self.open_vault().is_some_and(|ov| ov.selection.is_empty()) {
            self.jump_selection(false);
        }
    }

    /// Nothing was found in one group: look for the same words in the whole vault.
    pub(crate) fn search_everywhere(&mut self) {
        self.pick_nav(&Nav::All.id());
    }

    pub(crate) fn clear_selection(&mut self) {
        if let Some(ov) = self.open_vault_mut() {
            ov.selection.clear();
        }
        self.refresh_selection();
    }

    pub(crate) fn toggle_reveal(&mut self) {
        let State::Open(ov) = &mut self.state else {
            return;
        };
        let Some(entry) = ov
            .selection
            .single()
            .and_then(|id| ov.session.vault().entry(id))
        else {
            return;
        };
        ov.revealed = !ov.revealed;
        let text = if ov.revealed {
            entry.fields.password.expose().to_owned()
        } else {
            String::new()
        };
        self.with_ui(|ui| ui.global::<VaultUi>().set_revealed_password(text.into()));
    }

    // ---- copying -----------------------------------------------------------------------------------------

    /// Copies one field of an entry. `what` is a column or field name: username, password, totp, url,
    /// notes, title, group, expires, modified, or `custom:<name>`.
    pub(crate) fn copy(&mut self, id: &str, what: &str) {
        self.touch_activity();
        let now = self.now();
        let Ok(entry_id) = id.parse::<EntryId>().or_else(|_| {
            // Keyboard shortcuts pass the selected entry's id, which is empty when nothing is selected.
            self.open_vault()
                .and_then(|ov| ov.selection.single())
                .ok_or(())
        }) else {
            if self.is_open() {
                self.toast("Select one entry first.", false);
            }
            return;
        };
        let Some(ov) = self.open_vault() else { return };
        let vault = ov.session.vault();
        let Some(entry) = vault.entry(entry_id) else {
            return;
        };
        let (text, secret, label) = field_text(vault, entry, what, now);
        if text.is_empty() {
            self.toast(&format!("Nothing to copy: the {label} is empty."), false);
            return;
        }
        let result = if secret {
            let after = self
                .settings
                .clipboard_clear_seconds()
                .map(|s| Duration::from_secs(u64::from(s)));
            self.clip.copy_secret(&text, Instant::now(), after)
        } else {
            self.clip.copy_plain(&text)
        };
        match result {
            Ok(()) => {
                let tail = match (secret, self.settings.clipboard_clear_seconds()) {
                    (true, Some(s)) => format!(" It will be cleared in {s} s."),
                    _ => String::new(),
                };
                let first = label
                    .chars()
                    .next()
                    .map_or_default(|c| c.to_uppercase().to_string());
                let rest: String = label.chars().skip(1).collect();
                self.toast(&format!("{first}{rest} copied.{tail}"), false);
                self.flash(&format!("{entry_id}:{what}"));
            }
            Err(e) => self.toast(&format!("Could not use the clipboard: {e}"), true),
        }
    }

    fn flash(&mut self, key: &str) {
        self.with_ui(|ui| ui.global::<VaultUi>().set_flash(key.into()));
        let me = self.me.clone();
        self.flash_timer_start(move || {
            if let Some(app) = me.upgrade()
                && let Ok(app) = app.try_borrow()
            {
                app.with_ui(|ui| ui.global::<VaultUi>().set_flash(SharedString::new()));
            }
        });
    }

    // ---- changing the vault ------------------------------------------------------------------------------

    /// Runs a change on the vault, saves, and redraws. Returns false (after telling the user) on failure.
    pub(crate) fn change<R>(
        &mut self,
        edit: impl FnOnce(&mut vault_core::Vault, Timestamp) -> vault_core::Result<R>,
    ) -> Option<R> {
        let now = self.now();
        let outcome = {
            let ov = self.open_vault_mut()?;
            edit(ov.session.vault_mut(), now)
        };
        match outcome {
            Ok(value) => {
                self.save_vault();
                self.refresh_all();
                // Entries this brought into view (a duplicate, one from the bin) have no strength yet.
                self.start_strength();
                Some(value)
            }
            Err(e) => {
                self.toast(&core_message(&e), true);
                None
            }
        }
    }

    pub(crate) fn toggle_favourite(&mut self, id: &str) {
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        let Some(current) = self
            .open_vault()
            .and_then(|ov| ov.session.vault().entry(id))
            .map(|e| e.favourite)
        else {
            return;
        };
        self.change(|v, now| v.set_favourite(id, !current, now));
    }

    pub(crate) fn duplicate_entry(&mut self, id: &str) {
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        if let Some(copy) = self.change(|v, now| v.duplicate_entry(id, now)) {
            self.select_only(copy);
            self.toast_saved("Entry duplicated.");
        }
    }

    pub(crate) fn select_only(&mut self, id: EntryId) {
        if let Some(ov) = self.open_vault_mut() {
            ov.selection.select_only(id);
        }
        self.refresh_selection();
    }

    fn selected_ids(&self) -> Vec<EntryId> {
        self.open_vault()
            .map_or_default(|ov| ov.selection.ids().to_vec())
    }

    pub(crate) fn delete_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        if self.open_vault().is_some_and(|ov| ov.nav.is_bin()) {
            return self.purge_selected();
        }
        if self.change(|v, now| v.delete_entries(&ids, now)).is_some() {
            self.toast_saved(&format!(
                "Moved {} to the Recycle bin.",
                plural(ids.len(), "entry", "entries")
            ));
        }
    }

    pub(crate) fn restore_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let restored = self.change(|v, now| {
            for id in &ids {
                v.restore_entry(*id, now)?;
            }
            Ok(())
        });
        if restored.is_some() {
            self.toast_saved(&format!(
                "Restored {}.",
                plural(ids.len(), "entry", "entries")
            ));
        }
    }

    pub(crate) fn purge_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let heading = format!("Delete {} for good?", plural(ids.len(), "entry", "entries"));
        self.ask(
            Prompt::DeleteForever(ids),
            &heading,
            "They are erased from the vault and cannot be restored. Older copies of the vault file, such as backups, may still contain them.",
            "Delete forever",
            "",
            true,
        );
    }

    pub(crate) fn empty_bin(&mut self) {
        let count = self.open_vault().map_or(0, |ov| {
            ov.session
                .vault()
                .entries()
                .iter()
                .filter(|e| e.is_deleted())
                .count()
        });
        if count == 0 {
            return self.toast("The Recycle bin is already empty.", false);
        }
        self.ask(
            Prompt::EmptyBin,
            "Empty the Recycle bin?",
            &format!(
                "{} will be erased for good. This cannot be undone.",
                plural(count, "entry", "entries")
            ),
            "Empty Recycle bin",
            "",
            true,
        );
    }

    pub(crate) fn start_move(&mut self) {
        let ids = self.selected_ids();
        let Some(ov) = self.open_vault() else { return };
        if ids.is_empty() {
            return;
        }
        let targets = browse::group_choices(ov.session.vault());
        let items: Vec<_> = targets.iter().map(choice).collect();
        let heading = format!("Move {} to…", plural(ids.len(), "entry", "entries"));
        self.move_ids = ids;
        self.move_targets = targets;
        self.with_ui(|ui| {
            let g = ui.global::<GroupPicker>();
            g.set_heading(heading.into());
            g.set_groups(ModelRc::new(VecModel::from(items)));
            g.set_open(true);
        });
    }

    pub(crate) fn move_to_group(&mut self, index: usize) {
        self.with_ui(|ui| ui.global::<GroupPicker>().set_open(false));
        let Some(target) = self.move_targets.get(index).cloned() else {
            return;
        };
        let ids = std::mem::take(&mut self.move_ids);
        if self
            .change(|v, now| v.move_entries(&ids, target.id, now))
            .is_some()
        {
            self.toast_saved(&format!(
                "Moved {} to {}.",
                plural(ids.len(), "entry", "entries"),
                target.path
            ));
        }
    }

    pub(crate) fn cancel_move(&mut self) {
        self.move_ids.clear();
        self.with_ui(|ui| ui.global::<GroupPicker>().set_open(false));
    }

    /// "New group": inside the group being looked at, or else at the top.
    pub(crate) fn add_group(&mut self) {
        let Some(ov) = self.open_vault() else { return };
        let parent = match &ov.nav {
            Nav::Group(g) => *g,
            _ => ov.session.vault().root(),
        };
        self.ask_for_group(parent);
    }

    /// "New group inside" from a group's own menu.
    pub(crate) fn add_group_in(&mut self, id: &str) {
        if let Some(Nav::Group(parent)) = Nav::parse(id) {
            self.ask_for_group(parent);
        }
    }

    fn ask_for_group(&mut self, parent: GroupId) {
        let Some(ov) = self.open_vault() else { return };
        let vault = ov.session.vault();
        let body = if parent == vault.root() {
            String::new()
        } else {
            format!(
                "It will be created inside “{}”.",
                vault.group(parent).map_or("", |g| g.name.as_str())
            )
        };
        self.ask_for_text(
            Prompt::NewGroup(parent),
            "New group",
            &body,
            "Create group",
            "Group name",
            "",
        );
    }

    pub(crate) fn rename_group(&mut self, id: &str) {
        let Some(Nav::Group(group)) = Nav::parse(id) else {
            return;
        };
        let Some(name) = self
            .open_vault()
            .and_then(|ov| ov.session.vault().group(group))
            .map(|g| g.name.clone())
        else {
            return;
        };
        self.ask_for_text(
            Prompt::RenameGroup(group),
            "Rename group",
            "",
            "Rename",
            "Group name",
            &name,
        );
    }

    /// Asks before a group goes to the recycle bin, with everything in it.
    pub(crate) fn delete_group(&mut self, id: &str) {
        let Some(Nav::Group(group)) = Nav::parse(id) else {
            return;
        };
        let Some(ov) = self.open_vault() else { return };
        let vault = ov.session.vault();
        let Some(name) = vault.group(group).map(|g| g.name.clone()) else {
            return;
        };
        let entries = vault
            .entries_in(group, true)
            .iter()
            .filter(|e| !e.is_deleted())
            .count();
        let body = if entries == 0 {
            "There are no entries in it.".to_owned()
        } else {
            format!(
                "Its {} to the Recycle bin. Restoring an entry from there brings its group back.",
                plural(entries, "entry goes", "entries go")
            )
        };
        self.ask(
            Prompt::DeleteGroup(group),
            &format!("Delete the group “{name}”?"),
            &body,
            "Delete group",
            "",
            true,
        );
    }

    // ---- saving ------------------------------------------------------------------------------------------

    /// Writes the vault to its file if anything changed. Returns whether the file is up to date.
    pub(crate) fn save_vault(&mut self) -> bool {
        let State::Open(ov) = &mut self.state else {
            return false;
        };
        if !ov.session.is_dirty() {
            return true;
        }
        let result = ov.file.save_session(&mut ov.session);
        ov.save_failed = result.is_err();
        let ok = result.is_ok();
        self.show_saved(ok);
        match result {
            Ok(_) => {}
            Err(vault_store::Error::ExternalChange) => self.ask(
                Prompt::ExternalChange,
                "The vault file was changed by another program",
                "Something else changed this file after PassVault opened it. If you save now, those outside changes are overwritten. If you discard your changes and lock, the file is left exactly as it is and you can unlock it again to see what is in it.",
                "Overwrite the file",
                "Discard my changes and lock",
                true,
            ),
            Err(e) => self.toast(&format!("Could not save: {}", store_error(&e)), true),
        }
        ok
    }

    /// Says at the bottom of the window whether the file holds the latest changes.
    pub(crate) fn show_saved(&self, ok: bool) {
        let status = if ok {
            "Saved locally"
        } else {
            "Not saved: your latest changes are only in memory"
        };
        self.with_ui(|ui| {
            let v = ui.global::<VaultUi>();
            v.set_status(status.into());
            v.set_save_failed(!ok);
        });
    }

    /// "Save now", offered while the last save failed.
    pub(crate) fn save_now(&mut self) {
        if self.save_vault() {
            self.toast("Saved.", false);
        }
    }

    // ---- prompts -------------------------------------------------------------------------------------------

    pub(crate) fn prompt_accepted(&mut self) {
        let input = self.with_ui_value(|ui| ui.global::<Confirm>().get_input().to_string());
        self.close_confirm();
        self.clear_confirm_input();
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        match prompt {
            Prompt::DeleteForever(ids) => {
                let done = self.change(|v, now| {
                    for id in &ids {
                        v.purge_entry(*id, now)?;
                    }
                    Ok(())
                });
                if done.is_some() {
                    self.toast_saved(&format!(
                        "Deleted {} for good.",
                        plural(ids.len(), "entry", "entries")
                    ));
                }
            }
            Prompt::EmptyBin => {
                if let Some(n) = self.change(|v, now| Ok(v.empty_recycle_bin(now))) {
                    self.toast_saved(&format!("Erased {}.", plural(n, "entry", "entries")));
                }
            }
            Prompt::ExternalChange => {
                let State::Open(ov) = &mut self.state else {
                    return;
                };
                match ov.file.save_session_overwriting(&mut ov.session) {
                    Ok(_) => {
                        ov.save_failed = false;
                        self.show_saved(true);
                    }
                    Err(e) => self.toast(&format!("Could not save: {}", store_error(&e)), true),
                }
            }
            Prompt::LockUnsaved => {
                self.close_vault("Locked. Changes that could not be saved were discarded.");
            }
            Prompt::WeakMaster => {
                if let Some((password, source)) = self.create.pending.take() {
                    let name = self.with_ui_value(|ui| {
                        ui.global::<vault_ui::Create>().get_name().trim().to_owned()
                    });
                    self.begin_create(&name, password, source);
                }
            }
            Prompt::NewGroup(parent) => {
                let name = input.trim().to_owned();
                if name.is_empty() {
                    return self.toast("A group needs a name.", true);
                }
                if let Some(id) = self.change(|v, now| v.add_group(parent, &name, now)) {
                    self.pick_nav(&Nav::Group(id).id());
                }
            }
            Prompt::RenameGroup(id) => {
                let name = input.trim().to_owned();
                if name.is_empty() {
                    return self.toast("A group needs a name.", true);
                }
                if self
                    .change(|v, now| v.rename_group(id, &name, now))
                    .is_some()
                {
                    self.toast_saved("Group renamed.");
                }
            }
            Prompt::DeleteGroup(id) => {
                if self.change(|v, now| v.delete_group(id, now)).is_some() {
                    self.toast_saved("Group deleted. Its entries are in the Recycle bin.");
                }
            }
            Prompt::DiscardEdit => self.close_editor(),
            Prompt::Quit => {
                self.shutdown();
                if let Some(quit) = &self.hooks.quit {
                    quit();
                }
            }
            Prompt::Info => {}
        }
    }

    pub(crate) fn prompt_alternate(&mut self) {
        self.close_confirm();
        if let Some(Prompt::ExternalChange) = self.prompt.take() {
            self.close_vault(
                "Locked. Your unsaved changes were discarded and the file was left as it is.",
            );
        }
    }

    pub(crate) fn prompt_cancelled(&mut self) {
        self.close_confirm();
        self.clear_confirm_input();
        if let Some(Prompt::WeakMaster) = self.prompt.take() {
            self.create.pending = None;
        }
    }

    pub(crate) fn clear_confirm_input(&self) {
        self.with_ui(|ui| {
            let c = ui.global::<Confirm>();
            c.set_input_label(SharedString::new());
            c.set_input(SharedString::new());
        });
    }

    pub(crate) fn notice_closed(&mut self) {
        self.with_ui(|ui| ui.global::<Notice>().set_open(false));
        if matches!(self.prompt, Some(Prompt::Info)) {
            self.prompt = None;
        }
    }

    // ---- locking -------------------------------------------------------------------------------------------

    /// Locks from the Lock button or Ctrl+L: if the latest changes could not be saved, asks first.
    pub(crate) fn lock_checked(&mut self) {
        if !self.is_open() {
            return;
        }
        if !self.save_vault() && !matches!(self.prompt, Some(Prompt::ExternalChange)) {
            self.ask(
                Prompt::LockUnsaved,
                "Your latest changes are not saved",
                "The vault could not be written to its file. If you lock now, those changes are lost.",
                "Lock and discard",
                "",
                true,
            );
            return;
        }
        if self.is_open() && self.open_vault().is_some_and(|ov| !ov.save_failed) {
            self.lock(None);
        }
    }

    /// Locks now, without asking anything: nobody may be there to answer (the idle timer), or the window
    /// is already on its way out. `message` is shown on the unlock screen, together with what was lost, if
    /// anything was.
    pub fn lock(&mut self, message: Option<&str>) {
        if !self.is_open() {
            return;
        }
        let mut lines: Vec<String> = message.map(str::to_owned).into_iter().collect();
        if self.editor_changed() {
            lines.push("The entry you were editing was not saved.".to_owned());
        }
        if !self.save_vault() {
            lines.push(self.rescue().map_or_else(
                || "Your latest changes could not be saved and are lost.".to_owned(),
                |copy| {
                    format!(
                        "Your latest changes could not be saved to the vault file. A copy that has them is in {}.",
                        copy.display()
                    )
                },
            ));
        }
        self.close_vault(&lines.join(" "));
    }

    /// The vault cannot be saved to its own file and has to close anyway: writes a copy, encrypted like the
    /// vault itself, beside it or else beside the settings. Returns where it is.
    fn rescue(&self) -> Option<PathBuf> {
        let ov = self.open_vault()?;
        let sealed = ov.session.seal().ok()?;
        let vault = ov.file.path();
        let stem = vault
            .file_stem()
            .map_or_else(|| "Vault".to_owned(), |s| s.to_string_lossy().into_owned());
        [vault.parent(), self.paths.settings_file.parent()]
            .into_iter()
            .flatten()
            .find_map(|folder| {
                let path = unique_file(folder, &format!("{stem} (recovered)"));
                VaultFile::create(&path, &sealed.bytes, Options::default()).ok()?;
                Some(plain_path(&path))
            })
    }

    /// Takes the clipboard back, drops the vault from memory with any changes that are not in its file, and
    /// shows the unlock screen with `message`.
    fn close_vault(&mut self, message: &str) {
        if !self.is_open() {
            return;
        }
        let _ = self.clip.take_back();
        self.state = State::Closed;
        self.stop_tick();
        self.strength_timer.stop();
        self.editor = None;
        self.prompt = None;
        self.move_ids.clear();
        self.rows.set_vec(Vec::new());
        self.custom.set_vec(Vec::new());
        self.with_ui(|ui| {
            // Close every dialog and wipe what they or the list were showing.
            ui.global::<Editor>().set_open(false);
            ui.global::<Editor>().set_password("".into());
            ui.global::<Editor>().set_notes("".into());
            ui.global::<Editor>().set_totp("".into());
            ui.global::<Editor>().set_password_visible(false);
            ui.global::<Generator>().set_open(false);
            ui.global::<Generator>().set_result("".into());
            ui.global::<Prefs>().set_open(false);
            ui.global::<ChangeMaster>().set_open(false);
            ui.global::<GroupPicker>().set_open(false);
            ui.global::<Picker>().set_open(false);
            ui.global::<Confirm>().set_open(false);
            ui.global::<Notice>().set_open(false);
            let v = ui.global::<VaultUi>();
            v.set_detail(DetailData::default());
            v.set_has_detail(false);
            v.set_revealed_password("".into());
            v.set_totp_code("".into());
            v.set_query("".into());
            v.set_nav(ModelRc::new(VecModel::from(Vec::new())));
        });
        self.clear_confirm_input();
        self.picker = None;
        self.change_key = None;
        self.show_gate(Some(message));
        self.remember_window();
        if let Some(hook) = &self.hooks.open_changed {
            hook(false);
        }
    }

    // ---- password strength, worked out a little at a time ---------------------------------------------------

    pub(crate) fn start_strength(&mut self) {
        let State::Open(ov) = &mut self.state else {
            return;
        };
        let mut todo: Vec<EntryId> = ov
            .session
            .vault()
            .entries()
            .iter()
            .filter(|e| {
                !e.is_deleted() && !e.fields.password.is_empty() && !ov.strength.contains_key(&e.id)
            })
            .map(|e| e.id)
            .collect();
        todo.reverse(); // the first entry is worked out first
        ov.strength_todo = todo;
        self.schedule_strength();
    }

    pub(crate) fn schedule_strength(&mut self) {
        if self
            .open_vault()
            .is_none_or(|ov| ov.strength_todo.is_empty())
        {
            return;
        }
        let me = self.me.clone();
        self.strength_timer
            .start(TimerMode::Repeated, Duration::from_millis(25), move || {
                if let Some(app) = me.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    app.strength_step(Duration::from_millis(6));
                }
            });
    }

    /// Works out strengths for up to `budget`, then updates the rows that are showing.
    pub(crate) fn strength_step(&mut self, budget: Duration) {
        let State::Open(ov) = &mut self.state else {
            self.strength_timer.stop();
            return;
        };
        let started = Instant::now();
        let mut done = Vec::new();
        while let Some(id) = ov.strength_todo.pop() {
            if let Some(e) = ov.session.vault().entry(id) {
                let rating = strength::rate(
                    e.fields.password.expose(),
                    &[e.fields.title.as_str(), e.fields.username.as_str()],
                );
                ov.strength.insert(id, rating);
                done.push((id, rating));
            }
            if started.elapsed() >= budget {
                break;
            }
        }
        if ov.strength_todo.is_empty() {
            self.strength_timer.stop();
        }
        for (id, rating) in done {
            if let Some(&pos) = ov.position.get(&id)
                && let Some(mut row) = self.rows.row_data(pos)
            {
                row.strength = rating;
                self.rows.set_row_data(pos, row);
            }
        }
    }

    /// Forgets the cached strength of an entry whose password changed and queues it again.
    pub(crate) fn recheck_strength(&mut self, id: EntryId) {
        if let Some(ov) = self.open_vault_mut() {
            ov.strength.remove(&id);
            ov.strength_todo.push(id);
        }
        self.schedule_strength();
    }

    pub(crate) fn flash_timer_start(&mut self, f: impl FnMut() + 'static) {
        self.flash_timer
            .start(TimerMode::SingleShot, Duration::from_millis(450), f);
    }
}

fn empty_text(nav: &Nav, searching: bool) -> (String, String) {
    let (t, h) = if searching {
        (
            "Nothing matches",
            "Try fewer words, or clear the search to see everything.",
        )
    } else {
        match nav {
            Nav::All => (
                "No entries yet",
                "Press Ctrl+N, or choose New entry, to add your first one.",
            ),
            Nav::Favourites => (
                "No favourites yet",
                "Star an entry to find it here quickly.",
            ),
            Nav::Expiring => (
                "Nothing is expiring soon",
                "Entries with an expiry date show up here 30 days before it.",
            ),
            Nav::Group(_) => (
                "This group is empty",
                "Press Ctrl+N to add an entry here, or move entries in from elsewhere.",
            ),
            Nav::Tag(_) => (
                "No entries with this tag",
                "Add the tag when editing an entry.",
            ),
            Nav::Bin => (
                "The Recycle bin is empty",
                "Deleted entries wait here until you remove them for good.",
            ),
        }
    };
    (t.to_owned(), h.to_owned())
}

/// The text to copy for one field, whether it is secret, and what to call it in messages.
fn field_text(
    vault: &vault_core::Vault,
    e: &Entry,
    what: &str,
    now: Timestamp,
) -> (Zeroizing<String>, bool, String) {
    let plain = |s: &str, label: &str| (Zeroizing::new(s.to_owned()), false, label.to_owned());
    match what {
        "username" => plain(&e.fields.username, "username"),
        "password" => (
            Zeroizing::new(e.fields.password.expose().to_owned()),
            true,
            "password".to_owned(),
        ),
        "totp" => {
            let code = e
                .fields
                .totp
                .as_ref()
                .map_or_default(|t| t.code_at(u64::try_from(now).unwrap_or(0)));
            (Zeroizing::new(code), true, "one-time code".to_owned())
        }
        "url" => plain(&e.fields.url, "address"),
        "notes" => plain(&e.fields.notes, "notes"),
        "title" => plain(&e.fields.title, "title"),
        "group" => plain(&vault.group_path(e.group).join(" › "), "group"),
        "expires" => plain(
            &e.fields.expires_at.map_or_default(timefmt::iso_date),
            "expiry date",
        ),
        "modified" => plain(&timefmt::iso_date(e.modified_at), "modified date"),
        "created" => plain(&timefmt::iso_date(e.created_at), "created date"),
        "tags" => plain(&e.fields.tags.join(", "), "tags"),
        other => match other
            .strip_prefix("custom:")
            .and_then(|n| e.fields.custom.iter().find(|c| c.name == n))
        {
            Some(c) => (
                Zeroizing::new(c.value.expose().to_owned()),
                c.protected,
                c.name.to_lowercase(),
            ),
            None => plain("", other),
        },
    }
}

pub(crate) fn detail_data(vault: &vault_core::Vault, e: &Entry, now: Timestamp) -> DetailData {
    let has_password = !e.fields.password.is_empty();
    let rating = if has_password {
        strength::rate(
            e.fields.password.expose(),
            &[e.fields.title.as_str(), e.fields.username.as_str()],
        )
    } else {
        -1
    };
    let strength_text = if has_password {
        format!(
            "{} · changed {}",
            strength::label(rating),
            timefmt::ago(e.password_changed_at, now)
        )
    } else {
        "No password set".to_owned()
    };
    let (expires, level) = match e.fields.expires_at {
        None => (String::new(), 0),
        Some(at) => {
            let (text, level) = timefmt::expiry(Some(at), now);
            (
                if level == 0 {
                    text
                } else {
                    format!("{text} · {}", timefmt::date(at))
                },
                level,
            )
        }
    };
    let path = vault.group_path(e.group).join(" › ");
    let versions = e.history.len();
    let mut meta = format!(
        "Created {} · modified {}",
        timefmt::date(e.created_at),
        timefmt::date(e.modified_at)
    );
    if versions > 0 {
        meta.push_str(&format!(
            " · {} kept",
            plural(versions, "earlier version", "earlier versions")
        ));
    }
    if let Some(at) = e.deleted_at {
        meta = format!("Deleted {} · {meta}", timefmt::date(at));
    }
    DetailData {
        id: e.id.to_string().into(),
        title: e.fields.title.as_str().into(),
        initial: browse::initial(&e.fields.title).into(),
        group_path: (if path.is_empty() {
            "No group".to_owned()
        } else {
            path
        })
        .into(),
        color: i32::from(
            e.color
                .unwrap_or_else(|| browse::default_color(&e.fields.title)),
        ),
        favourite: e.favourite,
        deleted: e.is_deleted(),
        username: e.fields.username.as_str().into(),
        url: e.fields.url.as_str().into(),
        notes: e.fields.notes.as_str().into(),
        has_password,
        strength: rating.max(0),
        strength_text: strength_text.into(),
        has_totp: e.fields.totp.is_some(),
        expires: expires.into(),
        expiry_level: level,
        meta: meta.into(),
        tags: ModelRc::new(VecModel::from(
            e.fields
                .tags
                .iter()
                .map(|t| SharedString::from(t.as_str()))
                .collect::<Vec<_>>(),
        )),
        // Protected values never enter the interface's memory; they are copied by name.
        custom: ModelRc::new(VecModel::from(
            e.fields
                .custom
                .iter()
                .map(|c| CustomRow {
                    name: c.name.as_str().into(),
                    value: if c.protected {
                        SharedString::new()
                    } else {
                        c.value.expose().into()
                    },
                    protected: c.protected,
                })
                .collect::<Vec<_>>(),
        )),
    }
}

/// A message for the user for a rule the vault refused.
pub(crate) fn core_message(error: &vault_core::Error) -> String {
    use vault_core::Error as E;
    match error {
        E::Limit(what) => format!("Too much data: {what}."),
        E::Invalid(what) => format!("Cannot do that: {what}."),
        E::NotAllowed(what) => format!("Not allowed: {what}."),
        E::NotFound(what) => format!("That {what} no longer exists."),
        E::Totp(what) => format!("The one-time-password settings are not valid: {what}."),
        other => other.to_string(),
    }
}
