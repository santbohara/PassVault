//! Errors for `vault-import`.

/// Everything that can go wrong while importing a KeePass database.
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
    /// The imported data does not fit PassVault's rules.
    #[error(transparent)]
    Core(#[from] vault_core::Error),
}

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;
