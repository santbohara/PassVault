//! Error type for `vault-core`.
//!
//! Errors never contain secrets, file contents or key material, and cryptographic failures are
//! deliberately coarse so they cannot be used as an oracle.

/// Everything that can go wrong in `vault-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The data does not start with the `PassVault` magic bytes.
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
    /// The decrypted vault data could not be decoded.
    #[error("vault data is malformed")]
    Malformed,
    /// The vault data uses a schema this version does not understand.
    #[error("unsupported vault schema version {0}")]
    UnsupportedSchema(u32),
    /// The vault data decoded but breaks a rule of the data model.
    #[error("invalid vault data: {0}")]
    Invalid(&'static str),
    /// An item is larger or more numerous than the supported limits.
    #[error("limit exceeded: {0}")]
    Limit(&'static str),
    /// The referenced entry, group or version does not exist.
    #[error("{0} not found")]
    NotFound(&'static str),
    /// The requested change is not allowed (for example, deleting the root group).
    #[error("not allowed: {0}")]
    NotAllowed(&'static str),
    /// A password or key file is required.
    #[error("a password or a key file is required")]
    EmptyCredentials,
    /// One-time-password settings are invalid.
    #[error("invalid one-time-password settings: {0}")]
    Totp(&'static str),
    /// Password or passphrase generator settings are invalid.
    #[error("invalid generator settings: {0}")]
    Generator(&'static str),
}

/// Result alias used throughout the crate.
pub type Result<T> = core::result::Result<T, Error>;
