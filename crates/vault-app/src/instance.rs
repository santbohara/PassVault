//! One PassVault per settings folder.
//!
//! Starting the program while it is already running must not start a second copy. With "Start minimised"
//! a second copy would also hide in the tray without showing anything, and double-clicking again would
//! pile up more of them. So the first copy keeps a lock on a small file next to the settings. A copy that
//! starts later finds the lock, leaves a request file beside it ("show your window") and exits. The first
//! copy looks for that file a few times a second and brings its window to the front.
//!
//! Only plain files are used: no network, no sockets, no extra libraries. The lock belongs to the
//! operating system and disappears when the program ends, however it ends, so a crash cannot leave a stale
//! lock behind. Each settings folder has its own lock, so a portable copy on a stick does not get in the
//! way of the installed one. If anything here fails (a read-only folder, for instance) the program starts
//! anyway: being unable to open your passwords is worse than having two windows.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// The file the first copy holds a lock on.
const LOCK_FILE: &str = "instance.lock";
/// The file a later copy creates to ask the first one to show itself.
const REQUEST_FILE: &str = "show.request";

/// Proof that this is the first copy. Keep it for as long as the program runs: dropping it gives the lock up.
#[derive(Debug)]
pub struct Guard {
    /// Held, never read: the lock lives as long as this handle is open.
    _lock: File,
    request: PathBuf,
}

/// What [`claim`] found.
#[derive(Debug)]
pub enum Claim {
    /// Nobody else runs with this settings folder; this copy is the one.
    First(Guard),
    /// Another copy holds the lock.
    AlreadyRunning,
}

/// Tries to become the one copy that uses the settings folder `dir` (created if needed).
///
/// # Errors
/// The folder or the lock file cannot be used. The caller should carry on without the guard.
pub fn claim(dir: &Path) -> io::Result<Claim> {
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => {
            let request = dir.join(REQUEST_FILE);
            // A request left while nobody was listening is old news.
            let _ = fs::remove_file(&request);
            Ok(Claim::First(Guard {
                _lock: lock,
                request,
            }))
        }
        Err(TryLockError::WouldBlock) => Ok(Claim::AlreadyRunning),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Asks the copy that runs with the settings folder `dir` to show its window.
///
/// # Errors
/// The request file cannot be written.
pub fn ask_to_show(dir: &Path) -> io::Result<()> {
    fs::write(dir.join(REQUEST_FILE), b"show\n")
}

impl Guard {
    /// Whether another copy asked for the window since the last call. Asking twice before this looks is
    /// still one request.
    #[must_use]
    pub fn take_request(&self) -> bool {
        fs::remove_file(&self.request).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("passvault-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn first(claim: Claim) -> Guard {
        match claim {
            Claim::First(guard) => guard,
            Claim::AlreadyRunning => panic!("expected to be the first copy"),
        }
    }

    #[test]
    fn the_first_copy_wins_and_a_second_one_is_told_so() {
        let dir = scratch("instance-second");
        let _guard = first(claim(&dir).unwrap());
        assert!(matches!(claim(&dir).unwrap(), Claim::AlreadyRunning));
        assert!(matches!(claim(&dir).unwrap(), Claim::AlreadyRunning));
    }

    #[test]
    fn the_lock_is_given_up_when_the_first_copy_ends() {
        let dir = scratch("instance-ends");
        drop(first(claim(&dir).unwrap()));
        let _again = first(claim(&dir).unwrap());
    }

    #[test]
    fn different_settings_folders_do_not_get_in_each_others_way() {
        let a = scratch("instance-a");
        let b = scratch("instance-b");
        let _first = first(claim(&a).unwrap());
        let _second = first(claim(&b).unwrap());
    }

    #[test]
    fn a_request_reaches_the_first_copy_exactly_once() {
        let dir = scratch("instance-request");
        let guard = first(claim(&dir).unwrap());
        assert!(!guard.take_request());
        ask_to_show(&dir).unwrap();
        ask_to_show(&dir).unwrap();
        assert!(guard.take_request());
        assert!(!guard.take_request());
    }

    #[test]
    fn a_request_left_before_the_first_copy_started_is_ignored() {
        let dir = scratch("instance-stale");
        ask_to_show(&dir).unwrap();
        let guard = first(claim(&dir).unwrap());
        assert!(!guard.take_request());
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_an_error_not_a_refusal_to_start() {
        let dir = scratch("instance-error");
        let in_the_way = dir.join("file");
        fs::write(&in_the_way, b"x").unwrap();
        assert!(claim(&in_the_way.join("below")).is_err());
    }
}
