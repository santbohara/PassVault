//! Imports a KeePass 2 database (KDBX 3.x or 4.x), or a CSV file, into a PassVault [`Vault`].
//!
//! A CSV file is read by [`CsvTable`]: it guesses what each column holds from the headings of the
//! exports of the common programs, a person can correct the guess, and [`CsvTable::import`] then builds
//! the vault. A CSV file carries nothing but text, so it has no history, attachments or recycle bin; its
//! text is wiped from memory when the table is dropped.
//!
//! This crate is separate from `vault-core` on purpose. Reading a format written by someone else means
//! trusting a third-party parser (the `keepass` crate) with hostile input, and that parser and its
//! dependencies stay out of the core that holds the vault format. The import never writes a KeePass file
//! and never touches the network.
//!
//! What comes across: groups, entries (title, user name, password, address, notes, tags, expiry,
//! custom fields with their "protected" flag), history, attachments, the recycle bin (as deleted items
//! that can be restored), and one-time-password settings (the `otp` field and the older `TimeOtp-*`
//! fields). Every imported group and entry gets a fresh random id.
//!
//! What does not: auto-type settings, custom icons, entry colours and the like. They are counted in the
//! [`ImportReport`] so that nothing is lost silently. Fields PassVault cannot use stay as ordinary custom
//! fields rather than being dropped.
//!
//! # Safety limits
//! The unencrypted header is checked before any key is derived, and files that ask for an unreasonable
//! amount of memory or time are refused (see [`Error::TooExpensive`]). One thing is outside this crate's
//! control: the decompressed database is read by the `keepass` crate, which does not cap its size. A
//! file can only do harm that way if its creator also knew its password, so import files you trust.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod convert;
mod csv;
mod error;
mod scan;
mod verify;

use keepass::{Database, DatabaseKey, db::DatabaseOpenError, error::DatabaseKeyError};
use vault_core::{Timestamp, Vault};

pub use convert::{ImportReport, Skipped};
pub use csv::{CsvField, CsvImported, CsvReport, CsvTable, MAX_CSV_LEN};
pub use error::{Error, Result};

/// The password and/or key file that unlock a KeePass database.
#[derive(Clone, Copy)]
pub struct KdbxKey<'a> {
    /// The master password, if there is one.
    pub password: Option<&'a str>,
    /// The contents of the key file, if there is one.
    pub keyfile: Option<&'a [u8]>,
}

impl core::fmt::Debug for KdbxKey<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KdbxKey")
            .field("password", &self.password.map(|_| "[redacted]"))
            .field(
                "keyfile",
                &self.keyfile.map(|k| format!("[{} bytes]", k.len())),
            )
            .finish()
    }
}

/// A finished import.
#[derive(Debug)]
pub struct Imported {
    /// The new vault. It has not been saved anywhere yet.
    pub vault: Vault,
    /// What was and was not carried over.
    pub report: ImportReport,
}

/// Reads a KeePass database held in memory and converts it.
///
/// `now` (Unix seconds) stands in for any time the file does not record and is the new vault's creation
/// time.
///
/// # Errors
/// [`Error::NotKdbx`] and the other header errors for a file that is not a readable KeePass 2 database,
/// [`Error::TooExpensive`] for hostile key-derivation settings, [`Error::WrongKey`] for a wrong password
/// or key file, [`Error::Damaged`] for contents that cannot be read, and [`Error::Core`] if the result
/// breaks one of PassVault's own rules.
pub fn import_kdbx(bytes: &[u8], key: &KdbxKey<'_>, now: Timestamp) -> Result<Imported> {
    let header = scan::scan(bytes)?;

    if key.password.is_none() && key.keyfile.is_none() {
        return Err(Error::NoKey);
    }
    if key.keyfile.is_some_and(|k| k.len() > scan::MAX_KEYFILE_LEN) {
        return Err(Error::TooLarge);
    }
    let mut database_key = DatabaseKey::new();
    if let Some(password) = key.password {
        database_key = database_key.with_password(password);
    }
    if let Some(mut keyfile) = key.keyfile {
        database_key = database_key
            .with_keyfile(&mut keyfile)
            .map_err(|_| Error::BadKeyFile)?;
    }

    // A KDBX 3 header is not authenticated by the format itself; see `verify`. Only the file's own
    // checksum can tell that it has been damaged.
    let header_check = if header.major == 3 {
        let xml = Database::get_xml(&mut &bytes[..], database_key.clone())
            .map_err(|e| map_open_error(e, header.major))?;
        let check =
            verify::check_header_hash(bytes.get(..header.len).ok_or(Error::Malformed)?, &xml);
        if check == verify::HeaderCheck::Mismatch {
            return Err(Error::Damaged(
                "the file header does not match the checksum stored in the file".to_owned(),
            ));
        }
        Some(check)
    } else {
        None
    };

    let database =
        Database::parse(bytes, database_key).map_err(|e| map_open_error(e, header.major))?;
    let mut imported = convert::convert(&database, now)?;
    imported.report.kdbx_version = (header.major, header.minor);
    imported.report.header_unverified = header_check == Some(verify::HeaderCheck::Absent);
    imported.vault.validate()?;
    Ok(imported)
}

/// Converts an already-parsed KeePass database. It exists so that fuzz targets can feed the converter
/// arbitrary content without having to build a validly encrypted file first; use [`import_kdbx`].
///
/// # Errors
/// [`Error::Core`] if the result breaks one of PassVault's own rules.
#[doc(hidden)]
pub fn convert_for_fuzzing(database: &Database, now: Timestamp) -> Result<Imported> {
    let imported = convert::convert(database, now)?;
    imported.vault.validate()?;
    Ok(imported)
}

fn map_open_error(error: DatabaseOpenError, major: u16) -> Error {
    match error {
        DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => Error::WrongKey,
        // KDBX 3 has no authenticated header: with a wrong key the first symptom is garbage that fails
        // the cipher's padding check. That cannot be told apart from a damaged file, and KeePass itself
        // reports it as a wrong key.
        DatabaseOpenError::Cryptography(_) if major == 3 => Error::WrongKey,
        DatabaseOpenError::Key(DatabaseKeyError::EmptyKey) => Error::NoKey,
        DatabaseOpenError::Key(_) => Error::BadKeyFile,
        DatabaseOpenError::UnsupportedVersion => Error::Unsupported("this KeePass file version"),
        DatabaseOpenError::VersionParse(_) => Error::NotKdbx,
        DatabaseOpenError::UnexpectedEof => Error::Malformed,
        other => Error::Damaged(other.to_string()),
    }
}
