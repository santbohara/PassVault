//! Errors for `vault-store`.

use std::io;

/// Everything that can go wrong while reading or writing a vault file.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The operating system reported a problem.
    #[error("{operation} failed: {source}")]
    Io {
        /// What was being attempted.
        operation: &'static str,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// Another PassVault process already has this vault open for editing.
    #[error("this vault is already open in another PassVault window or process")]
    Locked,
    /// A file already exists where a new vault was to be created.
    #[error("a file already exists at that location")]
    Exists,
    /// The vault file on disk is not the one that was last read or written by this program.
    #[error("the vault file was changed by something else since it was opened")]
    ExternalChange,
    /// The vault file is no longer there.
    #[error("the vault file no longer exists")]
    Missing,
    /// The path is not a regular file.
    #[error("that path is not a regular file")]
    NotAFile,
    /// The file is larger than any vault can be.
    #[error("the file is too large to be a vault")]
    TooLarge,
    /// Encrypting or decoding failed.
    #[error(transparent)]
    Core(#[from] vault_core::Error),
}

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;

pub(crate) trait IoContext<T> {
    fn context(self, operation: &'static str) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn context(self, operation: &'static str) -> Result<T> {
        self.map_err(|source| Error::Io { operation, source })
    }
}
