//! PassVault: a password manager that never touches the network.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    match vault_app::run::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            // A windowed program has no terminal to print to; the message goes to the error stream anyway
            // for anyone who started it from one.
            #[allow(clippy::print_stderr)]
            {
                eprintln!("passvault: {message}");
            }
            std::process::ExitCode::FAILURE
        }
    }
}
