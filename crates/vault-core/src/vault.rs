//! The vault: a tree of groups holding entries, plus every operation that changes it.
//!
//! Rules this type enforces for you:
//!
//! * Time never comes from a clock: every change takes `now` (a [`Timestamp`]), which keeps the core
//!   deterministic and testable.
//! * Editing an entry through [`Vault::update_entry`] automatically records the previous content in the
//!   entry's history, sets `modified_at`, and sets `password_changed_at` when the password changed.
//! * Deleting moves items to the recycle bin (a `deleted_at` mark that keeps their place in the tree) and
//!   can be undone until they are purged.
//! * Structural rules (a single root, no cycles, a bounded depth, no live item under a deleted parent)
//!   are checked by [`Vault::validate`], which also runs on every load.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    ids::{EntryId, GroupId},
    limits::{
        MAX_ATTACHMENT_LEN, MAX_ATTACHMENTS, MAX_COLOR_INDEX, MAX_ENTRIES, MAX_GROUP_DEPTH,
        MAX_GROUPS, MAX_NAME_LEN,
    },
    model::{Attachment, Entry, Fields, Group, Settings, Timestamp, Version},
    secret::SecretBytes,
};

/// The payload schema this version of the code reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

const SECONDS_PER_DAY: i64 = 86_400;

/// The decrypted contents of a vault file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vault {
    pub(crate) schema: u32,
    pub(crate) name: String,
    pub(crate) created_at: Timestamp,
    pub(crate) modified_at: Timestamp,
    #[serde(default)]
    pub(crate) settings: Settings,
    pub(crate) root: GroupId,
    pub(crate) groups: Vec<Group>,
    #[serde(default)]
    pub(crate) entries: Vec<Entry>,
    /// Counts changes since the vault was created or loaded. Not stored.
    #[serde(skip)]
    pub(crate) revision: u64,
}

