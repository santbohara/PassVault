//! Error type for `vault-core`.
//!
//! Errors never contain secrets, file contents or key material, and cryptographic failures are
//! deliberately coarse so they cannot be used as an oracle.

/// Everything that can go wrong in `vault-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The data does not start with the PassVault magic bytes.
    #[error("not a PassVault file")]
    BadMagic,
    /// The file was written by a newer (or unknown) format version.
    #[error("unsupported format version {0}")]
    UnsupportedVersion(u16),
    /// The file is shorter than its header says, or has trailing bytes.
    #[error("file is truncated or has trailing data")]
    BadLength,
    /// A header field holds a value that this version does not accept.
    #[error("invalid header: {0}")]
    InvalidHeader(&'static str),
    /// Key-derivation parameters are outside the accepted range.
    #[error("key-derivation parameters out of range: {0}")]
    KdfParams(&'static str),
    /// The payload would exceed the maximum supported size.
    #[error("payload too large")]
    TooLarge,
    /// The key derivation could not run (for example, memory could not be allocated).
    #[error("key derivation failed")]
    Kdf,
    /// Encryption failed unexpectedly.
    #[error("encryption failed")]
    Cipher,
    /// Wrong password or key file, **or** the file was modified or damaged.
    ///
    /// These cases are intentionally indistinguishable.
    #[error("wrong password or key file, or the file is damaged")]
    Authentication,
    /// The operating system's random number generator failed.
    #[error("system random number generator failed")]
    Rng,
}

/// Result alias used throughout the crate.
pub type Result<T> = core::result::Result<T, Error>;
