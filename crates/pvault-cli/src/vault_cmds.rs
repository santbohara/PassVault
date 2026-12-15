//! Commands that work on a vault file: `new`, `verify`, `list`, `show`, `totp`, `add`.

use std::{
    fmt::Write as _,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use vault_core::{
    Entry, EntryId, Fields, GroupId, Secret, Session, Timestamp, Vault,
    generator::{self, PasswordSpec},
    kdf::KdfParams,
    search::{Deleted, Filter, SearchIndex},
};
use vault_store::{Options, VaultFile, format_utc};

use crate::{
    args::{self, Flag, Parsed, option, switch},
    error::CliResult,
    input::{self, Passwords, read_keyfile},
    out::{note, say},
};

/// Flags every command that opens a vault accepts.
const OPEN: [Flag; 2] = [switch("password-stdin"), option("keyfile")];

fn flags(extra: &[Flag]) -> Vec<Flag> {
    OPEN.iter().chain(extra).copied().collect()
}

pub(crate) fn now() -> Timestamp {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// `YYYY-MM-DD HH:MM UTC`.
pub(crate) fn when(timestamp: Timestamp) -> String {
    match u64::try_from(timestamp) {
        Ok(seconds) => {
            let stamp = format_utc(seconds);
            let part = |range: std::ops::Range<usize>| stamp.get(range).unwrap_or("??");
            format!(
                "{}-{}-{} {}:{} UTC",
                part(0..4),
                part(4..6),
                part(6..8),
                part(9..11),
                part(11..13)
            )
        }
        Err(_) => "unknown".to_owned(),
    }
}

/// Reads the master password (and key file, if any) and opens the vault. The file stays locked until the
/// returned [`VaultFile`] is dropped.
fn open(
    parsed: &Parsed,
    passwords: &Passwords,
    path: &str,
) -> Result<(VaultFile, Session), String> {
    let keyfile = parsed.value("keyfile").map(read_keyfile).transpose()?;
    let password = passwords.ask("Master password: ")?;
    let credentials = input::credentials(&password, keyfile.as_ref());
    VaultFile::open_session(Path::new(path), &credentials, Options::default())
        .map_err(|e| format!("{path}: {e}"))
}

pub(crate) fn kdf_params(parsed: &Parsed) -> Result<KdfParams, crate::error::CliError> {
    let defaults = KdfParams::default();
    let mebibytes = parsed
        .number::<u32>("memory-mib")?
        .unwrap_or(defaults.mem_kib() / 1024);
    let passes = parsed
        .number::<u32>("passes")?
        .unwrap_or(defaults.iterations());
    let lanes = parsed.number::<u32>("lanes")?.unwrap_or(defaults.lanes());
    let kibibytes = mebibytes
        .checked_mul(1024)
        .ok_or_else(|| "--memory-mib is too large".to_owned())?;
    Ok(KdfParams::new(kibibytes, passes, lanes).map_err(|e| e.to_string())?)
}

pub(crate) const KDF_FLAGS: [Flag; 3] = [option("memory-mib"), option("passes"), option("lanes")];

// ---- new --------------------------------------------------------------------------------------------------

pub(crate) fn new(arguments: &[String]) -> CliResult {
    let parsed = args::parse(
        arguments,
        &flags(&[option("name"), KDF_FLAGS[0], KDF_FLAGS[1], KDF_FLAGS[2]]),
    )?;
    let [path] = parsed.exactly(&["file"])? else {
        unreachable!("checked by exactly")
    };
    let params = kdf_params(&parsed)?;
    let keyfile = parsed.value("keyfile").map(read_keyfile).transpose()?;
    let name = parsed.value("name").map_or_else(
        || {
            Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("My vault")
                .to_owned()
        },
        str::to_owned,
    );

    let password = Passwords::new(parsed.has("password-stdin")).ask_new("New master password: ")?;
    let credentials = input::credentials(&password, keyfile.as_ref());
    let vault = Vault::new(&name, now()).map_err(|e| e.to_string())?;
    let mut session = Session::create(vault, &credentials, params).map_err(|e| e.to_string())?;
    VaultFile::create_session(Path::new(path), &mut session, Options::default())
        .map_err(|e| format!("{path}: {e}"))?;
    say(&format!("created {path}\n"))?;
    Ok(())
}

// ---- verify -------------------------------------------------------------------------------------------------

pub(crate) fn verify(arguments: &[String]) -> CliResult {
    let parsed = args::parse(arguments, &flags(&[]))?;
    let [path] = parsed.exactly(&["file"])? else {
        unreachable!("checked by exactly")
    };
    let passwords = Passwords::new(parsed.has("password-stdin"));
    let (file, session) = open(&parsed, &passwords, path)?;
    let vault = session.vault();
    let deleted = vault.entries().iter().filter(|e| e.is_deleted()).count();
    let kdf = session.kdf_params();
    say(&format!(
        "ok: {}\n\
         name           : {}\n\
         entries        : {} (and {} in the recycle bin)\n\
         groups         : {}\n\
         key derivation : Argon2id, {} MiB, {} passes, {} lanes\n\
         backups        : {}\n",
        file.path().display(),
        vault.name(),
        vault.entries().len() - deleted,
        deleted,
        vault.groups().len(),
        kdf.mem_kib() / 1024,
        kdf.iterations(),
        kdf.lanes(),
        file.backup_dir().display(),
    ))?;
    Ok(())
}

// ---- list ---------------------------------------------------------------------------------------------------

fn cell(text: &str, width: usize) -> String {
    let single_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if single_line.chars().count() <= width {
        return single_line;
    }
    let mut cut: String = single_line.chars().take(width.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

fn short_id(id: EntryId) -> String {
    id.to_string().chars().take(8).collect()
}

pub(crate) fn list(arguments: &[String]) -> CliResult {
    let parsed = args::parse(arguments, &flags(&[option("query"), switch("deleted")]))?;
    let [path] = parsed.exactly(&["file"])? else {
        unreachable!("checked by exactly")
    };
    let passwords = Passwords::new(parsed.has("password-stdin"));
    let (_file, session) = open(&parsed, &passwords, path)?;
    let vault = session.vault();

    let filter = Filter {
        text: parsed.value("query").unwrap_or_default().to_owned(),
        deleted: if parsed.has("deleted") {
            Deleted::Include
        } else {
            Deleted::Hide
        },
        ..Filter::default()
    };
    let mut ids = SearchIndex::build(vault).query(&filter);
    if filter.text.trim().is_empty() {
        // Without a search the ranking means nothing; group by folder and sort by title instead.
        let key = |id: &EntryId| {
            vault.entry(*id).map(|e| {
                (
                    vault.group_path(e.group).join("/").to_lowercase(),
                    e.fields.title.to_lowercase(),
                )
            })
        };
        ids.sort_by_key(key);
    }

    let mut rows: Vec<[String; 5]> =
        vec![["ID", "TITLE", "USERNAME", "GROUP", "URL"].map(str::to_owned)];
    for id in &ids {
        let Some(entry) = vault.entry(*id) else {
            continue;
        };
        let mut group = vault.group_path(entry.group).join("/");
        if entry.is_deleted() {
            group.push_str(" (deleted)");
        }
        rows.push([
            short_id(*id),
            cell(&entry.fields.title, 32),
            cell(&entry.fields.username, 28),
            cell(&group, 28),
            cell(&entry.fields.url, 44),
        ]);
    }
    let widths: Vec<usize> = (0..5)
        .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
        .collect();
    let mut text = String::new();
    for row in &rows {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect();
        text.push_str(line.join("  ").trim_end());
        text.push('\n');
    }
    say(&text)?;
    note(&format!("{} entries\n", ids.len()));
    Ok(())
}

// ---- finding one entry -----------------------------------------------------------------------------------

/// Finds one live entry by id, by the start of its id, by its title, or by part of its title.
fn find_entry<'a>(vault: &'a Vault, query: &str) -> Result<&'a Entry, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("name an entry by its title or the start of its id".to_owned());
    }
    let lowered = query.to_lowercase();
    let live = || vault.entries().iter().filter(|e| !e.is_deleted());

    let by_id: Vec<&Entry> =
        if lowered.len() >= 4 && lowered.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            live()
                .filter(|e| e.id.to_string().starts_with(&lowered))
                .collect()
        } else {
            Vec::new()
        };
    let exact: Vec<&Entry> = live()
        .filter(|e| e.fields.title.to_lowercase() == lowered)
        .collect();
    let partial = || {
        live()
            .filter(|e| e.fields.title.to_lowercase().contains(&lowered))
            .collect::<Vec<_>>()
    };
    let found = [by_id, exact]
        .into_iter()
        .find(|set| !set.is_empty())
        .unwrap_or_else(partial);

    match found.as_slice() {
        [] => Err(format!("no entry matches {query:?}")),
        [one] => Ok(one),
        many => {
            let mut text = format!(
                "{} entries match {query:?}; use the start of an id:\n",
                many.len()
            );
            for entry in many.iter().take(10) {
                // Writing to a `String` cannot fail.
                let _ = writeln!(
                    text,
                    "  {}  {}  ({})",
                    short_id(entry.id),
                    entry.fields.title,
                    vault.group_path(entry.group).join("/")
                );
            }
            Err(text.trim_end().to_owned())
        }
    }
}