fn check_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(Error::Invalid("a name must not be empty"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(Error::Limit("a name is too long"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Construction and read access
// ---------------------------------------------------------------------------------------------

impl Vault {
    /// Creates an empty vault with a root group.
    ///
    /// # Errors
    /// [`Error::Invalid`] / [`Error::Limit`] for a bad name, [`Error::Rng`] if no random id can be made.
    pub fn new(name: &str, now: Timestamp) -> Result<Self> {
        check_name(name)?;
        let root = GroupId::random()?;
        Ok(Self {
            schema: SCHEMA_VERSION,
            name: name.to_owned(),
            created_at: now,
            modified_at: now,
            settings: Settings::default(),
            root,
            groups: vec![Group {
                id: root,
                parent: None,
                name: "Root".to_owned(),
                deleted_at: None,
            }],
            entries: Vec::new(),
            revision: 0,
        })
    }

    /// The vault's display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// When the vault was created.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    /// When the vault last changed.
    #[must_use]
    pub fn modified_at(&self) -> Timestamp {
        self.modified_at
    }

    /// The vault-wide preferences.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The identifier of the root group.
    #[must_use]
    pub fn root(&self) -> GroupId {
        self.root
    }

    /// Every group, including deleted ones, in creation order.
    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// Every entry, including deleted ones, in creation order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Looks up a group.
    #[must_use]
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// Looks up an entry.
    #[must_use]
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// A number that increases with every change. Compare it with a saved value to find out whether
    /// there is anything to save.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The direct child groups of `id`, in creation order, deleted ones included.
    pub fn child_groups(&self, id: GroupId) -> impl Iterator<Item = &Group> {
        self.groups.iter().filter(move |g| g.parent == Some(id))
    }

    /// The names from just below the root down to `id` (empty for the root itself).
    #[must_use]
    pub fn group_path(&self, id: GroupId) -> Vec<&str> {
        let mut names = Vec::new();
        let mut current = self.group(id);
        while let Some(group) = current {
            if group.parent.is_none() || names.len() > MAX_GROUP_DEPTH {
                break;
            }
            names.push(group.name.as_str());
            current = group.parent.and_then(|p| self.group(p));
        }
        names.reverse();
        names
    }

    /// `id` and every group below it.
    #[must_use]
    pub fn subtree(&self, id: GroupId) -> HashSet<GroupId> {
        let mut set = HashSet::from([id]);
        loop {
            let before = set.len();
            for group in &self.groups {
                if group.parent.is_some_and(|p| set.contains(&p)) {
                    set.insert(group.id);
                }
            }
            if set.len() == before {
                return set;
            }
        }
    }

    /// The entries directly in `id`, or in `id` and all groups below it when `recursive`.
    /// Deleted entries are included; filter with [`Entry::is_deleted`].
    #[must_use]
    pub fn entries_in(&self, id: GroupId, recursive: bool) -> Vec<&Entry> {
        if recursive {
            let groups = self.subtree(id);
            self.entries
                .iter()
                .filter(|e| groups.contains(&e.group))
                .collect()
        } else {
            self.entries.iter().filter(|e| e.group == id).collect()
        }
    }

    fn touch(&mut self, now: Timestamp) {
        self.modified_at = now;
        self.revision += 1;
    }

    fn group_index(&self, id: GroupId) -> Result<usize> {
        self.groups
            .iter()
            .position(|g| g.id == id)
            .ok_or(Error::NotFound("group"))
    }

    fn entry_index(&self, id: EntryId) -> Result<usize> {
        self.entries
            .iter()
            .position(|e| e.id == id)
            .ok_or(Error::NotFound("entry"))
    }

    /// Depth of a group, counting the root as 1.
    fn depth(&self, id: GroupId) -> usize {
        let mut depth = 1;
        let mut current = self.group(id).and_then(|g| g.parent);
        while let Some(parent) = current {
            depth += 1;
            if depth > MAX_GROUP_DEPTH + 1 {
                break;
            }
            current = self.group(parent).and_then(|g| g.parent);
        }
        depth
    }

    fn live_group(&self, id: GroupId) -> Result<usize> {
        let index = self.group_index(id)?;
        if self.groups[index].deleted_at.is_some() {
            return Err(Error::NotAllowed("that group is in the recycle bin"));
        }
        Ok(index)
    }
}

// ---------------------------------------------------------------------------------------------
// Vault-level settings
// ---------------------------------------------------------------------------------------------

impl Vault {
    /// Renames the vault.
    ///
    /// # Errors
    /// [`Error::Invalid`] or [`Error::Limit`] for a bad name.
    pub fn set_name(&mut self, name: &str, now: Timestamp) -> Result<()> {
        check_name(name)?;
        name.clone_into(&mut self.name);
        self.touch(now);
        Ok(())
    }

    /// Replaces the vault-wide preferences.
    ///
    /// # Errors
    /// [`Error::Limit`] if a value is above the supported maximum.
    pub fn set_settings(&mut self, settings: Settings, now: Timestamp) -> Result<()> {
        settings.validate()?;
        self.settings = settings;
        self.touch(now);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------------------------

impl Vault {
    /// Adds a group under `parent`.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::NotAllowed`] (parent deleted), [`Error::Limit`] (too many groups or
    /// too deep), [`Error::Invalid`] (empty name).
    pub fn add_group(&mut self, parent: GroupId, name: &str, now: Timestamp) -> Result<GroupId> {
        check_name(name)?;
        self.live_group(parent)?;
        if self.groups.len() >= MAX_GROUPS {
            return Err(Error::Limit("too many groups"));
        }
        if self.depth(parent) + 1 > MAX_GROUP_DEPTH {
            return Err(Error::Limit("groups are nested too deeply"));
        }
        let id = GroupId::random()?;
        self.groups.push(Group {
            id,
            parent: Some(parent),
            name: name.to_owned(),
            deleted_at: None,
        });
        self.touch(now);
        Ok(id)
    }

    /// Renames a group.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::Invalid`] or [`Error::Limit`] for a bad name.
    pub fn rename_group(&mut self, id: GroupId, name: &str, now: Timestamp) -> Result<()> {
        check_name(name)?;
        let index = self.group_index(id)?;
        name.clone_into(&mut self.groups[index].name);
        self.touch(now);
        Ok(())
    }

    /// Moves a group (with everything in it) under a different parent.
    ///
    /// # Errors
    /// [`Error::NotAllowed`] for the root, for a deleted destination, or for moving a group into itself
    /// or its own descendants; [`Error::Limit`] if the result would be nested too deeply.
    pub fn move_group(&mut self, id: GroupId, new_parent: GroupId, now: Timestamp) -> Result<()> {
        if id == self.root {
            return Err(Error::NotAllowed("the root group cannot be moved"));
        }
        let index = self.group_index(id)?;
        self.live_group(new_parent)?;
        let subtree = self.subtree(id);
        if subtree.contains(&new_parent) {
            return Err(Error::NotAllowed("a group cannot be moved into itself"));
        }
        let old_parent = self.groups[index].parent;
        self.groups[index].parent = Some(new_parent);
        let deepest = subtree.iter().map(|g| self.depth(*g)).max().unwrap_or(0);
        if deepest > MAX_GROUP_DEPTH {
            self.groups[index].parent = old_parent;
            return Err(Error::Limit("groups would be nested too deeply"));
        }
        self.touch(now);
        Ok(())
    }

    /// Moves a group and everything in it to the recycle bin.
    ///
    /// Items that were already deleted keep their earlier deletion time, so restoring the group later
    /// does not bring them back.
    ///
    /// # Errors
    /// [`Error::NotAllowed`] for the root or an already deleted group.
    pub fn delete_group(&mut self, id: GroupId, now: Timestamp) -> Result<()> {
        if id == self.root {
            return Err(Error::NotAllowed("the root group cannot be deleted"));
        }
        let index = self.group_index(id)?;
        if self.groups[index].deleted_at.is_some() {
            return Err(Error::NotAllowed(
                "that group is already in the recycle bin",
            ));
        }
        let subtree = self.subtree(id);
        for group in self.groups.iter_mut().filter(|g| subtree.contains(&g.id)) {
            group.deleted_at.get_or_insert(now);
        }
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| subtree.contains(&e.group))
        {
            entry.deleted_at.get_or_insert(now);
        }
        self.touch(now);
        Ok(())
    }

    /// Brings a deleted group back, together with what was deleted with it.
    ///
    /// Its parent groups are restored too if they were deleted, so it is reachable again.
    ///
    /// # Errors
    /// [`Error::NotFound`], or [`Error::NotAllowed`] if the group is not deleted.
    pub fn restore_group(&mut self, id: GroupId, now: Timestamp) -> Result<()> {
        let index = self.group_index(id)?;
        let Some(stamp) = self.groups[index].deleted_at else {
            return Err(Error::NotAllowed("that group is not in the recycle bin"));
        };
        let subtree = self.subtree(id);
        for group in self.groups.iter_mut().filter(|g| subtree.contains(&g.id)) {
            if group.deleted_at == Some(stamp) {
                group.deleted_at = None;
            }
        }
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| subtree.contains(&e.group))
        {
            if entry.deleted_at == Some(stamp) {
                entry.deleted_at = None;
            }
        }
        self.undelete_ancestors(id);
        self.touch(now);
        Ok(())
    }

    /// Clears the deleted mark on `id` and every group above it.
    fn undelete_ancestors(&mut self, id: GroupId) {
        let mut current = Some(id);
        let mut steps = 0;
        while let Some(group_id) = current {
            let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) else {
                break;
            };
            group.deleted_at = None;
            current = group.parent;
            steps += 1;
            if steps > MAX_GROUP_DEPTH + 1 {
                break;
            }
        }
    }

    /// Permanently removes a group, everything below it and every entry in it.
    ///
    /// # Errors
    /// [`Error::NotAllowed`] for the root.
    pub fn purge_group(&mut self, id: GroupId, now: Timestamp) -> Result<()> {
        if id == self.root {
            return Err(Error::NotAllowed("the root group cannot be removed"));
        }
        self.group_index(id)?;
        let subtree = self.subtree(id);
        self.groups.retain(|g| !subtree.contains(&g.id));
        self.entries.retain(|e| !subtree.contains(&e.group));
        self.touch(now);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Entries
// ---------------------------------------------------------------------------------------------

impl Vault {
    /// Adds an entry to a group.
    ///
    /// # Errors
    /// [`Error::NotFound`] / [`Error::NotAllowed`] for the group, [`Error::Limit`] for too many entries,
    /// or any validation error from [`Fields::validate`].
    pub fn add_entry(&mut self, group: GroupId, fields: Fields, now: Timestamp) -> Result<EntryId> {
        self.live_group(group)?;
        if self.entries.len() >= MAX_ENTRIES {
            return Err(Error::Limit("too many entries"));
        }
        fields.validate()?;
        let id = EntryId::random()?;
        self.entries.push(Entry {
            id,
            group,
            fields,
            color: None,
            favourite: false,
            created_at: now,
            modified_at: now,
            password_changed_at: now,
            deleted_at: None,
            history: Vec::new(),
            attachments: Vec::new(),
        });
        self.touch(now);
        Ok(id)
    }

    /// Edits an entry's content with `edit`.
    ///
    /// If the content changed, the previous content is added to the entry's history (up to the vault's
    /// history limit), `modified_at` is set to `now`, and `password_changed_at` too if the password
    /// differs. If the edited content is invalid, nothing changes and the error is returned.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::NotAllowed`] (entry deleted), or a validation error.
    pub fn update_entry<R>(
        &mut self,
        id: EntryId,
        now: Timestamp,
        edit: impl FnOnce(&mut Fields) -> R,
    ) -> Result<R> {
        let index = self.entry_index(id)?;
        let history_max = self.settings.history_max_versions as usize;
        let entry = &mut self.entries[index];
        if entry.deleted_at.is_some() {
            return Err(Error::NotAllowed(
                "restore the entry from the recycle bin before editing it",
            ));
        }

        let before = entry.fields.clone();
        let result = edit(&mut entry.fields);
        if let Err(error) = entry.fields.validate() {
            entry.fields = before;
            return Err(error);
        }
        if entry.fields != before {
            if entry.fields.password != before.password {
                entry.password_changed_at = now;
            }
            if history_max > 0 {
                entry.history.push(Version {
                    at: entry.modified_at,
                    fields: before,
                });
                let excess = entry.history.len().saturating_sub(history_max);
                entry.history.drain(..excess);
            }
            entry.modified_at = now;
            self.touch(now);
        }
        Ok(result)
    }

    /// Makes an entry's content equal to one of its history versions (the current content becomes a new
    /// history version).
    ///
    /// # Errors
    /// [`Error::NotFound`] if the entry or version does not exist.
    pub fn restore_version(&mut self, id: EntryId, version: usize, now: Timestamp) -> Result<()> {
        let index = self.entry_index(id)?;
        let fields = self.entries[index]
            .history
            .get(version)
            .ok_or(Error::NotFound("history version"))?
            .fields
            .clone();
        self.update_entry(id, now, |current| *current = fields)
    }

    /// Moves an entry to another group. This is not an edit: it does not touch history or `modified_at`.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::NotAllowed`] if the entry or the destination is deleted.
    pub fn move_entry(&mut self, id: EntryId, group: GroupId, now: Timestamp) -> Result<()> {
        self.move_entries(&[id], group, now)
    }

    /// Moves several entries to a group. Either all move or none do.
    ///
    /// # Errors
    /// As for [`Vault::move_entry`].
    pub fn move_entries(&mut self, ids: &[EntryId], group: GroupId, now: Timestamp) -> Result<()> {
        self.live_group(group)?;
        let mut indexes = Vec::with_capacity(ids.len());
        for id in ids {
            let index = self.entry_index(*id)?;
            if self.entries[index].deleted_at.is_some() {
                return Err(Error::NotAllowed("a deleted entry cannot be moved"));
            }
            indexes.push(index);
        }
        for index in indexes {
            self.entries[index].group = group;
        }
        self.touch(now);
        Ok(())
    }

    /// Stars or unstars an entry.
    ///
    /// # Errors
    /// [`Error::NotFound`].
    pub fn set_favourite(&mut self, id: EntryId, favourite: bool, now: Timestamp) -> Result<()> {
        let index = self.entry_index(id)?;
        self.entries[index].favourite = favourite;
        self.touch(now);
        Ok(())
    }

    /// Sets or clears an entry's colour (a palette slot from 0 to 15).
    ///
    /// # Errors
    /// [`Error::NotFound`], or [`Error::Invalid`] for a slot above 15.
    pub fn set_color(&mut self, id: EntryId, color: Option<u8>, now: Timestamp) -> Result<()> {
        if color.is_some_and(|c| c > MAX_COLOR_INDEX) {
            return Err(Error::Invalid("colour index out of range"));
        }
        let index = self.entry_index(id)?;
        self.entries[index].color = color;
        self.touch(now);
        Ok(())
    }

    /// Copies an entry (content, colour and attachments, but not history) into the same group.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::NotAllowed`] if the entry is deleted, [`Error::Limit`].
    pub fn duplicate_entry(&mut self, id: EntryId, now: Timestamp) -> Result<EntryId> {
        let index = self.entry_index(id)?;
        let source = &self.entries[index];
        if source.deleted_at.is_some() {
            return Err(Error::NotAllowed("a deleted entry cannot be duplicated"));
        }
        if self.entries.len() >= MAX_ENTRIES {
            return Err(Error::Limit("too many entries"));
        }
        let copy = Entry {
            id: EntryId::random()?,
            group: source.group,
            fields: source.fields.clone(),
            color: source.color,
            favourite: false,
            created_at: now,
            modified_at: now,
            password_changed_at: now,
            deleted_at: None,
            history: Vec::new(),
            attachments: source.attachments.clone(),
        };
        let new_id = copy.id;
        self.entries.push(copy);
        self.touch(now);
        Ok(new_id)
    }

    /// Adds a file to an entry.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::NotAllowed`] (entry deleted), [`Error::Limit`] (file too large or too
    /// many files), [`Error::Invalid`] (empty or duplicate name).
    pub fn add_attachment(
        &mut self,
        id: EntryId,
        name: &str,
        data: Vec<u8>,
        now: Timestamp,
    ) -> Result<()> {
        check_name(name)?;
        if data.len() > MAX_ATTACHMENT_LEN {
            return Err(Error::Limit("the attachment is too large"));
        }
        let index = self.entry_index(id)?;
        let entry = &mut self.entries[index];
        if entry.deleted_at.is_some() {
            return Err(Error::NotAllowed("a deleted entry cannot be changed"));
        }
        if entry.attachments.len() >= MAX_ATTACHMENTS {
            return Err(Error::Limit("too many attachments"));
        }
        if entry.attachments.iter().any(|a| a.name == name) {
            return Err(Error::Invalid(
                "an attachment with that name already exists",
            ));
        }
        entry.attachments.push(Attachment {
            name: name.to_owned(),
            data: SecretBytes::new(data),
        });
        entry.modified_at = now;
        self.touch(now);
        Ok(())
    }

    /// Removes a file from an entry.
    ///
    /// # Errors
    /// [`Error::NotFound`] if the entry or the file does not exist.
    pub fn remove_attachment(&mut self, id: EntryId, name: &str, now: Timestamp) -> Result<()> {
        let index = self.entry_index(id)?;
        let entry = &mut self.entries[index];
        let position = entry
            .attachments
            .iter()
            .position(|a| a.name == name)
            .ok_or(Error::NotFound("attachment"))?;
        entry.attachments.remove(position);
        entry.modified_at = now;
        self.touch(now);
        Ok(())
    }

    /// Moves entries to the recycle bin. Either all are deleted or none are.
    ///
    /// # Errors
    /// [`Error::NotFound`], or [`Error::NotAllowed`] if one is already deleted.
    pub fn delete_entries(&mut self, ids: &[EntryId], now: Timestamp) -> Result<()> {
        let mut indexes = Vec::with_capacity(ids.len());
        for id in ids {
            let index = self.entry_index(*id)?;
            if self.entries[index].deleted_at.is_some() {
                return Err(Error::NotAllowed(
                    "that entry is already in the recycle bin",
                ));
            }
            indexes.push(index);
        }
        for index in indexes {
            self.entries[index].deleted_at = Some(now);
        }
        self.touch(now);
        Ok(())
    }

    /// Moves one entry to the recycle bin.
    ///
    /// # Errors
    /// As for [`Vault::delete_entries`].
    pub fn delete_entry(&mut self, id: EntryId, now: Timestamp) -> Result<()> {
        self.delete_entries(&[id], now)
    }

    /// Brings an entry back from the recycle bin. If its group was deleted, that group (and its parents)
    /// is restored too.
    ///
    /// # Errors
    /// [`Error::NotFound`], or [`Error::NotAllowed`] if the entry is not deleted.
    pub fn restore_entry(&mut self, id: EntryId, now: Timestamp) -> Result<()> {
        let index = self.entry_index(id)?;
        if self.entries[index].deleted_at.is_none() {
            return Err(Error::NotAllowed("that entry is not in the recycle bin"));
        }
        self.entries[index].deleted_at = None;
        let group = self.entries[index].group;
        self.undelete_ancestors(group);
        self.touch(now);
        Ok(())
    }

    /// Permanently removes an entry.
    ///
    /// # Errors
    /// [`Error::NotFound`].
    pub fn purge_entry(&mut self, id: EntryId, now: Timestamp) -> Result<()> {
        let index = self.entry_index(id)?;
        self.entries.remove(index);
        self.touch(now);
        Ok(())
    }

    /// Permanently removes everything in the recycle bin that was deleted at or before `cutoff`.
    /// Returns how many entries and groups were removed.
    pub fn purge_deleted_before(&mut self, cutoff: Timestamp, now: Timestamp) -> usize {
        let doomed: HashSet<GroupId> = self
            .groups
            .iter()
            .filter(|g| g.deleted_at.is_some_and(|t| t <= cutoff))
            .map(|g| g.id)
            .collect();
        let before = self.entries.len() + self.groups.len();
        self.entries
            .retain(|e| !(e.deleted_at.is_some_and(|t| t <= cutoff) || doomed.contains(&e.group)));
        self.groups.retain(|g| !doomed.contains(&g.id));
        let removed = before - (self.entries.len() + self.groups.len());
        if removed > 0 {
            self.touch(now);
        }
        removed
    }

    /// Removes recycle-bin items older than the vault's retention setting. Does nothing if retention is
    /// `0` (keep forever). Returns how many entries and groups were removed.
    pub fn purge_expired_deleted(&mut self, now: Timestamp) -> usize {
        match self.settings.recycle_bin_retention_days {
            0 => 0,
            days => self.purge_deleted_before(now - i64::from(days) * SECONDS_PER_DAY, now),
        }
    }

    /// Permanently removes everything in the recycle bin. Returns how many items were removed.
    pub fn empty_recycle_bin(&mut self, now: Timestamp) -> usize {
        self.purge_deleted_before(Timestamp::MAX, now)
    }
}

// ---------------------------------------------------------------------------------------------
// Bulk insertion (for importers) and validation
// ---------------------------------------------------------------------------------------------

impl Vault {
    /// Inserts a group exactly as given, keeping its identifier and deletion mark. For importers; normal
    /// code should use [`Vault::add_group`].
    ///
    /// # Errors
    /// [`Error::Invalid`] for a duplicate identifier, a missing parent or a bad name; [`Error::Limit`].
    pub fn insert_group(&mut self, group: Group) -> Result<()> {
        check_name(&group.name)?;
        if self.groups.len() >= MAX_GROUPS {
            return Err(Error::Limit("too many groups"));
        }
        if self.group(group.id).is_some() {
            return Err(Error::Invalid("duplicate group id"));
        }
        let parent = group
            .parent
            .ok_or(Error::Invalid("only the root group has no parent"))?;
        if self.group(parent).is_none() {
            return Err(Error::Invalid("the parent group does not exist"));
        }
        self.groups.push(group);
        self.revision += 1;
        Ok(())
    }

    /// Inserts an entry exactly as given, keeping its identifier, times and history. For importers;
    /// normal code should use [`Vault::add_entry`].
    ///
    /// # Errors
    /// [`Error::Invalid`] for a duplicate identifier or a missing group; [`Error::Limit`]; or any
    /// validation error from the entry.
    pub fn insert_entry(&mut self, entry: Entry) -> Result<()> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err(Error::Limit("too many entries"));
        }
        if self.entry(entry.id).is_some() {
            return Err(Error::Invalid("duplicate entry id"));
        }
        if self.group(entry.group).is_none() {
            return Err(Error::Invalid("the entry's group does not exist"));
        }
        entry.validate(self.settings.history_max_versions as usize)?;
        self.entries.push(entry);
        self.revision += 1;
        Ok(())
    }

    /// Checks every rule of the data model. Runs automatically when a vault is loaded or saved.
    ///
    /// # Errors
    /// The first problem found, as [`Error::Invalid`], [`Error::Limit`], [`Error::UnsupportedSchema`] or
    /// [`Error::Totp`].
    pub fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA_VERSION {
            return Err(Error::UnsupportedSchema(self.schema));
        }
        check_name(&self.name)?;
        self.settings.validate()?;
        if self.groups.len() > MAX_GROUPS {
            return Err(Error::Limit("too many groups"));
        }
        if self.entries.len() > MAX_ENTRIES {
            return Err(Error::Limit("too many entries"));
        }

        let mut by_id: HashMap<GroupId, &Group> = HashMap::with_capacity(self.groups.len());
        for group in &self.groups {
            check_name(&group.name)?;
            if by_id.insert(group.id, group).is_some() {
                return Err(Error::Invalid("duplicate group id"));
            }
        }
        let root = by_id
            .get(&self.root)
            .ok_or(Error::Invalid("the root group is missing"))?;
        if root.parent.is_some() {
            return Err(Error::Invalid("the root group has a parent"));
        }
        if root.deleted_at.is_some() {
            return Err(Error::Invalid("the root group is deleted"));
        }
        for group in &self.groups {
            let Some(parent_id) = group.parent else {
                if group.id != self.root {
                    return Err(Error::Invalid("a group other than the root has no parent"));
                }
                continue;
            };
            let parent = by_id
                .get(&parent_id)
                .ok_or(Error::Invalid("a group's parent does not exist"))?;
            if group.deleted_at.is_none() && parent.deleted_at.is_some() {
                return Err(Error::Invalid("a live group is inside a deleted group"));
            }
            // Walk up to the root; a cycle or an excessive depth never reaches it in time.
            let mut current = group;
            let mut depth = 1;
            while let Some(next) = current.parent {
                depth += 1;
                if depth > MAX_GROUP_DEPTH {
                    return Err(Error::Invalid(
                        "groups are nested too deeply or form a loop",
                    ));
                }
                current = by_id
                    .get(&next)
                    .ok_or(Error::Invalid("a group's parent does not exist"))?;
            }
            if current.id != self.root {
                return Err(Error::Invalid("a group is not connected to the root"));
            }
        }

        let history_limit = self.settings.history_max_versions as usize;
        let mut seen = HashSet::with_capacity(self.entries.len());
        for entry in &self.entries {
            if !seen.insert(entry.id) {
                return Err(Error::Invalid("duplicate entry id"));
            }
            let group = by_id
                .get(&entry.group)
                .ok_or(Error::Invalid("an entry's group does not exist"))?;
            if entry.deleted_at.is_none() && group.deleted_at.is_some() {
                return Err(Error::Invalid("a live entry is inside a deleted group"));
            }
            entry.validate(history_limit)?;
        }
        Ok(())
    }
}
