//! `pvault`: the headless PassVault command line.
//!
//! It works on vault files directly, with no window and no network, which makes it useful for scripts,
//! for importing a KeePass database, and for checking the core before the graphical app exists.
//!
//! Passwords are read from a hidden prompt, or from standard input with `--password-stdin`. They are
//! never accepted as arguments or environment variables, which other users of the machine can see.

#![forbid(unsafe_code)]

mod args;
mod error;
mod generate;
mod import;
mod input;
mod misc;
mod out;
mod vault_cmds;

use std::{env, process::ExitCode};

use error::{CliError, CliResult};
use out::{note, say};

const USAGE: &str = "\
pvault: headless PassVault helper

USAGE:
    pvault <command> [options]

COMMANDS:
    gen [options]                         Generate a random password or passphrase
    new <file>                            Create an empty vault
    verify <file>                         Open a vault and check it
    list <file>                           List entries (never shows passwords)
    show <file> <entry>                   Show one entry; add --reveal to show secrets
    totp <file> <entry>                   Print the current one-time code
    add <file> <title>                    Add an entry
    import-kdbx <keepass-file> <new-file> Convert a KeePass 2 (.kdbx) database to a new vault
    inspect <file>                        Show a vault file's non-secret header
    selftest                              Run an in-memory encrypt/decrypt self-test

COMMON OPTIONS (commands that open a vault):
    --keyfile <path>       Also require this key file
    --password-stdin       Read the password from the first line of standard input instead of a prompt

Run `pvault <command> --help` for a command's options.
Passwords are never taken from arguments or environment variables.
";

const GEN_HELP: &str = "\
pvault gen: generate a random password or passphrase

    pvault gen [--length N] [--no-lower] [--no-upper] [--no-digits] [--no-symbols]
               [--exclude-ambiguous] [--symbols CHARS] [--count N]
    pvault gen --passphrase [--words N] [--separator TEXT] [--capitalize] [--number] [--count N]

Defaults: 20 characters from all four classes, or 6 words joined by '-'. The strength estimate is
printed to standard error so that standard output holds only the result.
";

const NEW_HELP: &str = "\
pvault new <file> [--name NAME] [--keyfile PATH] [--password-stdin]
                  [--memory-mib N] [--passes N] [--lanes N]

Creates a new vault file. It never overwrites an existing file. The key derivation defaults to
256 MiB, 3 passes, 4 lanes (about a second); lower limits are 64 MiB and 2 passes.
";

const IMPORT_HELP: &str = "\
pvault import-kdbx <keepass-file> <new-file> [--kdbx-keyfile PATH] [--no-kdbx-password]
                   [--keyfile PATH] [--password-stdin] [--memory-mib N] [--passes N] [--lanes N]

Reads a KeePass 2 database (KDBX 3 or 4) and writes a new PassVault vault. The KeePass file is only
read, never changed. With --password-stdin, line 1 is the KeePass password (skipped with
--no-kdbx-password) and the next line is the new PassVault password.
";

fn help_for(command: &str) -> Option<&'static str> {
    match command {
        "gen" => Some(GEN_HELP),
        "new" => Some(NEW_HELP),
        "import-kdbx" => Some(IMPORT_HELP),
        "verify" | "list" | "show" | "totp" | "add" | "inspect" | "selftest" => Some(USAGE),
        _ => None,
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let result = run(&arguments);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Failed(message)) => {
            note(&format!("pvault: {message}\n"));
            ExitCode::FAILURE
        }
        Err(CliError::Usage(message)) => {
            note(&format!("pvault: {message}\nTry `pvault --help`.\n"));
            ExitCode::from(2)
        }
    }
}

fn run(arguments: &[String]) -> CliResult {
    let Some((command, rest)) = arguments.split_first() else {
        note(USAGE);
        return Err(CliError::Usage("no command given".to_owned()));
    };
    if matches!(rest, [flag] if flag == "--help" || flag == "-h")
        && let Some(text) = help_for(command)
    {
        return Ok(say(text)?);
    }
    match command.as_str() {
        "--help" | "-h" | "help" => Ok(say(USAGE)?),
        "--version" | "-V" => Ok(say(&format!("pvault {}\n", env!("CARGO_PKG_VERSION")))?),
        "gen" => generate::run(rest),
        "new" => vault_cmds::new(rest),
        "verify" => vault_cmds::verify(rest),
        "list" => vault_cmds::list(rest),
        "show" => vault_cmds::show(rest),
        "totp" => vault_cmds::totp(rest),
        "add" => vault_cmds::add(rest),
        "import-kdbx" => import::run(rest),
        "selftest" if rest.is_empty() => Ok(misc::selftest()?),
        "inspect" => match rest {
            [path] => Ok(misc::inspect(path)?),
            _ => Err(CliError::Usage("inspect needs exactly one file".to_owned())),
        },
        other => Err(CliError::Usage(format!("unknown command {other:?}"))),
    }
}
