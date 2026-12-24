//! The logic of the built-in file picker: what is in a folder, and whether a chosen name is acceptable.
//!
//! PassVault draws its own picker instead of calling the operating system's dialogs. Those dialogs run
//! large amounts of foreign code (shell extensions, network locations, cloud-drive integrations) inside
//! the process that holds the decrypted vault, and on some systems they reach out to the network.

use std::fs;
use std::path::{Path, PathBuf};

/// What every vault file's name ends in.
pub const VAULT_EXTENSION: &str = "pvault";

/// Directories with more entries than this are cut off (the rest are not shown).
const MAX_ITEMS: usize = 5000;

/// Which files to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Vault files (`.pvault`).
    Vaults,
    /// KeePass databases (`.kdbx`).
    KeePass,
    /// Spreadsheet-style text files (`.csv`, `.tsv`, `.txt`).
    Csv,
    /// Everything (key files can have any name).
    Anything,
}

impl Show {
    fn accepts(self, name: &str) -> bool {
        let lower = name.to_lowercase();
        match self {
            Self::Vaults => lower.ends_with(".pvault"),
            Self::KeePass => std::path::Path::new(&lower)
                .extension()
                .is_some_and(|e| e == "kdbx"),
            Self::Csv => std::path::Path::new(&lower)
                .extension()
                .is_some_and(|e| e == "csv" || e == "tsv" || e == "txt"),
            Self::Anything => true,
        }
    }

    /// A sentence telling the user what they are looking at.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Vaults => "Showing PassVault files (.pvault).",
            Self::KeePass => "Showing KeePass databases (.kdbx).",
            Self::Csv => "Showing CSV files (.csv, .tsv, .txt).",
            Self::Anything => "Showing all files.",
        }
    }
}

/// One line in the picker. `kind`: 0 folder, 1 file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The name without its folder.
    pub name: String,
    /// 0 folder, 1 file.
    pub kind: i32,
    /// For a file, its size ("48 KB").
    pub detail: String,
}

/// The folder being looked at.
#[derive(Debug, Clone)]
pub struct Browser {
    folder: PathBuf,
    show: Show,
}

impl Browser {
    /// Starts in `start` if it is a folder, else the home folder, else the current folder.
    #[must_use]
    pub fn new(start: &Path, show: Show) -> Self {
        let folder = if start.is_dir() {
            start.to_path_buf()
        } else {
            home()
        };
        Self { folder, show }
    }

    /// The folder being shown. Empty on Windows when listing drives.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The text for the path bar.
    #[must_use]
    pub fn label(&self) -> String {
        if self.folder.as_os_str().is_empty() {
            "This computer".to_owned()
        } else {
            self.folder.display().to_string()
        }
    }

    /// Changes what is shown.
    pub fn set_show(&mut self, show: Show) {
        self.show = show;
    }

    /// Goes to the parent folder. At the top of a drive on Windows this lists the drives. Returns false
    /// if there is nowhere to go.
    pub fn up(&mut self) -> bool {
        if let Some(parent) = self.folder.parent().filter(|p| !p.as_os_str().is_empty()) {
            self.folder = parent.to_path_buf();
            true
        } else if cfg!(windows) && !self.folder.as_os_str().is_empty() {
            self.folder = PathBuf::new();
            true
        } else {
            false
        }
    }

    /// Goes to the home folder.
    pub fn go_home(&mut self) {
        self.folder = home();
    }

    /// Opens the sub-folder `name` (or a drive, when listing drives).
    ///
    /// # Errors
    /// A message if it is not a folder or cannot be read.
    pub fn enter(&mut self, name: &str) -> Result<(), String> {
        let target = if self.folder.as_os_str().is_empty() {
            PathBuf::from(name)
        } else {
            self.folder.join(plain_name(name)?)
        };
        fs::read_dir(&target).map_err(|e| format!("Cannot open that folder: {}", describe(&e)))?;
        self.folder = target;
        Ok(())
    }

