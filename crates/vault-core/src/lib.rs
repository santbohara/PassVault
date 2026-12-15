//! PassVault core: the encrypted file format, key derivation and encryption.
//!
//! This crate performs **no I/O, no UI and no networking**; it turns bytes into bytes. It contains no
//! `unsafe` code. The byte-level format is specified in `docs/FORMAT.md`; the code and that document
//! must always agree, which the known-answer tests enforce.
//!
//! # Typical flow
//!
//! ```
//! use vault_core::{format, kdf::KdfParams};
//!
//! # fn main() -> vault_core::Result<()> {
//! let params = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1)?;
//! let (master_key, file) = format::create(b"correct horse", None, params, b"secret payload")?;
//!
//! let unlocked = format::unlock(b"correct horse", None, &file)?;
//! assert_eq!(&unlocked.plaintext[..], b"secret payload");
//!
//! // Later saves re-use the master key (no second KDF run) with a fresh nonce and salt.
//! let saved = format::seal(&master_key, &unlocked.header.kdf, &unlocked.header.kdf_salt, b"new payload")?;
//! assert_eq!(&format::open(&master_key, &saved)?[..], b"new payload");
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod error;
pub mod format;
pub mod kdf;
pub mod secret;

#[cfg(test)]
mod kat;

pub use error::{Error, Result};