// ---- show ---------------------------------------------------------------------------------------------------

const MASK: &str = "********";

pub(crate) fn show(arguments: &[String]) -> CliResult {
    let parsed = args::parse(arguments, &flags(&[switch("reveal"), option("field")]))?;
    let [path, query] = parsed.exactly(&["file", "entry"])? else {
        unreachable!("checked by exactly")
    };
    let passwords = Passwords::new(parsed.has("password-stdin"));
    let (_file, session) = open(&parsed, &passwords, path)?;
    let vault = session.vault();
    let entry = find_entry(vault, query)?;
    let fields = &entry.fields;

    if let Some(name) = parsed.value("field") {
        return print_field(entry, name, now());
    }

    let reveal = parsed.has("reveal");
    let mut text = String::new();
    // Wide enough for the longest custom field name so that the colons line up.
    let width = fields
        .custom
        .iter()
        .map(|c| c.name.chars().count() + 3)
        .fold(14, usize::max);
    // Writing to a `String` cannot fail.
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "{label:<width$}: {value}");
    };
    let group = vault.group_path(entry.group).join("/");
    line("Title", &fields.title);
    line(
        "Group",
        if group.is_empty() {
            "(top level)"
        } else {
            &group
        },
    );
    line("Username", &fields.username);
    line(
        "Password",
        if reveal {
            fields.password.expose()
        } else if fields.password.is_empty() {
            ""
        } else {
            MASK
        },
    );
    line("URL", &fields.url);
    if !fields.tags.is_empty() {
        line("Tags", &fields.tags.join(", "));
    }
    line("Created", &when(entry.created_at));
    line("Modified", &when(entry.modified_at));
    line("Password set", &when(entry.password_changed_at));
    if let Some(at) = fields.expires_at {
        line("Expires", &when(at));
    }
    if let Some(at) = entry.deleted_at {
        line("In recycle bin", &format!("since {}", when(at)));
    }
    if let Some(totp) = &fields.totp {
        line(
            "One-time code",
            &format!(
                "configured ({:?}, {} digits, {} s); `pvault totp` shows the current code",
                totp.algorithm, totp.digits, totp.period
            ),
        );
    }
    for custom in &fields.custom {
        let shown = if custom.protected && !reveal {
            MASK
        } else {
            custom.value.expose()
        };
        line(&format!("[{}]", custom.name), shown);
    }
    if !entry.attachments.is_empty() {
        let list: Vec<String> = entry
            .attachments
            .iter()
            .map(|a| format!("{} ({} bytes)", a.name, a.data.len()))
            .collect();
        line("Attachments", &list.join(", "));
    }
    if !entry.history.is_empty() {
        line(
            "History",
            &format!("{} earlier version(s)", entry.history.len()),
        );
    }
    if !fields.notes.is_empty() {
        let _ = writeln!(text, "Notes:\n{}", fields.notes);
    }
    say(&text)?;
    Ok(())
}

