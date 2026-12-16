//! Imports a spreadsheet-style text file (CSV) into a PassVault [`Vault`].
//!
//! Two steps, so that a person can check the result before anything is created:
//!
//! 1. [`CsvTable::parse`] reads the text and [`CsvTable::guess_mapping`] guesses what each column holds
//!    from its heading (the exports of Chrome, Edge, Firefox, Bitwarden, LastPass, 1Password, KeePass and
//!    KeePassXC are recognised).
//! 2. [`CsvTable::import`] builds the vault from the columns as the person finally chose them.
//!
//! A CSV file holds every password in the clear, so the text of the table is wiped from memory when the
//! table is dropped. There is no parser dependency: the format is small, the reader here has fixed
//! limits, and it is fuzzed.
//!
//! The reader is forgiving about the things real exports get wrong (a byte-order mark, `;` or tab instead
//! of `,`, rows with too few or too many cells, a quote in the middle of an unquoted value) and strict
//! about the things that would silently swallow data (text that is not UTF-8, a quoted value that is
//! never closed).

use std::collections::{HashMap, HashSet};

use vault_core::{
    CustomField, Fields, GroupId, Secret, Timestamp, Totp, Vault,
    limits::{MAX_CUSTOM_FIELDS, MAX_ENTRIES, MAX_NAME_LEN},
};
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    convert::{Skipped, clean_tags_counted, truncate},
};

/// The largest CSV file that is read (64 MiB).
pub const MAX_CSV_LEN: usize = 64 << 20;
/// More columns than this are not read: no export of passwords has anywhere near so many.
const MAX_COLUMNS: usize = 256;
/// One row is the heading.
const MAX_ROWS: usize = MAX_ENTRIES + 1;
/// Bounds the memory the table can take however the file is shaped.
const MAX_CELLS: usize = 6_000_000;
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// What a column of a CSV file becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CsvField {
    /// Not imported.
    Skip,
    /// The entry's title.
    Title,
    /// The user name.
    Username,
    /// The password.
    Password,
    /// The address of the site.
    Url,
    /// Notes.
    Notes,
    /// The group (folder). Nested groups may be written as `Work/Cloud`.
    Group,
    /// Tags, separated by commas or semicolons.
    Tags,
    /// A one-time-password secret, or an `otpauth://` address.
    Totp,
    /// Kept as a custom field named after the column heading.
    Custom,
}

impl CsvField {
    /// Every choice, in the order a list should show them.
    pub const ALL: [Self; 10] = [
        Self::Skip,
        Self::Title,
        Self::Username,
        Self::Password,
        Self::Url,
        Self::Notes,
        Self::Group,
        Self::Tags,
        Self::Totp,
        Self::Custom,
    ];

    /// The words to show for this choice.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Skip => "Skip",
            Self::Title => "Title",
            Self::Username => "User name",
            Self::Password => "Password",
            Self::Url => "Address",
            Self::Notes => "Notes",
            Self::Group => "Group",
            Self::Tags => "Tags",
            Self::Totp => "One-time code",
            Self::Custom => "Custom field",
        }
    }

    /// Whether an entry has only one of these, so that only one column can supply it.
    #[must_use]
    pub const fn is_single(self) -> bool {
        !matches!(self, Self::Skip | Self::Custom)
    }
}

