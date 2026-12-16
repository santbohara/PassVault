//! Turns a parsed KeePass database into a PassVault vault.

use std::{collections::HashMap, fmt};

use chrono::NaiveDateTime;
use keepass::{
    Database,
    db::{EntryRef, GroupId as KpGroupId, Times, Value, fields},
};
use vault_core::{
    Attachment, CustomField, Entry, EntryId, Fields, Group, GroupId, Secret, SecretBytes,
    Timestamp, Totp, Vault, Version,
    limits::{
        MAX_ATTACHMENT_LEN, MAX_ATTACHMENTS, MAX_GROUP_DEPTH, MAX_HISTORY, MAX_NAME_LEN,
        MAX_TAG_LEN, MAX_TAGS,
    },
    totp::Algorithm,
};

use crate::{Imported, Result};

/// One thing that could not be imported, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// What it was, for example `entry "Bank"` or `attachment "scan.pdf" of "Passport"`.
    pub what: String,
    /// Why it was left out.
    pub reason: String,
}

/// A summary of an import.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportReport {
    /// The KeePass file version, as `(major, minor)`: `(3, 1)` or `(4, 0)`.
    pub kdbx_version: (u16, u16),
    /// Groups imported, not counting the root or the recycle bin.
    pub groups: usize,
    /// Entries imported, including those in the recycle bin.
    pub entries: usize,
    /// Of those, groups that were in KeePass's recycle bin.
    pub deleted_groups: usize,
    /// Of those, entries that were in KeePass's recycle bin.
    pub deleted_entries: usize,
    /// Earlier versions of entries kept.
    pub history_versions: usize,
    /// Earlier versions dropped because an entry had more than PassVault keeps.
    pub history_dropped: usize,
    /// Attachments imported.
    pub attachments: usize,
    /// Entries that now have a working one-time-password generator.
    pub totp: usize,
    /// One-time-password settings in a form PassVault cannot use; they were kept as custom fields.
    pub totp_kept_as_text: usize,
    /// Groups moved up because they were nested deeper than PassVault allows.
    pub flattened_groups: usize,
    /// Tags that were shortened, merged or dropped to fit PassVault's rules.
    pub tags_adjusted: usize,
    /// Entries with auto-type settings, which PassVault does not import.
    pub autotype_entries: usize,
    /// Entries with a custom icon, which PassVault does not import.
    pub custom_icon_entries: usize,
    /// Entries with custom colours, which PassVault does not import.
    pub coloured_entries: usize,
    /// A KDBX 3 file without the checksum KeePass normally stores. The format cannot otherwise notice a
    /// damaged header, which would scramble every password without an error, so spot-check a few entries.
    pub header_unverified: bool,
    /// Things that could not be imported at all.
    pub skipped: Vec<Skipped>,
}

