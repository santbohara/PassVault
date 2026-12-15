//! Writing to standard output (results) and standard error (messages), so that output can be piped.

use std::io::{self, Write};

/// Writes to standard output. A closed pipe (for example `| head`) is not an error worth reporting.
pub(crate) fn say(text: &str) -> Result<(), String> {
    match io::stdout()
        .write_all(text.as_bytes())
        .and_then(|()| io::stdout().flush())
    {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(format!("cannot write output: {e}")),
        _ => Ok(()),
    }
}

/// Writes a message to standard error.
pub(crate) fn note(text: &str) {
    let mut stderr = io::stderr();
    // Nothing useful can be done if the message cannot be shown.
    let _ = stderr.write_all(text.as_bytes());
    let _ = stderr.flush();
}