/// Headings of known exports, in lower case, and what they hold. Anything else becomes a custom field.
const KNOWN: &[(&str, CsvField)] = &[
    ("title", CsvField::Title),
    ("name", CsvField::Title),
    ("account", CsvField::Title),
    ("account name", CsvField::Title),
    ("entry", CsvField::Title),
    ("username", CsvField::Username),
    ("user name", CsvField::Username),
    ("user", CsvField::Username),
    ("login", CsvField::Username),
    ("login name", CsvField::Username),
    ("login_username", CsvField::Username),
    ("password", CsvField::Password),
    ("pass", CsvField::Password),
    ("pwd", CsvField::Password),
    ("login_password", CsvField::Password),
    ("url", CsvField::Url),
    ("web site", CsvField::Url),
    ("website", CsvField::Url),
    ("web address", CsvField::Url),
    ("address", CsvField::Url),
    ("uri", CsvField::Url),
    ("login_uri", CsvField::Url),
    ("notes", CsvField::Notes),
    ("note", CsvField::Notes),
    ("comments", CsvField::Notes),
    ("comment", CsvField::Notes),
    ("extra", CsvField::Notes),
    ("memo", CsvField::Notes),
    ("group", CsvField::Group),
    ("grouping", CsvField::Group),
    ("folder", CsvField::Group),
    ("category", CsvField::Group),
    ("tags", CsvField::Tags),
    ("tag", CsvField::Tags),
    ("totp", CsvField::Totp),
    ("login_totp", CsvField::Totp),
    ("otp", CsvField::Totp),
    ("otpauth", CsvField::Totp),
    ("one-time password", CsvField::Totp),
    // Bookkeeping of the program that wrote the file.
    ("guid", CsvField::Skip),
    ("id", CsvField::Skip),
    ("httprealm", CsvField::Skip),
    ("formactionorigin", CsvField::Skip),
    ("timecreated", CsvField::Skip),
    ("timelastused", CsvField::Skip),
    ("timepasswordchanged", CsvField::Skip),
    ("type", CsvField::Skip),
    ("reprompt", CsvField::Skip),
    ("favorite", CsvField::Skip),
    ("fav", CsvField::Skip),
    ("archived", CsvField::Skip),
    ("icon", CsvField::Skip),
    ("created", CsvField::Skip),
    ("last modified", CsvField::Skip),
];

/// The text of a CSV file, split into rows and cells.
///
/// The first row is the heading. `Debug` shows only the size.
pub struct CsvTable {
    /// All cells' text, one after another.
    text: Zeroizing<String>,
    /// Start and end of every stored cell in `text`, row after row.
    cells: Vec<(u32, u32)>,
    /// For each row, where its cells end in `cells`.
    row_ends: Vec<u32>,
    /// The number of columns: the number of cells in the heading.
    width: usize,
}

impl core::fmt::Debug for CsvTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CsvTable")
            .field("columns", &self.width)
            .field("rows", &self.rows())
            .finish_non_exhaustive()
    }
}

/// Collects cells while the text is read.
struct Builder {
    text: Zeroizing<String>,
    cells: Vec<(u32, u32)>,
    row_ends: Vec<u32>,
    /// Where the current cell's text starts in `text`.
    field_start: usize,
    /// Cells finished in the current row, including those beyond `MAX_COLUMNS` that are not kept.
    row_cells: usize,
    /// The current cell was opened with a quote.
    quoted: bool,
    in_quotes: bool,
}

impl Builder {
    fn at_field_start(&self) -> bool {
        self.text.len() == self.field_start && !self.quoted
    }

    fn end_field(&mut self) -> Result<()> {
        if self.row_cells < MAX_COLUMNS {
            if self.cells.len() >= MAX_CELLS {
                return Err(Error::TooMany);
            }
            let (start, end) = (to_offset(self.field_start)?, to_offset(self.text.len())?);
            self.cells.push((start, end));
        }
        self.row_cells += 1;
        self.field_start = self.text.len();
        self.quoted = false;
        Ok(())
    }

    fn end_row(&mut self) -> Result<()> {
        // A line with nothing on it is not a row.
        if self.row_cells == 0 && self.at_field_start() {
            return Ok(());
        }
        self.end_field()?;
        self.row_ends.push(to_offset(self.cells.len())?);
        self.row_cells = 0;
        if self.row_ends.len() > MAX_ROWS {
            return Err(Error::TooMany);
        }
        Ok(())
    }
}

fn to_offset(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::TooLarge)
}

/// The separator the first row uses: whichever of `,` `;` tab `|` it has most of, outside quotes.
fn sniff_delimiter(text: &str) -> char {
    let mut counts = [0usize; 4];
    let mut in_quotes = false;
    for c in text.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            '\n' | '\r' if !in_quotes => break,
            ',' if !in_quotes => counts[0] += 1,
            ';' if !in_quotes => counts[1] += 1,
            '\t' if !in_quotes => counts[2] += 1,
            '|' if !in_quotes => counts[3] += 1,
            _ => {}
        }
    }
    let best = counts.iter().copied().max().unwrap_or(0);
    if best == 0 || counts[0] == best {
        return ',';
    }
    [',', ';', '\t', '|']
        .into_iter()
        .zip(counts)
        .find_map(|(c, n)| (n == best).then_some(c))
        .unwrap_or(',')
}

