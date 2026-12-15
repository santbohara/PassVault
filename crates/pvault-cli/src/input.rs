//! Reading passwords and key files.
//!
//! Passwords come from a hidden prompt on the terminal, or, for scripts and tests, from standard input
//! (`--password-stdin`). They are never read from the command line or from an environment variable,
//! because both are visible to other users of the machine.

use std::{
    fs::File,
    io::{self, BufRead, Read},
    path::Path,
};

use vault_core::{Credentials, Secret, SecretBytes};

/// The biggest key file that will be read.
const MAX_KEYFILE_LEN: u64 = 64 * 1024 * 1024;

pub(crate) struct Passwords {
    from_stdin: bool,
}

impl Passwords {
    pub(crate) fn new(from_stdin: bool) -> Self {
        Self { from_stdin }
    }

    /// Asks for one password.
    pub(crate) fn ask(&self, prompt: &str) -> Result<Secret, String> {
        if self.from_stdin {
            return read_stdin_line();
        }
        crate::out::note(prompt);
        rpassword::read_password().map(Secret::new).map_err(|e| {
            format!(
                "cannot read a password from the terminal ({e}); use --password-stdin to pipe it in"
            )
        })
    }

    /// Asks for a new password twice (once, when piped in), and refuses an empty one.
    pub(crate) fn ask_new(&self, prompt: &str) -> Result<Secret, String> {
        let first = self.ask(prompt)?;
        if first.is_empty() {
            return Err("the password must not be empty".to_owned());
        }
        if !self.from_stdin {
            let again = self.ask("Repeat it: ")?;
            if first != again {
                return Err("the two passwords do not match".to_owned());
            }
        }
        Ok(first)
    }
}

/// One line of standard input, without its line ending. Nothing else is trimmed: spaces can be part of a
/// password.
fn read_stdin_line() -> Result<Secret, String> {
    let mut line = String::with_capacity(256);
    let read = io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("cannot read standard input: {e}"))?;
    if read == 0 {
        return Err("expected a password on standard input, found nothing".to_owned());
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(Secret::new(line))
}

/// Reads a key file, refusing anything unreasonably large.
pub(crate) fn read_keyfile(path: &str) -> Result<SecretBytes, String> {
    let mut bytes = Vec::new();
    File::open(Path::new(path))
        .and_then(|file| file.take(MAX_KEYFILE_LEN + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read the key file {path}: {e}"))?;
    let bytes = SecretBytes::new(bytes);
    if bytes.len() as u64 > MAX_KEYFILE_LEN {
        return Err(format!("the key file {path} is too large"));
    }
    Ok(bytes)
}

/// Builds the credentials for a PassVault vault from a password and an optional key file.
pub(crate) fn credentials(password: &Secret, keyfile: Option<&SecretBytes>) -> Credentials {
    Credentials::new(password.expose(), keyfile.map(SecretBytes::expose))
}