/// Prints one field's raw value and nothing else, for piping into a clipboard tool.
fn print_field(entry: &Entry, name: &str, at: Timestamp) -> CliResult {
    let fields = &entry.fields;
    let value: String = match name.to_lowercase().as_str() {
        "title" => fields.title.clone(),
        "username" => fields.username.clone(),
        "password" => fields.password.expose().to_owned(),
        "url" => fields.url.clone(),
        "notes" => fields.notes.clone(),
        "totp" => current_code(entry, at)?.0,
        other => fields
            .custom
            .iter()
            .find(|c| c.name.to_lowercase() == other)
            .map(|c| c.value.expose().to_owned())
            .ok_or_else(|| {
                format!("this entry has no field {name:?} (try title, username, password, url, notes, totp or a custom field name)")
            })?,
    };
    say(&format!("{value}\n"))?;
    Ok(())
}

// ---- totp ---------------------------------------------------------------------------------------------------

fn current_code(entry: &Entry, at: Timestamp) -> Result<(String, u32), String> {
    let totp = entry
        .fields
        .totp
        .as_ref()
        .ok_or_else(|| format!("{:?} has no one-time-password settings", entry.fields.title))?;
    let seconds = u64::try_from(at).map_err(|_| "the clock is set before 1970".to_owned())?;
    Ok((totp.code_at(seconds), totp.seconds_remaining(seconds)))
}