impl CsvTable {
    /// Reads CSV text held in memory.
    ///
    /// # Errors
    /// [`Error::TooLarge`] and [`Error::TooMany`] for more than the limits, [`Error::NotText`] if the
    /// bytes are not UTF-8, [`Error::NotCsv`] for a quoted value that is never closed, and
    /// [`Error::EmptyCsv`] if there is no row after the heading.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_CSV_LEN {
            return Err(Error::TooLarge);
        }
        let bytes = bytes.strip_prefix(&BOM).unwrap_or(bytes);
        let source = core::str::from_utf8(bytes).map_err(|_| Error::NotText)?;
        let delimiter = sniff_delimiter(source);

        let mut b = Builder {
            // Unquoting only ever shortens the text, so this never grows: a growing buffer would leave
            // an unwiped copy of the passwords behind.
            text: Zeroizing::new(String::with_capacity(source.len())),
            cells: Vec::new(),
            row_ends: Vec::new(),
            field_start: 0,
            row_cells: 0,
            quoted: false,
            in_quotes: false,
        };
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            if b.in_quotes {
                if c != '"' {
                    b.text.push(c);
                } else if chars.next_if_eq(&'"').is_some() {
                    b.text.push('"');
                } else {
                    b.in_quotes = false;
                }
                continue;
            }
            match c {
                '"' if b.at_field_start() => {
                    b.in_quotes = true;
                    b.quoted = true;
                }
                c if c == delimiter => b.end_field()?,
                '\r' => {
                    chars.next_if_eq(&'\n');
                    b.end_row()?;
                }
                '\n' => b.end_row()?,
                c => b.text.push(c),
            }
        }
        if b.in_quotes {
            return Err(Error::NotCsv("a quoted value is never closed"));
        }
        b.end_row()?;

        let Builder {
            text,
            cells,
            row_ends,
            ..
        } = b;
        let width = match row_ends.first() {
            Some(&end) => usize::try_from(end).map_err(|_| Error::TooLarge)?,
            None => return Err(Error::EmptyCsv),
        };
        if row_ends.len() < 2 {
            return Err(Error::EmptyCsv);
        }
        Ok(Self {
            text,
            cells,
            row_ends,
            width,
        })
    }

    /// The number of columns.
    #[must_use]
    pub const fn columns(&self) -> usize {
        self.width
    }

    /// The number of rows below the heading.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.row_ends.len().saturating_sub(1)
    }

    /// The text of one cell; row 0 is the heading. Empty if the row is shorter than the heading.
    fn cell(&self, row: usize, column: usize) -> &str {
        let start = match row {
            0 => 0,
            r => self.row_ends.get(r - 1).map_or(0, |&e| e as usize),
        };
        let end = self.row_ends.get(row).map_or(0, |&e| e as usize);
        let index = start + column;
        if column >= self.width || index >= end {
            return "";
        }
        self.cells
            .get(index)
            .and_then(|&(a, b)| self.text.get(a as usize..b as usize))
            .unwrap_or("")
    }

    /// The column headings, trimmed.
    #[must_use]
    pub fn headers(&self) -> Vec<&str> {
        (0..self.width).map(|c| self.cell(0, c).trim()).collect()
    }

    /// The first value in a column that is not empty, looking at the first rows only. For showing a
    /// person what a column holds; the caller decides whether that is safe to display.
    #[must_use]
    pub fn sample(&self, column: usize) -> &str {
        (1..=self.rows().min(200))
            .map(|r| self.cell(r, column).trim())
            .find(|v| !v.is_empty())
            .unwrap_or("")
    }

    /// How many rows have more cells than the heading (the extra cells are ignored).
    #[must_use]
    pub fn ragged_rows(&self) -> usize {
        self.row_ends
            .windows(2)
            .filter(|ends| match ends {
                [start, end] => (*end - *start) as usize > self.width,
                _ => false,
            })
            .count()
    }

    /// Guesses what each column holds from its heading. A column that no heading explains becomes a
    /// custom field (so that nothing is lost silently), unless it is empty. When two headings would
    /// supply the same field, only the first does and the other is kept as a custom field.
    #[must_use]
    pub fn guess_mapping(&self) -> Vec<CsvField> {
        let guessed: Vec<CsvField> = self
            .headers()
            .iter()
            .enumerate()
            .map(|(column, header)| {
                let key = header.trim_start_matches('\u{feff}').to_lowercase();
                match KNOWN.iter().find(|(name, _)| *name == key) {
                    Some(&(_, field)) => field,
                    None if self.sample(column).is_empty() => CsvField::Skip,
                    None => CsvField::Custom,
                }
            })
            .collect();
        demote_repeats(&guessed)
    }
}