    /// What to list: folders first, then files, each alphabetical ignoring case. Names starting with a dot
    /// are hidden.
    #[must_use]
    pub fn items(&self) -> Vec<Item> {
        if self.folder.as_os_str().is_empty() {
            return drives();
        }
        let Ok(read) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for entry in read.flatten().take(MAX_ITEMS) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            // `metadata` follows symbolic links, so a link to a folder is a folder.
            let Ok(meta) = fs::metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                folders.push(Item {
                    name,
                    kind: 0,
                    detail: String::new(),
                });
            } else if meta.is_file() && self.show.accepts(&name) {
                let detail = size(meta.len());
                files.push(Item {
                    name,
                    kind: 1,
                    detail,
                });
            }
        }
        let key = |i: &Item| i.name.to_lowercase();
        folders.sort_by_key(key);
        files.sort_by_key(key);
        folders.extend(files);
        folders
    }

    /// The full path of an existing file chosen by name.
    ///
    /// # Errors
    /// A message if the name is not a plain file name, or the file is missing.
    pub fn existing(&self, name: &str) -> Result<PathBuf, String> {
        let path = self.folder.join(plain_name(name)?);
        match fs::metadata(&path) {
            Ok(m) if m.is_file() => Ok(path),
            Ok(_) => Err("That is not a file.".to_owned()),
            Err(_) => Err("That file does not exist.".to_owned()),
        }
    }

    /// The full path for a new file: the name must be a plain file name and must not exist yet. A vault
    /// always ends in `.pvault`, whatever dots its name holds ("J. Smith"): a file without it would not be
    /// listed when the user wants to open it. Other files get `extension` only if they have none.
    ///
    /// # Errors
    /// A message for the user.
    pub fn new_file(&self, name: &str, extension: &str) -> Result<PathBuf, String> {
        if self.folder.as_os_str().is_empty() {
            return Err("Open a drive first.".to_owned());
        }
        let mut name = plain_name(name)?.to_owned();
        let own = Path::new(&name).extension();
        let complete = if extension == VAULT_EXTENSION {
            own.is_some_and(|e| e.eq_ignore_ascii_case(extension))
        } else {
            own.is_some()
        };
        if !complete {
            name = format!("{name}.{extension}");
        }
        let path = self.folder.join(&name);
        if fs::symlink_metadata(&path).is_ok() {
            return Err(format!(
                "\"{name}\" already exists here. Choose another name."
            ));
        }
        Ok(path)
    }
}

/// Rejects anything that is not a single file or folder name (no separators, no `..`).
fn plain_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || name.chars().any(char::is_control);
    if bad {
        Err("Type just a file name, without folders.".to_owned())
    } else if cfg!(windows) && !windows_accepts(name) {
        Err("Windows does not allow that file name. Try one without < > : \" | ? *".to_owned())
    } else {
        Ok(name)
    }
}

/// Whether Windows can use this as a file name. A colon is the dangerous one: Windows would quietly write
/// the vault into a hidden part ("alternate stream") of another file.
fn windows_accepts(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or(name).trim_end();
    let reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| device.eq_ignore_ascii_case(d))
        || (device.len() == 4
            && device.is_char_boundary(3)
            && (device[..3].eq_ignore_ascii_case("COM")
                || device[..3].eq_ignore_ascii_case("LPT"))
            && device.ends_with(|c: char| c.is_ascii_digit() && c != '0'));
    !reserved && !name.contains(['<', '>', ':', '"', '|', '?', '*']) && !name.ends_with(['.', ' '])
}

