//! Work that takes long enough to freeze the window (key derivation, importing) runs on a worker thread.
//!
//! The worker sends its result over a channel; a timer on the interface thread drains it. That keeps
//! every piece of interface state on one thread, with no locks. In tests the work runs immediately.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use slint::TimerMode;
use vault_core::Session;
use vault_store::VaultFile;
use zeroize::Zeroizing;

use super::{App, OpenVault};

/// The result of a background job.
pub(crate) enum Outcome {
    /// Opening a vault file.
    Unlocked {
        /// The file.
        path: PathBuf,
        /// The key file that was used.
        keyfile: Option<Zeroizing<Vec<u8>>>,
        /// The open vault, or why it did not open.
        result: Result<(VaultFile, Session), vault_store::Error>,
    },
    /// Creating a new vault, empty or imported.
    Created {
        /// Where it was written.
        path: PathBuf,
        /// The key file used.
        keyfile: Option<Zeroizing<Vec<u8>>>,
        /// The open vault and an import report if it came from KeePass, or a message for the user.
        result: Result<(VaultFile, Session, Option<String>), String>,
    },
    /// Changing the master password: the vault comes back whether or not it worked.
    MasterChanged {
        /// The vault, handed back.
        ov: Box<OpenVault>,
        /// The new key file, to keep for later checks.
        keyfile: Option<Zeroizing<Vec<u8>>>,
        /// Whether the vault now has the new password and key file, even if saving it failed.
        switched: bool,
        /// Success, or a message for the user.
        result: Result<(), String>,
    },
    /// How long one balanced key derivation took on this computer.
    Benchmark(Duration),
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outcome")
    }
}

pub(crate) struct Jobs {
    inline: bool,
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    pending: usize,
    /// Whether the user is waiting for a job (the curtain is up). Measuring the computer's speed is not one.
    waiting: bool,
}

impl Jobs {
    pub(crate) fn new(inline: bool) -> Self {
        let (tx, rx) = channel();
        Self {
            inline,
            tx,
            rx,
            pending: 0,
            waiting: false,
        }
    }

    /// Whether the user is waiting for a task to finish. The curtain stops the mouse, not the keyboard: a
    /// second Enter on the unlock screen must not start a second unlock.
    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting
    }
}

impl App {
    /// Runs `job` off the interface thread and then hands its result to [`App::finish`]. While it runs
    /// the window shows `busy`.
    pub(crate) fn run_job(&mut self, busy: &str, job: impl FnOnce() -> Outcome + Send + 'static) {
        if self.jobs.inline {
            let outcome = job();
            self.finish(outcome);
            return;
        }
        if !busy.is_empty() {
            self.jobs.waiting = true;
            self.set_busy(busy);
        }
        self.jobs.pending += 1;
        let tx = self.jobs.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("passvault-worker".into())
            .spawn(move || {
                let _ = tx.send(job());
            });
        if spawned.is_err() {
            self.jobs.pending -= 1;
            self.jobs.waiting = false;
            self.set_busy("");
            self.toast("Could not start a background task.", true);
            return;
        }
        let me = self.me.clone();
        self.poll_timer
            .start(TimerMode::Repeated, Duration::from_millis(40), move || {
                if let Some(app) = me.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    app.poll_jobs();
                }
            });
    }

    /// Collects finished jobs. Called by the timer; tests call it directly.
    pub fn poll_jobs(&mut self) {
        while let Ok(outcome) = self.jobs.rx.try_recv() {
            self.jobs.pending = self.jobs.pending.saturating_sub(1);
            if !matches!(outcome, Outcome::Benchmark(_)) {
                self.jobs.waiting = false;
                self.set_busy("");
            }
            self.finish(outcome);
        }
        if self.jobs.pending == 0 {
            self.poll_timer.stop();
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Unlocked {
                path,
                keyfile,
                result,
            } => self.finish_unlock(path, keyfile, result),
            Outcome::Created {
                path,
                keyfile,
                result,
            } => self.finish_create(path, keyfile, result),
            Outcome::MasterChanged {
                ov,
                keyfile,
                switched,
                result,
            } => self.finish_master(ov, keyfile, switched, result),
            Outcome::Benchmark(time) => self.finish_benchmark(time),
        }
    }
}
