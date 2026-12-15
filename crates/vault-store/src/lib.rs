//! Reading and writing vault files safely.
//!
//! `vault-core` turns a vault into bytes; this crate puts those bytes on disk without ever risking the
//! only copy:
//!
//! * **Atomic saves.** The new file is written next to the old one, flushed to disk, and then renamed
//!   over it. After a crash or power cut you have either the complete old file or the complete new one,
//!   never half of each.
//! * **Single writer.** A sidecar lock file keeps two PassVault processes from editing one vault.
//! * **External-change detection.** Before overwriting, the file on disk is compared with what was last
//!   read or written. If something else changed it (a sync tool, another machine, a restore), the save
//!   stops and the caller decides.
//! * **Rolling backups.** Before a file is replaced, a copy of it is kept in a backups folder, newest few
//!   only. They are already encrypted, so they are as safe as the vault itself.
//!
//! It contains no `unsafe` code and does not touch the network.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod backup;
mod error;
mod file;

pub use backup::format_utc;
pub use error::{Error, Result};
pub use file::{Options, SaveReport, VaultFile};