/// A file name (without an extension) made from a vault's name: what no system allows becomes a dash.
/// Empty if nothing usable is left.
#[must_use]
pub fn file_stem_for(vault_name: &str) -> String {
    let stem: String = vault_name
        .trim()
        .chars()
        .take(80)
        .map(|c| {
            if c.is_control() || r#"/\<>:"|?*"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = stem.trim_matches(['.', ' ', '-']);
    if windows_accepts(stem) {
        stem.to_owned()
    } else {
        String::new()
    }
}

fn home() -> PathBuf {
    dirs::home_dir()
        .filter(|p| p.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn drives() -> Vec<Item> {
    ('A'..='Z')
        .map(|letter| format!("{letter}:\\"))
        .filter(|root| Path::new(root).exists())
        .map(|root| Item {
            name: root,
            kind: 0,
            detail: String::new(),
        })
        .collect()
}

fn describe(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied",
        std::io::ErrorKind::NotFound => "it no longer exists",
        _ => "it could not be read",
    }
}

/// `48 KB`, `1.2 MB`.
#[must_use]
pub fn size(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // a rounded display value
    let b = bytes as f64;
    if bytes < 1000 {
        format!("{bytes} B")
    } else if bytes < 1_000_000 {
        format!("{:.0} KB", b / 1000.0)
    } else {
        format!("{:.1} MB", b / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh empty folder, unique per call so tests can run side by side.
    fn scratch(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "passvault-picker-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn populated() -> PathBuf {
        let dir = scratch("items");
        fs::create_dir(dir.join("beta")).unwrap();
        fs::create_dir(dir.join("Alpha")).unwrap();
        fs::create_dir(dir.join(".hidden")).unwrap();
        fs::write(dir.join("b.pvault"), vec![0; 2500]).unwrap();
        fs::write(dir.join("A.PVAULT"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        fs::write(dir.join("old.kdbx"), b"x").unwrap();
        fs::write(dir.join(".secret.pvault"), b"x").unwrap();
        dir
    }

    #[test]
    fn lists_folders_first_then_matching_files_sorted_without_hidden() {
        let dir = populated();
        let mut b = Browser::new(&dir, Show::Vaults);
        let names: Vec<_> = b.items().into_iter().map(|i| (i.name, i.kind)).collect();
        assert_eq!(
            names,
            vec![
                ("Alpha".into(), 0),
                ("beta".into(), 0),
                ("A.PVAULT".into(), 1),
                ("b.pvault".into(), 1)
            ]
        );
        b.set_show(Show::KeePass);
        assert_eq!(b.items().iter().filter(|i| i.kind == 1).count(), 1);
        b.set_show(Show::Anything);
        assert_eq!(b.items().iter().filter(|i| i.kind == 1).count(), 4);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn file_details_show_sizes() {
        assert_eq!(size(12), "12 B");
        assert_eq!(size(2500), "2 KB");
        assert_eq!(size(48_000), "48 KB");
        assert_eq!(size(1_234_567), "1.2 MB");
    }

    #[test]
    fn navigates_into_and_out_of_folders() {
        let dir = populated();
        let mut b = Browser::new(&dir, Show::Anything);
        b.enter("beta").unwrap();
        assert_eq!(b.folder(), dir.join("beta"));
        assert!(b.up());
        assert_eq!(b.folder(), dir);
        assert!(b.enter("nope").is_err());
        assert!(b.enter("../x").is_err());
        assert!(b.enter("notes.txt").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn going_up_stops_at_the_root_on_unix() {
        if cfg!(windows) {
            return;
        }
        let mut b = Browser::new(Path::new("/"), Show::Anything);
        assert!(!b.up());
        assert_eq!(b.folder(), Path::new("/"));
    }

    #[test]
    fn an_unusable_start_falls_back_to_home() {
        let b = Browser::new(Path::new("/definitely/not/here"), Show::Anything);
        assert!(b.folder().is_dir());
    }

    #[test]
    fn existing_files_resolve_only_when_they_exist_in_this_folder() {
        let dir = populated();
        let b = Browser::new(&dir, Show::Anything);
        assert_eq!(b.existing("notes.txt").unwrap(), dir.join("notes.txt"));
        assert!(b.existing("missing.pvault").is_err());
        assert!(b.existing("beta").is_err());
        assert!(b.existing("../notes.txt").is_err());
        assert!(b.existing("").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn new_file_names_are_checked() {
        let dir = populated();
        let b = Browser::new(&dir, Show::Vaults);
        assert_eq!(
            b.new_file("fresh", "pvault").unwrap(),
            dir.join("fresh.pvault")
        );
        // A dot in the name is not an extension: the vault must still be listed among the vaults later.
        assert_eq!(
            b.new_file("J. Smith", "pvault").unwrap(),
            dir.join("J. Smith.pvault")
        );
        assert_eq!(
            b.new_file("Work.PVAULT", "pvault").unwrap(),
            dir.join("Work.PVAULT")
        );
        // A key file may be called anything.
        assert_eq!(b.new_file("my.bin", "key").unwrap(), dir.join("my.bin"));
        assert_eq!(b.new_file("my", "key").unwrap(), dir.join("my.key"));
        assert_eq!(
            b.new_file("  spaced  ", "pvault").unwrap(),
            dir.join("spaced.pvault")
        );
        assert!(
            b.new_file("b.pvault", "pvault")
                .unwrap_err()
                .contains("already exists")
        );
        // A folder called "beta" does not block a file called "beta.pvault".
        assert_eq!(
            b.new_file("beta", "pvault").unwrap(),
            dir.join("beta.pvault")
        );
        for bad in ["", "..", "a/b", "a\\b", "x\0y", "tab\there"] {
            assert!(b.new_file(bad, "pvault").is_err(), "{bad:?}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn names_windows_cannot_use_are_recognised() {
        for good in ["Personal", "J. Smith", "COM10", "console", "Arbeit größer"] {
            assert!(windows_accepts(good), "{good:?}");
        }
        for bad in ["a:b", "what?", "a*", "NUL", "con.pvault", "Lpt1", "ends."] {
            assert!(!windows_accepts(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_vaults_name_becomes_a_usable_file_name() {
        assert_eq!(file_stem_for("  Work  "), "Work");
        assert_eq!(file_stem_for("Home/Office: 2026"), "Home-Office- 2026");
        assert_eq!(file_stem_for("J. Smith"), "J. Smith");
        for nothing in ["", "...", "//", "nul"] {
            assert_eq!(file_stem_for(nothing), "", "{nothing:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_to_folders_are_folders_and_broken_links_are_skipped() {
        let dir = scratch("links");
        fs::create_dir(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("broken")).unwrap();
        let b = Browser::new(&dir, Show::Anything);
        let names: Vec<_> = b.items().into_iter().map(|i| i.name).collect();
        assert_eq!(names, vec!["link", "real"]);
        let _ = fs::remove_dir_all(dir);
    }
}