/// "1 entry", "3 entries".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl fmt::Display for ImportReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let live_entries = self.entries - self.deleted_entries;
        writeln!(
            f,
            "KeePass {}.{} database",
            self.kdbx_version.0, self.kdbx_version.1
        )?;
        writeln!(
            f,
            "  {} and {}",
            counted(live_entries, "entry", "entries"),
            counted(self.groups - self.deleted_groups, "group", "groups")
        )?;
        if self.deleted_entries + self.deleted_groups > 0 {
            writeln!(
                f,
                "  {} and {} from the recycle bin (restorable)",
                counted(self.deleted_entries, "entry", "entries"),
                counted(self.deleted_groups, "group", "groups")
            )?;
        }
        writeln!(
            f,
            "  {}, {}, {}",
            counted(self.history_versions, "history version", "history versions"),
            counted(self.attachments, "attachment", "attachments"),
            counted(
                self.totp,
                "one-time-password generator",
                "one-time-password generators"
            )
        )?;
        // (how many, wording for one, wording for several)
        let notes = [
            (
                self.history_dropped,
                "older history version dropped (too many)",
                "older history versions dropped (too many)",
            ),
            (
                self.totp_kept_as_text,
                "one-time-password setting kept as a plain custom field",
                "one-time-password settings kept as plain custom fields",
            ),
            (
                self.flattened_groups,
                "group moved up (nested too deeply)",
                "groups moved up (nested too deeply)",
            ),
            (
                self.tags_adjusted,
                "tag adjusted to fit",
                "tags adjusted to fit",
            ),
            (
                self.autotype_entries,
                "entry with auto-type settings (not imported)",
                "entries with auto-type settings (not imported)",
            ),
            (
                self.custom_icon_entries,
                "entry with a custom icon (not imported)",
                "entries with custom icons (not imported)",
            ),
            (
                self.coloured_entries,
                "entry with custom colours (not imported)",
                "entries with custom colours (not imported)",
            ),
        ];
        for (count, one, many) in notes {
            if count > 0 {
                writeln!(f, "  note: {}", counted(count, one, many))?;
            }
        }
        if self.header_unverified {
            writeln!(
                f,
                "  warning: this file has no header checksum, so damage to it could not be ruled out; \
                 check that a few passwords are right"
            )?;
        }
        for item in &self.skipped {
            writeln!(f, "  SKIPPED {}: {}", item.what, item.reason)?;
        }
        Ok(())
    }
}

fn unix(time: Option<NaiveDateTime>) -> Option<Timestamp> {
    time.map(|t| t.and_utc().timestamp())
}

/// Shortens `text` to at most `max_bytes`, never cutting a character in half.
pub(crate) fn truncate(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_owned()
}

/// Where a group's contents belong.
#[derive(Clone, Copy)]
enum Place {
    /// An ordinary group.
    Live,
    /// KeePass's recycle bin itself: each thing directly inside it was deleted at its own time.
    Bin,
    /// Inside something deleted at this time.
    Deleted(Timestamp),
}

impl Place {
    /// When something with these `times` counts as deleted. Directly inside the bin, that is when it
    /// was moved there; deeper down, it is when the group it sits in was deleted.
    fn deleted_at(self, times: &Times, now: Timestamp) -> Option<Timestamp> {
        match self {
            Self::Live => None,
            Self::Bin => Some(
                unix(times.location_changed)
                    .or(unix(times.last_modification))
                    .unwrap_or(now),
            ),
            Self::Deleted(at) => Some(at),
        }
    }
}

/// A KeePass group whose PassVault counterpart exists and whose contents are still to be copied.
struct Frame {
    source: KpGroupId,
    target: GroupId,
    depth: usize,
    place: Place,
}

pub(crate) fn convert(database: &Database, now: Timestamp) -> Result<Imported> {
    let name = database
        .meta
        .database_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map_or_else(
            || "Imported from KeePass".to_owned(),
            |n| truncate(n, MAX_NAME_LEN),
        );
    let mut vault = Vault::new(&name, now)?;
    let mut report = ImportReport::default();
    let bin = database.recycle_bin().map(|group| group.id());

    let mut stack = vec![Frame {
        source: database.root().id(),
        target: vault.root(),
        depth: 1,
        place: Place::Live,
    }];
    while let Some(frame) = stack.pop() {
        let Some(source) = database.group(frame.source) else {
            continue;
        };

        // Entries first, in file order.
        for entry in source.entries() {
            let deleted_at = frame.place.deleted_at(&entry.times, now);
            import_entry(
                &mut vault,
                &mut report,
                &entry,
                frame.target,
                deleted_at,
                now,
            )?;
        }

        // Then groups, pushed in reverse so that they come off the stack in file order.
        let children: Vec<KpGroupId> = source.groups().map(|child| child.id()).collect();
        for child_id in children.into_iter().rev() {
            let Some(child) = database.group(child_id) else {
                continue;
            };

            if matches!(frame.place, Place::Live) && Some(child_id) == bin {
                // The recycle bin is not a group here; what is in it is marked deleted instead.
                stack.push(Frame {
                    source: child_id,
                    target: frame.target,
                    depth: frame.depth,
                    place: Place::Bin,
                });
                continue;
            }
            if frame.depth >= MAX_GROUP_DEPTH {
                // Too deep to nest any further: its contents join the group above.
                report.flattened_groups += 1;
                stack.push(Frame {
                    source: child_id,
                    target: frame.target,
                    depth: frame.depth,
                    place: frame.place,
                });
                continue;
            }
            let deleted_at = frame.place.deleted_at(&child.times, now);
            let group_name = {
                let trimmed = child.name.trim();
                if trimmed.is_empty() {
                    "(unnamed)".to_owned()
                } else {
                    truncate(trimmed, MAX_NAME_LEN)
                }
            };
            let id = GroupId::random()?;
            vault.insert_group(Group {
                id,
                parent: Some(frame.target),
                name: group_name,
                deleted_at,
            })?;
            report.groups += 1;
            if deleted_at.is_some() {
                report.deleted_groups += 1;
            }
            let place = deleted_at.map_or(Place::Live, Place::Deleted);
            stack.push(Frame {
                source: child_id,
                target: id,
                depth: frame.depth + 1,
                place,
            });
        }
    }
    Ok(Imported { vault, report })
}