/// Of several columns set to the same single-valued field, only the first keeps it; the others become
/// custom fields so that their values are not lost.
#[must_use]
fn demote_repeats(mapping: &[CsvField]) -> Vec<CsvField> {
    let mut taken: Vec<CsvField> = Vec::new();
    mapping
        .iter()
        .map(|&field| {
            if field.is_single() {
                if taken.contains(&field) {
                    return CsvField::Custom;
                }
                taken.push(field);
            }
            field
        })
        .collect()
}

/// A finished CSV import.
#[derive(Debug)]
pub struct CsvImported {
    /// The new vault. It has not been saved anywhere yet.
    pub vault: Vault,
    /// What was and was not carried over.
    pub report: CsvReport,
}

/// A summary of a CSV import.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CsvReport {
    /// Entries created.
    pub entries: usize,
    /// Groups created.
    pub groups: usize,
    /// Rows with nothing in the chosen columns, left out.
    pub blank_rows: usize,
    /// Entries that now have a working one-time-password generator.
    pub totp: usize,
    /// One-time-password values PassVault could not use; they were kept as custom fields.
    pub totp_kept_as_text: usize,
    /// Entries that had no title and were named after their address, user name or "(untitled)".
    pub titles_filled: usize,
    /// Tags that were shortened, merged or dropped to fit PassVault's rules.
    pub tags_adjusted: usize,
    /// Entries that were put in a higher group because the groups were nested too deeply or too many.
    pub flattened_entries: usize,
    /// Rows with more cells than the heading; the extra cells were ignored.
    pub ragged_rows: usize,
    /// Every group path began with a group named "Root" (what KeePassXC writes), which was left out.
    pub root_left_out: bool,
    /// Headings of the columns that were kept as custom fields.
    pub custom_columns: Vec<String>,
    /// Headings of the columns that were not imported.
    pub skipped_columns: Vec<String>,
    /// Rows that could not be imported at all.
    pub skipped: Vec<Skipped>,
}

impl core::fmt::Display for CsvReport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let counted =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        writeln!(f, "CSV file")?;
        writeln!(
            f,
            "  {} and {}",
            counted(self.entries, "entry", "entries"),
            counted(self.groups, "group", "groups")
        )?;
        if self.totp > 0 {
            writeln!(
                f,
                "  {}",
                counted(
                    self.totp,
                    "one-time-password generator",
                    "one-time-password generators"
                )
            )?;
        }
        let notes = [
            (self.blank_rows, "empty row left out", "empty rows left out"),
            (
                self.titles_filled,
                "entry without a title was named after its address or user name",
                "entries without a title were named after their address or user name",
            ),
            (
                self.totp_kept_as_text,
                "one-time-password value kept as a plain custom field",
                "one-time-password values kept as plain custom fields",
            ),
            (
                self.tags_adjusted,
                "tag adjusted to fit",
                "tags adjusted to fit",
            ),
            (
                self.flattened_entries,
                "entry put in a higher group (groups nested too deeply)",
                "entries put in a higher group (groups nested too deeply)",
            ),
            (
                self.ragged_rows,
                "row had more cells than the heading (extra cells ignored)",
                "rows had more cells than the heading (extra cells ignored)",
            ),
        ];
        for (n, one, many) in notes {
            if n > 0 {
                writeln!(f, "  {}", counted(n, one, many))?;
            }
        }
        if self.root_left_out {
            writeln!(
                f,
                "  the group \"Root\" was left out; its contents are at the top"
            )?;
        }
        if !self.custom_columns.is_empty() {
            writeln!(
                f,
                "  kept as custom fields: {}",
                self.custom_columns.join(", ")
            )?;
        }
        if !self.skipped_columns.is_empty() {
            writeln!(f, "  not imported: {}", self.skipped_columns.join(", "))?;
        }
        if !self.skipped.is_empty() {
            writeln!(f, "  could not be imported:")?;
            for item in self.skipped.iter().take(20) {
                writeln!(f, "    {} ({})", item.what, item.reason)?;
            }
            if self.skipped.len() > 20 {
                writeln!(f, "    and {} more", self.skipped.len() - 20)?;
            }
        }
        Ok(())
    }
}

