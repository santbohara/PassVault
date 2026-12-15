//! The two ways a command can fail, which exit with different codes.

use crate::args::UsageError;

#[derive(Debug)]
pub(crate) enum CliError {
    /// The command line was wrong: exit code 2, with a hint about `--help`.
    Usage(String),
    /// The command was understood but could not be done: exit code 1.
    Failed(String),
}

impl From<UsageError> for CliError {
    fn from(error: UsageError) -> Self {
        Self::Usage(error.0)
    }
}

impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

pub(crate) type CliResult = Result<(), CliError>;