/// Reads a field of an entry as text, whether or not KeePass marks it protected.
fn text<'a>(map: &'a HashMap<String, Value<String>>, key: &str) -> &'a str {
    map.get(key).map_or("", |value| value.as_str())
}

/// The names of the fields the older `TrayTOTP` plug-in writes.
const TIME_OTP_KEYS: [&str; 4] = [
    "TimeOtp-Secret-Base32",
    "TimeOtp-Length",
    "TimeOtp-Period",
    "TimeOtp-Algorithm",
];

fn tray_totp(map: &HashMap<String, Value<String>>) -> Option<Totp> {
    let secret = map.get("TimeOtp-Secret-Base32")?.trim();
    let mut totp = Totp::from_base32(secret).ok()?;
    if let Some(digits) = map.get("TimeOtp-Length") {
        totp.digits = digits.trim().parse().ok()?;
    }
    if let Some(period) = map.get("TimeOtp-Period") {
        totp.period = period.trim().parse().ok()?;
    }
    totp.algorithm = match map
        .get("TimeOtp-Algorithm")
        .map(|v| v.trim().to_ascii_uppercase())
        .as_deref()
    {
        None | Some("" | "HMAC-SHA-1") => Algorithm::Sha1,
        Some("HMAC-SHA-256") => Algorithm::Sha256,
        Some("HMAC-SHA-512") => Algorithm::Sha512,
        Some(_) => return None,
    };
    totp.validate().ok()?;
    Some(totp)
}

/// Brings tags within PassVault's rules: trimmed, not empty, not too long, no repeats, not too many.
fn clean_tags(tags: &[String], report: &mut ImportReport) -> Vec<String> {
    let (cleaned, adjusted) = clean_tags_counted(tags);
    report.tags_adjusted += adjusted;
    cleaned
}

/// [`clean_tags`] for callers with their own report: the tags that fit, and how many had to be changed
/// or dropped.
pub(crate) fn clean_tags_counted(tags: &[String]) -> (Vec<String>, usize) {
    let mut cleaned: Vec<String> = Vec::new();
    let mut adjusted = 0;
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            continue;
        }
        let short = truncate(tag, MAX_TAG_LEN);
        if short.len() != tag.len() {
            adjusted += 1;
        }
        if cleaned
            .iter()
            .any(|existing| existing.to_lowercase() == short.to_lowercase())
            || cleaned.len() >= MAX_TAGS
        {
            adjusted += 1;
            continue;
        }
        cleaned.push(short);
    }
    (cleaned, adjusted)
}

