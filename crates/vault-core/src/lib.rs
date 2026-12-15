//! PassVault core: the encrypted file format, the vault model and everything that works on it.
//!
//! This crate performs **no file access, no UI and no networking**; it turns values into bytes and back.
//! It never reads a clock either: every operation that records a time takes it as an argument, which
//! keeps the core deterministic and easy to test. It contains no `unsafe` code. The byte-level format
//! is specified in `docs/FORMAT.md`; the code and that document must always agree, which the
//! known-answer tests enforce.
//!
//! * [`Vault`]: groups, entries, history, attachments and the recycle bin, with every rule checked.
//! * [`Session`]: a vault together with its key, so that saving does not repeat the slow key derivation.
//! * [`generator`]: random passwords and passphrases. [`Totp`]: one-time codes.
//! * [`search`]: a snapshot index for searching as you type.
//! * [`mod@format`], [`kdf`]: the container underneath, for tools that need the raw layer.
//!
//! Reading and writing files is `vault-store`'s job; importing KeePass databases is `vault-import`'s.
//!
//! # Typical flow
//!
//! ```
//! use vault_core::{Credentials, Fields, Secret, Session, Vault, kdf::KdfParams};
//!
//! # fn main() -> vault_core::Result<()> {
//! let now = 1_700_000_000; // Unix seconds; the caller supplies the time
//! let mut vault = Vault::new("Personal", now)?;
//! let root = vault.root();
//! vault.add_entry(
//!     root,
//!     Fields { title: "Example".into(), password: Secret::new("s3cret"), ..Fields::default() },
//!     now,
//! )?;
//!
//! // Encrypt. (The minimum cost keeps this example quick; real vaults use `KdfParams::default()`.)
//! let params = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1)?;
//! let credentials = Credentials::new("correct horse battery staple", None);
//! let mut session = Session::create(vault, &credentials, params)?;
//! let sealed = session.seal()?; // the bytes to write to a file
//! session.mark_saved(sealed.revision);
//!
//! // Decrypt.
//! let reopened = Session::open(&sealed.bytes, &credentials)?;
//! assert_eq!(reopened.vault().entries()[0].fields.title, "Example");
//! assert!(Session::open(&sealed.bytes, &Credentials::new("wrong", None)).is_err());
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod credentials;
pub mod error;
pub mod format;
pub mod generator;
pub mod ids;
pub mod kdf;
pub mod limits;
pub mod model;
mod payload;
pub mod search;
pub mod secret;
pub mod session;
pub mod totp;
pub mod vault;

#[cfg(test)]
mod kat;
#[cfg(test)]
mod vault_tests;

pub use credentials::Credentials;
pub use error::{Error, Result};
pub use ids::{EntryId, GroupId};
pub use model::{Attachment, CustomField, Entry, Fields, Group, Settings, Timestamp, Version};
pub use secret::{Secret, SecretBytes};
pub use session::{Sealed, Session};
pub use totp::Totp;
pub use vault::Vault;
