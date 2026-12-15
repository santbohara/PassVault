//! [`VaultFile`]: a vault file that is open for editing.

use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use sha2::{Digest, Sha256};
use vault_core::{
    Credentials, Session,
    format::{HEADER_LEN, MAX_PAYLOAD_LEN},
};

use crate::{
    backup,
    error::{Error, IoContext, Result},
};

/// Largest file that can possibly be a vault.
const MAX_FILE_LEN: u64 = HEADER_LEN as u64 + MAX_PAYLOAD_LEN;

/// How a vault file is stored.
#[derive(Debug, Clone)]
pub struct Options {
    /// How many backups to keep. `0` turns backups off.
    pub backups_to_keep: usize,
    /// Where backups go. `None` means a `<file>.backups` folder next to the vault.
    pub backup_dir: Option<PathBuf>,
    /// Don't make a new backup if the newest one is younger than this. Stops a burst of quick saves from
    /// pushing every older backup out. `Duration::ZERO` backs up on every save.
    pub min_backup_interval: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            backups_to_keep: 5,
            backup_dir: None,
            min_backup_interval: Duration::from_secs(600),
        }
    }
}

/// What a save did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    /// The backup made of the previous file, if one was made.
    pub backup: Option<PathBuf>,
}

type Digest32 = [u8; 32];

fn digest(bytes: &[u8]) -> Digest32 {
    Sha256::digest(bytes).into()
}

/// A vault file held open for editing: locked against other PassVault processes, with a record of what
/// was last read or written so that outside changes are noticed.
///
/// Dropping it releases the lock.
#[derive(Debug)]
pub struct VaultFile {
    path: PathBuf,
    /// Held for its lock; released when dropped.
    _lock: File,
    last_seen: Digest32,
    options: Options,
}

impl VaultFile {
    /// Opens an existing vault file and returns its bytes.
    ///
    /// Symbolic links are followed once, so that saving replaces the real file and leaves the link alone.
    ///
    /// # Errors
    /// [`Error::Locked`] if another process has it open, [`Error::NotAFile`], [`Error::TooLarge`], or an
    /// operating-system error.
    pub fn open(path: &Path, options: Options) -> Result<(Self, Vec<u8>)> {
        let path = fs::canonicalize(path).context("finding the vault file")?;
        if !fs::metadata(&path)
            .context("reading the vault file's details")?
            .is_file()
        {
            return Err(Error::NotAFile);
        }
        let lock = acquire_lock(&path)?;
        let bytes = read_limited(&path, MAX_FILE_LEN)?;
        let last_seen = digest(&bytes);
        Ok((
            Self {
                path,
                _lock: lock,
                last_seen,
                options,
            },
            bytes,
        ))
    }

    /// Creates a new vault file with the given contents. Refuses to overwrite anything.
    ///
    /// # Errors
    /// [`Error::Exists`] if something is already at `path`, [`Error::Locked`], or an operating-system
    /// error (for example, the folder does not exist).
    pub fn create(path: &Path, bytes: &[u8], options: Options) -> Result<Self> {
        let file_name = path.file_name().ok_or(Error::NotAFile)?;
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let path = fs::canonicalize(parent)
            .context("finding the folder")?
            .join(file_name);
        if fs::symlink_metadata(&path).is_ok() {
            return Err(Error::Exists);
        }
        let lock = acquire_lock(&path)?;
        // Look again now that we hold the lock.
        if fs::symlink_metadata(&path).is_ok() {
            return Err(Error::Exists);
        }
        write_atomically(&path, bytes)?;
        Ok(Self {
            path,
            _lock: lock,
            last_seen: digest(bytes),
            options,
        })
    }

    /// The vault file's real path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where backups of this vault are kept.
    #[must_use]
    pub fn backup_dir(&self) -> PathBuf {
        self.options
            .backup_dir
            .clone()
            .unwrap_or_else(|| backup::default_dir(&self.path))
    }