/// Converts the fields of one state of an entry (the current one, or one from its history).
fn fields_of(
    map: &HashMap<String, Value<String>>,
    tags: &[String],
    expires_at: Option<Timestamp>,
    report: &mut ImportReport,
) -> Fields {
    let mut consumed: Vec<&str> = Vec::new();
    let mut totp = None;
    let otp = text(map, fields::OTP).trim();
    if !otp.is_empty() {
        if let Ok(parsed) = Totp::from_uri(otp) {
            totp = Some(parsed);
            consumed.push(fields::OTP);
            report.totp += 1;
        } else {
            report.totp_kept_as_text += 1;
        }
    }
    if totp.is_none()
        && let Some(parsed) = tray_totp(map)
    {
        totp = Some(parsed);
        consumed.extend(TIME_OTP_KEYS);
        report.totp += 1;
    }

    let mut custom: Vec<CustomField> = map
        .iter()
        .filter(|(key, _)| {
            !fields::KNOWN_FIELDS.contains(&key.as_str()) && !consumed.contains(&key.as_str())
        })
        .map(|(key, value)| CustomField {
            name: if key.is_empty() {
                "(unnamed field)".to_owned()
            } else {
                key.clone()
            },
            value: Secret::new(value.as_str()),
            protected: matches!(value, Value::Protected(_)),
        })
        .collect();
    custom.sort_by(|a, b| a.name.cmp(&b.name));

    Fields {
        title: text(map, fields::TITLE).to_owned(),
        username: text(map, fields::USERNAME).to_owned(),
        password: Secret::new(text(map, fields::PASSWORD)),
        url: text(map, fields::URL).to_owned(),
        notes: text(map, fields::NOTES).to_owned(),
        tags: clean_tags(tags, report),
        custom,
        totp,
        expires_at,
    }
}

fn expiry_of(times: &keepass::db::Times) -> Option<Timestamp> {
    (times.expires == Some(true)).then(|| times.expiry.and_utc().timestamp())
}

/// When the current password was set. KeePass does not record this, so it is worked out from history:
/// the edit that produced the oldest of the latest run of versions holding the current password.
/// `versions` are oldest first.
fn password_changed_at(
    password: &str,
    created: Timestamp,
    modified: Timestamp,
    versions: &[(Timestamp, Fields)],
) -> Timestamp {
    let mut oldest_with_it = None;
    for (at, fields) in versions.iter().rev() {
        if fields.password.expose() == password {
            oldest_with_it = Some(*at);
        } else {
            // An earlier password was replaced by the one in `oldest_with_it`, or by the current state.
            return oldest_with_it.unwrap_or(modified);
        }
    }
    created
}

/// The earlier states of an entry, oldest first, with the time each was saved.
fn history_of(entry: &EntryRef<'_>, created_at: Timestamp) -> Vec<(Timestamp, Fields)> {
    // Fields of old versions are converted like any other, but what they would count (one-time codes,
    // adjusted tags) belongs to the entry's current state only.
    let mut ignored = ImportReport::default();
    let mut versions: Vec<(Timestamp, Fields)> = entry
        .history
        .as_ref()
        .map(|history| history.get_entries().iter())
        .into_iter()
        .flatten()
        .map(|old| {
            let at = unix(old.times.last_modification).unwrap_or(created_at);
            let fields = fields_of(&old.fields, &old.tags, expiry_of(&old.times), &mut ignored);
            (at, fields)
        })
        .collect();
    versions.sort_by_key(|(at, _)| *at);
    versions
}

