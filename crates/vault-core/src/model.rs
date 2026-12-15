//! The plain data types of a vault: groups, entries and their parts.
//!
//! These types only describe data and know how to check themselves. Changing a vault goes through the
//! methods on [`crate::vault::Vault`], which keep history, timestamps and the tree consistent.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    ids::{EntryId, GroupId},
    limits::{
        MAX_ATTACHMENT_LEN, MAX_ATTACHMENTS, MAX_COLOR_INDEX, MAX_CUSTOM_FIELDS, MAX_FIELD_LEN,
        MAX_NAME_LEN, MAX_NOTES_LEN, MAX_TAG_LEN, MAX_TAGS,
    },
    secret::{Secret, SecretBytes},
    totp::Totp,
};

/// Seconds since 1970-01-01 00:00:00 UTC.
pub type Timestamp = i64;

// The signature is fixed by serde's `skip_serializing_if`, which passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// An extra named field on an entry (a security question, an account number, a PIN...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomField {
    /// The field's name, unique within the entry.
    pub name: String,
    /// The field's value.
    pub value: Secret,
    /// Whether the interface should mask the value like a password.
    #[serde(default, skip_serializing_if = "is_false")]
    pub protected: bool,
}

/// The editable content of an entry. Every change to it is remembered in the entry's history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    /// Display name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Login name or e-mail address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    /// The password.
    #[serde(default, skip_serializing_if = "Secret::is_empty")]
    pub password: Secret,
    /// Address of the site or service.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Free-form notes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Labels for grouping across folders.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Extra named fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomField>,
    /// Two-factor code generator, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<Totp>,
    /// When the credentials stop being valid, if they expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
}

impl Fields {
    /// Checks every field against the size limits and the data-model rules.
    ///
    /// # Errors
    /// [`Error::Limit`] for something too long or too many, [`Error::Invalid`] for a broken rule
    /// (for example, two custom fields with the same name), [`Error::Totp`] for bad TOTP settings.
    pub fn validate(&self) -> Result<()> {
        if self.title.len() > MAX_NAME_LEN {
            return Err(Error::Limit("title is too long"));
        }
        if self.username.len() > MAX_FIELD_LEN
            || self.password.len() > MAX_FIELD_LEN
            || self.url.len() > MAX_FIELD_LEN
        {
            return Err(Error::Limit("username, password or address is too long"));
        }
        if self.notes.len() > MAX_NOTES_LEN {
            return Err(Error::Limit("notes are too long"));
        }
        if self.tags.len() > MAX_TAGS {
            return Err(Error::Limit("too many tags"));
        }
        let mut seen_tags = HashSet::new();
        for tag in &self.tags {
            if tag.is_empty() || tag.len() > MAX_TAG_LEN {
                return Err(Error::Invalid("a tag is empty or too long"));
            }
            if !seen_tags.insert(tag.to_lowercase()) {
                return Err(Error::Invalid("duplicate tag"));
            }
        }
        if self.custom.len() > MAX_CUSTOM_FIELDS {
            return Err(Error::Limit("too many custom fields"));
        }
        let mut seen_names = HashSet::new();
        for field in &self.custom {
            if field.name.is_empty() || field.name.len() > MAX_NAME_LEN {
                return Err(Error::Invalid("a custom field name is empty or too long"));
            }
            if field.value.len() > MAX_FIELD_LEN {
                return Err(Error::Limit("a custom field value is too long"));
            }
            if !seen_names.insert(field.name.as_str()) {
                return Err(Error::Invalid("duplicate custom field name"));
            }
        }
        if let Some(totp) = &self.totp {
            totp.validate()?;
        }
        Ok(())
    }
}

/// A file stored inside an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    /// File name, unique within the entry.
    pub name: String,
    /// The file's bytes.
    pub data: SecretBytes,
}

/// An earlier state of an entry's [`Fields`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    /// When this state was last saved (the entry's `modified_at` at that time).
    pub at: Timestamp,
    /// The content as it was.
    pub fields: Fields,
}

/// One saved item: a login, a note, a card...
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Stable identifier.
    pub id: EntryId,
    /// The group that contains this entry.
    pub group: GroupId,
    /// The editable content.
    #[serde(default)]
    pub fields: Fields,
    /// Colour palette slot (0 to 15), if the entry has a colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// Whether the entry is starred.
    #[serde(default, skip_serializing_if = "is_false")]
    pub favourite: bool,
    /// When the entry was created.
    pub created_at: Timestamp,
    /// When the content last changed.
    pub modified_at: Timestamp,
    /// When the password last changed (for "old password" checks).
    pub password_changed_at: Timestamp,
    /// If set, the entry is in the recycle bin since this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<Timestamp>,
    /// Earlier versions of `fields`, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Version>,
    /// Files stored with the entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl Entry {
    /// Whether the entry is in the recycle bin.
    #[must_use]
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub(crate) fn validate(&self, history_limit: usize) -> Result<()> {
        self.fields.validate()?;
        if self.color.is_some_and(|c| c > MAX_COLOR_INDEX) {
            return Err(Error::Invalid("colour index out of range"));
        }
        if self.history.len() > history_limit.max(crate::limits::MAX_HISTORY) {
            return Err(Error::Limit("too many history versions"));
        }
        for version in &self.history {
            version.fields.validate()?;
        }
        if self.attachments.len() > MAX_ATTACHMENTS {
            return Err(Error::Limit("too many attachments"));
        }
        let mut seen = HashSet::new();
        for attachment in &self.attachments {
            if attachment.name.is_empty() || attachment.name.len() > MAX_NAME_LEN {
                return Err(Error::Invalid("an attachment name is empty or too long"));
            }
            if attachment.data.len() > MAX_ATTACHMENT_LEN {
                return Err(Error::Limit("an attachment is too large"));
            }
            if !seen.insert(attachment.name.as_str()) {
                return Err(Error::Invalid("duplicate attachment name"));
            }
        }
        Ok(())
    }
}

/// A folder. Groups form a tree under the vault's root group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Stable identifier.
    pub id: GroupId,
    /// The containing group; `None` only for the root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<GroupId>,
    /// Display name.
    pub name: String,
    /// If set, the group is in the recycle bin since this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<Timestamp>,
}

/// Preferences that travel with the vault file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Days a deleted item stays in the recycle bin before it may be purged. `0` keeps it forever.
    #[serde(default = "default_retention")]
    pub recycle_bin_retention_days: u32,
    /// Most history versions kept per entry. `0` turns history off.
    #[serde(default = "default_history")]
    pub history_max_versions: u32,
}

const fn default_retention() -> u32 {
    30
}

const fn default_history() -> u32 {
    10
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recycle_bin_retention_days: default_retention(),
            history_max_versions: default_history(),
        }
    }
}

impl Settings {
    pub(crate) fn validate(self) -> Result<()> {
        if usize::try_from(self.history_max_versions)
            .map_or(true, |n| n > crate::limits::MAX_HISTORY)
        {
            return Err(Error::Limit(
                "history_max_versions is above the supported maximum",
            ));
        }
        Ok(())
    }
}