/// The name for an entry that has none: its site, else its user name.
fn fallback_title(url: &str, username: &str) -> String {
    let url = url.trim();
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if !host.is_empty() {
        return truncate(host, MAX_NAME_LEN);
    }
    let username = username.trim();
    if username.is_empty() {
        "(untitled)".to_owned()
    } else {
        truncate(username, MAX_NAME_LEN)
    }
}

/// A one-time-password value: an `otpauth://` address, or just the secret in base32.
fn totp_of(value: &str) -> Option<Totp> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let lower = value.get(..10).map(str::to_ascii_lowercase);
    if lower.as_deref() == Some("otpauth://") {
        Totp::from_uri(value).ok()
    } else {
        Totp::from_base32(value).ok()
    }
}

/// Splits a group cell into its levels (`Work/Cloud` or `Work\Cloud`).
fn group_path(value: &str) -> Vec<&str> {
    value
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

/// A name for a custom field that no other field of the entry has.
fn unique_name(wanted: &str, used: &mut HashSet<String>, column: usize) -> String {
    let wanted = wanted.trim();
    let base = if wanted.is_empty() {
        format!("Column {}", column + 1)
    } else {
        truncate(wanted, MAX_NAME_LEN - 8)
    };
    let mut name = base.clone();
    let mut n = 2;
    while !used.insert(name.clone()) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// One row read from the table, before it is placed in the vault.
struct ReadRow<'a> {
    fields: Fields,
    /// The group levels, outermost first.
    path: Vec<&'a str>,
}

impl CsvTable {
    /// Builds a vault from the table, with each column used as `mapping` says.
    ///
    /// Several columns set to the same single-valued field are handled as in
    /// [`guess_mapping`](Self::guess_mapping): the first keeps it.
    ///
    /// # Errors
    /// [`Error::NotCsv`] if `mapping` does not have one choice per column or asks for too many custom
    /// fields, [`Error::NothingChosen`] if every column is skipped, and [`Error::Core`] if the result
    /// breaks one of PassVault's own rules.
    pub fn import(&self, mapping: &[CsvField], now: Timestamp) -> Result<CsvImported> {
        if mapping.len() != self.width {
            return Err(Error::NotCsv("the column choices do not match the file"));
        }
        let mapping = demote_repeats(mapping);
        if mapping.iter().all(|f| *f == CsvField::Skip) {
            return Err(Error::NothingChosen);
        }
        if mapping.iter().filter(|f| **f == CsvField::Custom).count() > MAX_CUSTOM_FIELDS {
            return Err(Error::NotCsv("too many columns are kept as custom fields"));
        }

        let mut report = CsvReport {
            ragged_rows: self.ragged_rows(),
            ..CsvReport::default()
        };
        self.list_unused_columns(&mapping, &mut report);
        let leave_root_out = mapping
            .iter()
            .position(|f| *f == CsvField::Group)
            .is_some_and(|column| self.every_path_starts_with_root(column));
        report.root_left_out = leave_root_out;

        let mut vault = Vault::new("Imported from CSV", now)?;
        let mut groups: HashMap<(GroupId, String), GroupId> = HashMap::new();
        for row in 1..=self.rows() {
            let Some(read) = self.read_row(row, &mapping, &mut report) else {
                report.blank_rows += 1;
                continue;
            };
            let ReadRow { fields, path } = read;
            let levels = match path.split_first() {
                Some((&"Root", rest)) if leave_root_out => rest,
                _ => path.as_slice(),
            };
            let parent = group_for(&mut vault, &mut groups, levels, now, &mut report);
            let title = fields.title.clone();
            match vault.add_entry(parent, fields, now) {
                Ok(_) => report.entries += 1,
                Err(error) => report.skipped.push(Skipped {
                    what: format!("row {} (\"{title}\")", row + 1),
                    reason: error.to_string(),
                }),
            }
        }
        if report.entries == 0 && report.skipped.is_empty() {
            return Err(Error::EmptyCsv);
        }
        vault.validate()?;
        Ok(CsvImported { vault, report })
    }

    /// Names the columns that are kept as custom fields and those that are not imported.
    fn list_unused_columns(&self, mapping: &[CsvField], report: &mut CsvReport) {
        let headers = self.headers();
        for (column, field) in mapping.iter().enumerate() {
            let heading = headers.get(column).copied().unwrap_or_default();
            let label = if heading.is_empty() {
                format!("column {}", column + 1)
            } else {
                heading.to_owned()
            };
            match field {
                CsvField::Custom => report.custom_columns.push(label),
                CsvField::Skip => report.skipped_columns.push(label),
                _ => {}
            }
        }
    }

    /// KeePassXC writes every group path with the root group's name in front. True if the column has
    /// at least one path and all of them do.
    fn every_path_starts_with_root(&self, column: usize) -> bool {
        let mut any = false;
        let all = (1..=self.rows()).all(|row| {
            let path = group_path(self.cell(row, column));
            if path.is_empty() {
                return true;
            }
            any = true;
            path.first() == Some(&"Root")
        });
        any && all
    }

    /// Reads one row into an entry's fields. `None` if nothing in the chosen columns has a value.
    fn read_row(
        &self,
        row: usize,
        mapping: &[CsvField],
        report: &mut CsvReport,
    ) -> Option<ReadRow<'_>> {
        let mut fields = Fields::default();
        let mut any = false;
        let mut path: Vec<&str> = Vec::new();
        let mut tags: Vec<String> = Vec::new();
        let mut custom: Vec<(usize, &str)> = Vec::new();
        let mut totp_text: Option<&str> = None;

        for (column, field) in mapping.iter().enumerate() {
            let value = self.cell(row, column);
            if value.trim().is_empty() {
                continue;
            }
            match field {
                CsvField::Skip => continue,
                CsvField::Title => fields.title = truncate(value.trim(), MAX_NAME_LEN),
                CsvField::Username => value.trim().clone_into(&mut fields.username),
                // Exactly as written: a space at the end can be part of a password.
                CsvField::Password => fields.password = Secret::new(value),
                CsvField::Url => value.trim().clone_into(&mut fields.url),
                CsvField::Notes => value.clone_into(&mut fields.notes),
                CsvField::Group => path = group_path(value),
                CsvField::Tags => tags.extend(
                    value
                        .split([',', ';'])
                        .map(|t| t.trim().to_owned())
                        .filter(|t| !t.is_empty()),
                ),
                CsvField::Totp => totp_text = Some(value),
                CsvField::Custom => custom.push((column, value)),
            }
            any = true;
        }
        if !any {
            return None;
        }

        if let Some(text) = totp_text {
            if let Some(totp) = totp_of(text) {
                fields.totp = Some(totp);
                report.totp += 1;
            } else {
                report.totp_kept_as_text += 1;
                custom.push((usize::MAX, text));
            }
        }
        let (tags, adjusted) = clean_tags_counted(&tags);
        fields.tags = tags;
        report.tags_adjusted += adjusted;

        let headers = if custom.is_empty() {
            Vec::new()
        } else {
            self.headers()
        };
        let mut used_names = HashSet::new();
        for (column, value) in custom {
            let name = if column == usize::MAX {
                unique_name("One-time password", &mut used_names, 0)
            } else {
                let heading = headers.get(column).copied().unwrap_or_default();
                unique_name(heading, &mut used_names, column)
            };
            fields.custom.push(CustomField {
                name,
                value: Secret::new(value),
                protected: false,
            });
        }
        if fields.title.is_empty() {
            fields.title = fallback_title(&fields.url, &fields.username);
            report.titles_filled += 1;
        }
        Some(ReadRow { fields, path })
    }
}

/// The group an entry goes in: one level at a time, reusing groups that already exist. If a group
/// cannot be made (too many, or nested too deeply) the entry goes in the last one that exists.
fn group_for(
    vault: &mut Vault,
    groups: &mut HashMap<(GroupId, String), GroupId>,
    levels: &[&str],
    now: Timestamp,
    report: &mut CsvReport,
) -> GroupId {
    let mut parent = vault.root();
    for level in levels {
        let key = (parent, level.to_lowercase());
        if let Some(&existing) = groups.get(&key) {
            parent = existing;
        } else if let Ok(id) = vault.add_group(parent, &truncate(level, MAX_NAME_LEN), now) {
            groups.insert(key, id);
            report.groups += 1;
            parent = id;
        } else {
            report.flattened_entries += 1;
            break;
        }
    }
    parent
}