/// The attachments of an entry, by name so that the result does not depend on hash order. Ones that do
/// not fit PassVault's limits are reported rather than imported.
fn attachments_of(entry: &EntryRef<'_>, title: &str, tally: &mut ImportReport) -> Vec<Attachment> {
    let mut named: Vec<_> = entry.attachments_named().collect();
    named.sort_by(|a, b| a.0.cmp(b.0));
    let mut attachments = Vec::new();
    for (name, attachment) in named {
        let name = if name.trim().is_empty() {
            "attachment".to_owned()
        } else {
            name.to_owned()
        };
        let reason = if attachments.len() >= MAX_ATTACHMENTS {
            Some("an entry can hold only a limited number of attachments")
        } else if attachment.data.len() > MAX_ATTACHMENT_LEN {
            Some("the attachment is larger than PassVault allows")
        } else {
            None
        };
        match reason {
            Some(reason) => tally.skipped.push(Skipped {
                what: format!("attachment \"{name}\" of \"{title}\""),
                reason: reason.to_owned(),
            }),
            None => attachments.push(Attachment {
                name,
                data: SecretBytes::new(attachment.data.to_vec()),
            }),
        }
    }
    attachments
}

/// Counts what an entry had that PassVault does not import.
fn count_unimported(entry: &EntryRef<'_>, tally: &mut ImportReport) {
    // Many files carry an empty sequence on every entry; only real settings count.
    let has_autotype = |a: &keepass::db::AutoType| {
        a.default_sequence
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || a.associations
                .iter()
                .any(|x| !x.sequence.trim().is_empty() || !x.window.trim().is_empty())
    };
    if entry.autotype.as_ref().is_some_and(has_autotype) {
        tally.autotype_entries += 1;
    }
    if entry.custom_icon().is_some() {
        tally.custom_icon_entries += 1;
    }
    if entry.foreground_color.is_some() || entry.background_color.is_some() {
        tally.coloured_entries += 1;
    }
}

fn import_entry(
    vault: &mut Vault,
    report: &mut ImportReport,
    entry: &EntryRef<'_>,
    group: GroupId,
    deleted_at: Option<Timestamp>,
    now: Timestamp,
) -> Result<()> {
    let mut tally = ImportReport::default();
    let created_at = unix(entry.times.creation).unwrap_or(now);
    let modified_at = unix(entry.times.last_modification).unwrap_or(created_at);
    let fields = fields_of(
        &entry.fields,
        &entry.tags,
        expiry_of(&entry.times),
        &mut tally,
    );
    let title = fields.title.clone();

    let mut versions = history_of(entry, created_at);
    let password_changed_at =
        password_changed_at(fields.password.expose(), created_at, modified_at, &versions);
    if versions.len() > MAX_HISTORY {
        let excess = versions.len() - MAX_HISTORY;
        versions.drain(..excess);
        tally.history_dropped += excess;
    }
    let attachments = attachments_of(entry, &title, &mut tally);
    count_unimported(entry, &mut tally);

    let imported = Entry {
        id: EntryId::random()?,
        group,
        fields,
        color: None,
        favourite: false,
        created_at,
        modified_at,
        password_changed_at,
        deleted_at,
        history: versions
            .into_iter()
            .map(|(at, fields)| Version { at, fields })
            .collect(),
        attachments,
    };
    let (history_versions, attachment_count) = (imported.history.len(), imported.attachments.len());
    match vault.insert_entry(imported) {
        Ok(()) => {
            report.entries += 1;
            report.deleted_entries += usize::from(deleted_at.is_some());
            report.history_versions += history_versions;
            report.attachments += attachment_count;
            report.merge_counts(&tally);
        }
        Err(error) => {
            // Everything counted for this entry went with it; only the loss itself is reported.
            report.skipped.push(Skipped {
                what: format!("entry \"{title}\""),
                reason: error.to_string(),
            });
            report.skipped.extend(tally.skipped);
        }
    }
    Ok(())
}

impl ImportReport {
    /// Adds the per-entry tallies of one imported entry.
    fn merge_counts(&mut self, other: &Self) {
        self.history_dropped += other.history_dropped;
        self.totp += other.totp;
        self.totp_kept_as_text += other.totp_kept_as_text;
        self.tags_adjusted += other.tags_adjusted;
        self.autotype_entries += other.autotype_entries;
        self.custom_icon_entries += other.custom_icon_entries;
        self.coloured_entries += other.coloured_entries;
        self.skipped.extend(other.skipped.iter().cloned());
    }
}
