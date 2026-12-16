//! Errors for `vault-import`.

/// Everything that can go wrong while importing a KeePass database or a CSV file.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file is not a KeePass 2 database.
    #[error("this is not a KeePass 2 (.kdbx) database")]
    NotKdbx,
    /// A KeePass format PassVault does not read (for example, the old KeePass 1 `.kdb`).
    #[error("unsupported KeePass format: {0}")]
    Unsupported(&'static str),
    /// The file is cut short or its header is inconsistent.
    #[error("the file is damaged: its header is incomplete or inconsistent")]
    Malformed,
    /// The file is bigger than anything PassVault will read.
    #[error("the file is too large to import")]
    TooLarge,
    /// The file asks for a key derivation so expensive that opening it could hang or exhaust memory.
    #[error(
        "the file asks for an unusually expensive key derivation ({0}); PassVault refuses to run it. \
         Re-save the database in KeePass with lower settings, then import it"
    )]
    TooExpensive(String),
    /// Neither a password nor a key file was given.
    #[error("a password or a key file is needed")]
    NoKey,
    /// The password or key file is wrong. A damaged file looks the same, because the format cannot tell
    /// the two apart.
    #[error("wrong password or key file (a damaged file looks the same)")]
    WrongKey,
    /// The key file could not be read as a key file.
    #[error("the key file could not be used")]
    BadKeyFile,
    /// The key was accepted but the contents could not be read.
    #[error("the database could not be read: {0}")]
    Damaged(String),
    /// The file is not UTF-8 text, which is what a CSV file has to be.
    #[error("this file is not UTF-8 text; export or save it as \"CSV UTF-8\" and choose it again")]
    NotText,
    /// The text is not a CSV file PassVault can read.
    #[error("this is not a CSV file PassVault can read: {0}")]
    NotCsv(&'static str),
    /// The CSV file has a header but no entries.
    #[error("the file has no rows to import")]
    EmptyCsv,
    /// The CSV file has more rows or columns than PassVault will read.
    #[error("the file has too many rows or columns to import")]
    TooMany,
    /// Every column was set to "Skip", so there is nothing to import.
    #[error("choose at least one column to import")]
    NothingChosen,
    /// The imported data does not fit PassVault's rules.
    #[error(transparent)]
    Core(#[from] vault_core::Error),
}

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;
