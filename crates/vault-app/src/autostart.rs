//! Starting PassVault when the user signs in to their computer.
//!
//! This is a setting of the program, not something only an installer can do, so it works the same for a
//! package, an `AppImage` or a program copied into a folder:
//!
//! - Linux: a desktop entry in `~/.config/autostart/` (the freedesktop autostart standard).
//! - macOS: a launch agent in `~/Library/LaunchAgents/`.
//! - Windows: a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, written with the
//!   `reg.exe` program that ships with Windows (no extra library).
//!
//! Only the current user's own startup list is touched, never anything system-wide. Whether the window
//! then opens or stays in the tray is decided by the "Start minimised" setting.
//!
//! The text of the entries is built by plain functions that are tested on every system; the code that
//! writes them is the thin part. The controller talks to it through [`Autostart`], so tests never touch
//! the real startup list.

use std::path::{Path, PathBuf};

/// Reads and changes whether PassVault starts at sign-in.
pub trait Autostart {
    /// Whether the entry exists now.
    fn is_enabled(&self) -> bool;

    /// Whether this system can do it at all.
    fn is_supported(&self) -> bool;

    /// Adds or removes the entry.
    ///
    /// # Errors
    /// A message for the user if the entry could not be written or removed.
    fn set(&self, enabled: bool) -> Result<(), String>;
}

/// The real startup list of this computer.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemAutostart;

/// The program the entry should start. An `AppImage` runs from a temporary mount that disappears when it
/// exits, so it must start the `.AppImage` file itself, which it names in `APPIMAGE`.
fn program_to_start() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(appimage));
    }
    std::env::current_exe().ok()
}

// ---- Text of the entries (pure, tested everywhere) -------------------------------------------------

/// Quotes a path as one argument of a desktop entry's `Exec` line, following the freedesktop rules: wrap
/// in double quotes and put a backslash before `"`, `` ` ``, `$` and `\`. A literal percent sign is
/// doubled because `%` starts a field code.
#[must_use]
pub fn desktop_exec_quote(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of `~/.config/autostart/passvault.desktop`.
#[must_use]
pub fn desktop_entry(program: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=PassVault\n\
         Comment=Offline password manager\n\
         Exec={}\n\
         Icon=passvault\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        desktop_exec_quote(program)
    )
}

/// Escapes text for an XML property list.
fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The text of the macOS launch agent.
#[must_use]
pub fn launch_agent(program: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>org.passvault.app</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         </dict>\n\
         </plist>\n",
        xml_escape(&program.to_string_lossy())
    )
}

/// The value stored in the Windows `Run` key: the program's path in quotes, so spaces in it are safe.
#[must_use]
pub fn windows_run_value(program: &Path) -> String {
    format!("\"{}\"", program.to_string_lossy().replace('"', ""))
}

// ---- Where the entries live ------------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn entry_path() -> Option<PathBuf> {
    // `dirs::config_dir` honours `XDG_CONFIG_HOME` and falls back to `~/.config`.
    dirs::config_dir().map(|d| d.join("autostart").join("passvault.desktop"))
}

#[cfg(target_os = "macos")]
fn entry_path() -> Option<PathBuf> {
    dirs::home_dir().map(|d| {
        d.join("Library")
            .join("LaunchAgents")
            .join("org.passvault.app.plist")
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn entry_text(program: &Path) -> String {
    #[cfg(target_os = "linux")]
    {
        desktop_entry(program)
    }
    #[cfg(target_os = "macos")]
    {
        launch_agent(program)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Autostart for SystemAutostart {
    fn is_enabled(&self) -> bool {
        entry_path().is_some_and(|p| p.is_file())
    }

    fn is_supported(&self) -> bool {
        entry_path().is_some()
    }

    fn set(&self, enabled: bool) -> Result<(), String> {
        let path = entry_path().ok_or("This computer has no place for startup entries.")?;
        if enabled {
            let program =
                program_to_start().ok_or("Cannot find out where PassVault is installed.")?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
            }
            std::fs::write(&path, entry_text(&program))
                .map_err(|e| format!("Cannot write {}: {e}", path.display()))
        } else {
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("Cannot remove {}: {e}", path.display())),
            }
        }
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VALUE: &str = "PassVault";

/// Runs `reg.exe` without flashing a console window.
#[cfg(windows)]
fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

#[cfg(windows)]
impl Autostart for SystemAutostart {
    fn is_enabled(&self) -> bool {
        reg(&["query", RUN_KEY, "/v", RUN_VALUE]).is_ok_and(|o| o.status.success())
    }

    fn is_supported(&self) -> bool {
        true
    }

    fn set(&self, enabled: bool) -> Result<(), String> {
        let output = if enabled {
            let program =
                program_to_start().ok_or("Cannot find out where PassVault is installed.")?;
            let value = windows_run_value(&program);
            reg(&[
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &value, "/f",
            ])
        } else if self.is_enabled() {
            reg(&["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
        } else {
            return Ok(());
        }
        .map_err(|e| format!("Cannot run reg.exe: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "Windows refused the change: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
impl Autostart for SystemAutostart {
    fn is_enabled(&self) -> bool {
        false
    }

    fn is_supported(&self) -> bool {
        false
    }

    fn set(&self, _enabled: bool) -> Result<(), String> {
        Err("Starting at sign-in is not supported on this system.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_paths_are_quoted_for_desktop_entries() {
        assert_eq!(
            desktop_exec_quote(Path::new("/opt/Pass Vault/passvault")),
            "\"/opt/Pass Vault/passvault\""
        );
        // The characters the standard says to escape, and a percent sign that must not become a field code.
        assert_eq!(
            desktop_exec_quote(Path::new(r#"/a"b`c$d\e%f"#)),
            r#""/a\"b\`c\$d\\e%%f""#
        );
    }

    #[test]
    fn the_desktop_entry_starts_the_program_and_names_the_icon() {
        let text = desktop_entry(Path::new("/usr/bin/passvault"));
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nExec=\"/usr/bin/passvault\"\n"));
        assert!(text.contains("\nIcon=passvault\n"));
        assert!(text.contains("\nTerminal=false\n"));
        assert!(
            !text.contains("NoDisplay"),
            "an autostart entry must not hide the program elsewhere"
        );
    }

    #[test]
    fn the_launch_agent_escapes_xml_and_runs_at_login() {
        let text = launch_agent(Path::new("/Apps/A&B <x>/passvault"));
        assert!(text.contains("<string>/Apps/A&amp;B &lt;x&gt;/passvault</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(text.contains("<string>org.passvault.app</string>"));
    }

    #[test]
    fn the_windows_value_is_quoted_and_cannot_break_out_of_the_quotes() {
        assert_eq!(
            windows_run_value(Path::new(r"C:\Program Files\PassVault\passvault.exe")),
            r#""C:\Program Files\PassVault\passvault.exe""#
        );
        assert_eq!(
            windows_run_value(Path::new(r#"C:\a"b\p.exe"#)),
            r#""C:\ab\p.exe""#
        );
    }
}