    /// Whether the file on disk differs from what this program last read or wrote.
    ///
    /// # Errors
    /// [`Error::Missing`] if the file was deleted or moved away; otherwise an operating-system error.
    pub fn has_changed(&self) -> Result<bool> {
        match read_limited(&self.path, MAX_FILE_LEN) {
            Ok(bytes) => Ok(digest(&bytes) != self.last_seen),
            Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                Err(Error::Missing)
            }
            Err(other) => Err(other),
        }
    }

    /// Reads the file again and treats what it holds as the new baseline. Use it after an outside change
    /// to load the other version.
    ///
    /// # Errors
    /// [`Error::Missing`], [`Error::TooLarge`], or an operating-system error.
    pub fn reload(&mut self) -> Result<Vec<u8>> {
        let bytes = read_limited(&self.path, MAX_FILE_LEN).map_err(missing_if_not_found)?;
        self.last_seen = digest(&bytes);
        Ok(bytes)
    }

    /// Saves `bytes` as the new contents, unless something else changed the file in the meantime.
    ///
    /// The previous file is backed up first (see [`Options`]); then the new file is written beside it,
    /// flushed to disk and renamed into place.
    ///
    /// # Errors
    /// [`Error::ExternalChange`] or [`Error::Missing`] if the file is not what it was (nothing is
    /// written; use [`VaultFile::save_overwriting`] to force it), or an operating-system error (the old
    /// file is left untouched).
    pub fn save(&mut self, bytes: &[u8]) -> Result<SaveReport> {
        if self.has_changed()? {
            return Err(Error::ExternalChange);
        }
        self.write(bytes)
    }

    /// Like [`VaultFile::save`] but replaces whatever is on disk, even if it was changed by something
    /// else or deleted. The outside version is still kept as a backup when one exists.
    ///
    /// # Errors
    /// An operating-system error (the old file is left untouched).
    pub fn save_overwriting(&mut self, bytes: &[u8]) -> Result<SaveReport> {
        self.write(bytes)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<SaveReport> {
        let backup = if self.path.exists() {
            backup::rotate(
                &self.path,
                &self.backup_dir(),
                self.options.backups_to_keep,
                self.options.min_backup_interval,
            )?
        } else {
            None
        };
        write_atomically(&self.path, bytes)?;
        self.last_seen = digest(bytes);
        Ok(SaveReport { backup })
    }

    /// Opens a vault file and unlocks it. If the credentials are wrong the file is released again.
    ///
    /// # Errors
    /// Any error from [`VaultFile::open`], or [`Error::Core`] (for example, wrong password).
    pub fn open_session(
        path: &Path,
        credentials: &Credentials,
        options: Options,
    ) -> Result<(Self, Session)> {
        let (file, bytes) = Self::open(path, options)?;
        let session = Session::open(&bytes, credentials)?;
        Ok((file, session))
    }

    /// Creates a new vault file from a new session and marks the session as saved.
    ///
    /// # Errors
    /// Any error from [`VaultFile::create`] or from encrypting.
    pub fn create_session(path: &Path, session: &mut Session, options: Options) -> Result<Self> {
        let sealed = session.seal()?;
        let file = Self::create(path, &sealed.bytes, options)?;
        session.mark_saved(sealed.revision);
        Ok(file)
    }

    /// Encrypts and saves a session (see [`VaultFile::save`]), and marks it saved on success. Changes made
    /// to the session while the file was being written stay marked as unsaved.
    ///
    /// # Errors
    /// As for [`VaultFile::save`], plus encryption errors.
    pub fn save_session(&mut self, session: &mut Session) -> Result<SaveReport> {
        let sealed = session.seal()?;
        let report = self.save(&sealed.bytes)?;
        session.mark_saved(sealed.revision);
        Ok(report)
    }

    /// Like [`VaultFile::save_session`] but overwrites outside changes (see [`VaultFile::save_overwriting`]).
    ///
    /// # Errors
    /// As for [`VaultFile::save_overwriting`], plus encryption errors.
    pub fn save_session_overwriting(&mut self, session: &mut Session) -> Result<SaveReport> {
        let sealed = session.seal()?;
        let report = self.save_overwriting(&sealed.bytes)?;
        session.mark_saved(sealed.revision);
        Ok(report)
    }
}

fn missing_if_not_found(error: Error) -> Error {
    match error {
        Error::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => Error::Missing,
        other => other,
    }
}

/// Takes the exclusive lock for `vault_path`, using a hidden sidecar file.
///
/// The lock lives on a separate file because the vault file itself is replaced on every save, and a
/// lock on a replaced file protects nothing. The sidecar is deliberately never deleted: removing it while
/// another process is about to lock it would let two processes each hold a lock on different files.
fn acquire_lock(vault_path: &Path) -> Result<File> {
    let name = vault_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault");
    let lock_path = vault_path.with_file_name(format!(".{name}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .context("opening the lock file")?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Locked),
        Err(TryLockError::Error(source)) => Err(Error::Io {
            operation: "locking the vault",
            source,
        }),
    }
}

/// Reads a whole file, refusing anything longer than `limit` bytes.
fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .context("opening the vault file")?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .context("reading the vault file")?;
    if bytes.len() as u64 > limit {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

fn random_suffix() -> Result<String> {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(|e| Error::Io {
        operation: "getting random bytes",
        source: std::io::Error::other(e.to_string()),
    })?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a `String` cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// Creates a new file that only the current user can read.
fn create_private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Replaces `path` with `bytes` so that a crash leaves either the old file or the new one, never a mix.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or(Error::NotAFile)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("vault");
    let temp = dir.join(format!(".{name}.{}.tmp", random_suffix()?));

    let outcome = (|| -> Result<()> {
        let mut file = create_private(&temp).context("creating the temporary file")?;
        file.write_all(bytes).context("writing the vault")?;
        file.sync_all().context("flushing the vault to disk")?;
        drop(file);
        rename_into_place(&temp, path)?;
        sync_directory(dir);
        Ok(())
    })();

    if outcome.is_err() {
        let _ = fs::remove_file(&temp);
    }
    outcome
}

/// Renames, retrying briefly on Windows where virus scanners and sync clients often hold a file open for
/// a moment.
fn rename_into_place(from: &Path, to: &Path) -> Result<()> {
    let attempts = if cfg!(windows) { 8 } else { 1 };
    let mut last = None;
    for attempt in 0..attempts {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(60));
        }
    }
    Err(Error::Io {
        operation: "replacing the vault file",
        source: last.unwrap_or_else(|| std::io::Error::other("rename failed")),
    })
}

/// Flushes the folder entry so the rename itself survives a power cut. Best effort; not possible on
/// every platform.
#[cfg(unix)]
fn sync_directory(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_directory(_dir: &Path) {}