pub(crate) fn totp(arguments: &[String]) -> CliResult {
    let parsed = args::parse(arguments, &flags(&[]))?;
    let [path, query] = parsed.exactly(&["file", "entry"])? else {
        unreachable!("checked by exactly")
    };
    let passwords = Passwords::new(parsed.has("password-stdin"));
    let (_file, session) = open(&parsed, &passwords, path)?;
    let entry = find_entry(session.vault(), query)?;
    let (code, remaining) = current_code(entry, now())?;
    say(&format!("{code}\n"))?;
    note(&format!("valid for {remaining} more second(s)\n"));
    Ok(())
}

// ---- add ----------------------------------------------------------------------------------------------------

/// Finds a group by a path like `Email/Work`, optionally creating what is missing.
fn find_group(
    vault: &mut Vault,
    path: &str,
    create: bool,
    at: Timestamp,
) -> Result<GroupId, String> {
    let mut current = vault.root();
    for part in path.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        let wanted = part.to_lowercase();
        let existing = vault
            .child_groups(current)
            .find(|g| g.deleted_at.is_none() && g.name.to_lowercase() == wanted)
            .map(|g| g.id);
        current = match existing {
            Some(id) => id,
            None if create => vault
                .add_group(current, part, at)
                .map_err(|e| e.to_string())?,
            None => {
                return Err(format!(
                    "there is no group {part:?} here; add --create-group to make it"
                ));
            }
        };
    }
    Ok(current)
}

pub(crate) fn add(arguments: &[String]) -> CliResult {
    let extra = [
        option("username"),
        option("url"),
        option("group"),
        switch("create-group"),
        switch("generate"),
        option("length"),
    ];
    let parsed = args::parse(arguments, &flags(&extra))?;
    let [path, title] = parsed.exactly(&["file", "title"])? else {
        unreachable!("checked by exactly")
    };
    let passwords = Passwords::new(parsed.has("password-stdin"));
    let (mut file, mut session) = open(&parsed, &passwords, path)?;

    let password: Secret = if parsed.has("generate") {
        let defaults = PasswordSpec::default();
        let spec = PasswordSpec {
            length: parsed.number("length")?.unwrap_or(defaults.length),
            ..defaults
        };
        generator::generate_password(&spec).map_err(|e| e.to_string())?
    } else {
        if parsed.has("length") {
            return Err(crate::error::CliError::Usage(
                "--length only applies with --generate".to_owned(),
            ));
        }
        passwords.ask("Password for the new entry: ")?
    };

    let at = now();
    let group = find_group(
        session.vault_mut(),
        parsed.value("group").unwrap_or(""),
        parsed.has("create-group"),
        at,
    )?;
    let fields = Fields {
        title: title.clone(),
        username: parsed.value("username").unwrap_or_default().to_owned(),
        url: parsed.value("url").unwrap_or_default().to_owned(),
        password,
        ..Fields::default()
    };
    let id = session
        .vault_mut()
        .add_entry(group, fields, at)
        .map_err(|e| e.to_string())?;
    file.save_session(&mut session)
        .map_err(|e| format!("{path}: {e}"))?;
    say(&format!("added {} {title}\n", short_id(id)))?;
    Ok(())
}
