//! The app's own settings (not the vault's): colour mode, locking, tray behaviour, recent files.
//!
//! They live in one small JSON file. A damaged or unreadable file never stops the app: it falls back to
//! the defaults and says so. Nothing secret is ever stored here; recent vaults are remembered by path.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vault_core::Timestamp;

/// How many recent vaults to remember.
pub const MAX_RECENTS: usize = 8;

/// A column the table can show: (key, title, width in pixels or 0 to share the free space, sortable).
/// The title column is always shown and is not listed here.
pub const TABLE_COLUMNS: [(&str, &str, i32, bool); 13] = [
    ("username", "Username", 0, true),
    ("password", "Password", 140, false),
    ("url", "Address", 0, true),
    ("group", "Group", 120, true),
    ("tags", "Tags", 150, false),
    ("totp", "2FA", 70, false),
    ("strength", "Strength", 110, false),
    ("expires", "Expires", 90, true),
    ("modified", "Modified", 110, true),
    ("created", "Created", 110, true),
    ("notes", "Notes", 0, false),
    ("attachments", "Files", 70, false),
    ("favourite", "Favourite", 90, false),
];

/// The columns shown until the user chooses others.
pub const DEFAULT_COLUMNS: [&str; 6] = [
    "username", "password", "url", "group", "expires", "modified",
];

/// The choices offered for "lock after being idle", in seconds. 0 means never.
pub const AUTO_LOCK_SECONDS: [u32; 6] = [60, 120, 300, 900, 1800, 0];
/// The labels for [`AUTO_LOCK_SECONDS`].
pub const AUTO_LOCK_LABELS: [&str; 6] = ["1 min", "2 min", "5 min", "15 min", "30 min", "Never"];
/// The choices for "clear copied passwords after", in seconds. 0 means never.
pub const CLIPBOARD_SECONDS: [u32; 5] = [10, 12, 30, 60, 0];
/// The labels for [`CLIPBOARD_SECONDS`].
pub const CLIPBOARD_LABELS: [&str; 5] = ["10 s", "12 s", "30 s", "60 s", "Never"];
/// The choices for the vault's recycle-bin retention, in days. 0 means forever.
pub const BIN_DAYS: [u32; 4] = [7, 30, 90, 0];
/// The labels for [`BIN_DAYS`].
pub const BIN_LABELS: [&str; 4] = ["7 days", "30 days", "90 days", "Forever"];

/// Colour mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Follow the operating system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl ThemeMode {
    /// The number the interface uses (0 system, 1 light, 2 dark).
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::System => 0,
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    /// The inverse of [`ThemeMode::index`]; anything unknown means "system".
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Light,
            2 => Self::Dark,
            _ => Self::System,
        }
    }
}

/// A vault the user opened before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// The file's path.
    pub path: PathBuf,
    /// The vault's name as last seen.
    pub name: String,
    /// When it was last opened (Unix seconds).
    pub last_opened: Timestamp,
}

/// All of the app's settings. Unknown or missing fields are tolerated so that older and newer versions
/// can share a file.
#[allow(clippy::struct_excessive_bools)] // each flag is one switch in the settings dialog
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Colour mode.
    pub theme: ThemeMode,
    /// Look of the light scheme (0 default, 1 soft, 2 high contrast).
    pub light_style: usize,
    /// Look of the dark scheme (0 default, 1 dimmed, 2 midnight, 3 high contrast).
    pub dark_style: usize,
    /// Accent colour (0 teal, 1 blue, 2 violet, 3 pink, 4 orange, 5 graphite).
    pub accent: usize,
    /// Index into [`AUTO_LOCK_SECONDS`].
    pub auto_lock: usize,
    /// Lock when the window is minimised.
    pub lock_on_minimize: bool,
    /// Index into [`CLIPBOARD_SECONDS`].
    pub clipboard_clear: usize,
    /// Show the tray icon.
    pub tray_icon: bool,
    /// Minimising hides the window to the tray.
    pub minimize_to_tray: bool,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Start hidden in the tray.
    pub start_minimized: bool,
    /// Show the table instead of the list + detail view.
    pub table_view: bool,
    /// Which optional columns the table shows (keys from [`TABLE_COLUMNS`]); they keep their usual order.
    pub table_columns: Vec<String>,
    /// Recently opened vaults, most recent first.
    pub recents: Vec<Recent>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            light_style: 0,
            dark_style: 0,
            accent: 0,
            auto_lock: 2,
            lock_on_minimize: true,
            clipboard_clear: 1,
            tray_icon: true,
            minimize_to_tray: false,
            close_to_tray: false,
            start_minimized: false,
            table_view: false,
            table_columns: DEFAULT_COLUMNS.iter().map(|c| (*c).to_owned()).collect(),
            recents: Vec::new(),
        }
    }
}

impl Settings {
    /// Whether the table shows this column.
    #[must_use]
    pub fn shows_column(&self, key: &str) -> bool {
        self.table_columns.iter().any(|c| c == key)
    }

    /// Shows or hides a column. Unknown keys are ignored.
    pub fn toggle_column(&mut self, key: &str) {
        if !TABLE_COLUMNS.iter().any(|c| c.0 == key) {
            return;
        }
        if self.shows_column(key) {
            self.table_columns.retain(|c| c != key);
        } else {
            self.table_columns.push(key.to_owned());
        }
    }

    /// Seconds of inactivity before locking, or `None` for never.
    #[must_use]
    pub fn auto_lock_seconds(&self) -> Option<u32> {
        AUTO_LOCK_SECONDS
            .get(self.auto_lock)
            .copied()
            .filter(|s| *s > 0)
    }

    /// Seconds before the clipboard is cleared, or `None` for never.
    #[must_use]
    pub fn clipboard_clear_seconds(&self) -> Option<u32> {
        CLIPBOARD_SECONDS
            .get(self.clipboard_clear)
            .copied()
            .filter(|s| *s > 0)
    }

    /// Puts `path` at the top of the recent list.
    pub fn remember(&mut self, path: &Path, name: &str, now: Timestamp) {
        self.recents.retain(|r| r.path != path);
        self.recents.insert(
            0,
            Recent {
                path: path.to_path_buf(),
                name: name.to_owned(),
                last_opened: now,
            },
        );
        self.recents.truncate(MAX_RECENTS);
    }

    /// Removes `path` from the recent list.
    pub fn forget(&mut self, path: &Path) {
        self.recents.retain(|r| r.path != path);
    }

    /// Clamps indexes that came from a file edited by hand or by a newer version.
    fn sanitise(&mut self) {
        self.auto_lock = self.auto_lock.min(AUTO_LOCK_SECONDS.len() - 1);
        self.clipboard_clear = self.clipboard_clear.min(CLIPBOARD_SECONDS.len() - 1);
        self.recents.truncate(MAX_RECENTS);
    }
}

/// Where the settings file is, and whether the app runs in portable mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The settings file.
    pub settings_file: PathBuf,
    /// True if a `portable.flag` file sits next to the program, so everything stays in its folder.
    pub portable: bool,
}

impl Paths {
    /// Works out the settings location. In portable mode (a file called `portable.flag` next to the
    /// program) settings sit beside it; otherwise they go in the user's configuration folder.
    #[must_use]
    pub fn detect() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self::resolve(exe_dir.as_deref(), dirs::config_dir().as_deref())
    }

    /// [`Paths::detect`] with the two folders passed in, so it can be tested.
    #[must_use]
    pub fn resolve(exe_dir: Option<&Path>, config_dir: Option<&Path>) -> Self {
        if let Some(dir) = exe_dir
            && dir.join("portable.flag").is_file()
        {
            return Self {
                settings_file: dir.join("passvault-settings.json"),
                portable: true,
            };
        }
        let base = config_dir.map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        Self {
            settings_file: base.join("PassVault").join("settings.json"),
            portable: false,
        }
    }

    /// A sentence for the About page.
    #[must_use]
    pub fn note(&self) -> String {
        if self.portable {
            "Portable mode: settings are kept next to the program, and nothing is written to your user profile."
                .to_owned()
        } else {
            "Settings are stored in your user profile. To keep everything with the program (on a USB stick, for example), create an empty file named portable.flag next to it."
                .to_owned()
        }
    }
}

/// What loading found.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// No settings file yet; defaults are used.
    Fresh(Settings),
    /// The file was read.
    Read(Settings),
    /// The file exists but could not be understood; defaults are used and the file is left untouched
    /// until the next save.
    Damaged(Settings),
}

impl Loaded {
    /// The settings, whichever way they were obtained.
    #[must_use]
    pub fn into_settings(self) -> Settings {
        match self {
            Self::Fresh(s) | Self::Read(s) | Self::Damaged(s) => s,
        }
    }
}

/// Reads the settings file.
#[must_use]
pub fn load(path: &Path) -> Loaded {
    match fs::read(path) {
        Ok(bytes) if bytes.len() <= 1 << 20 => match serde_json::from_slice::<Settings>(&bytes) {
            Ok(mut settings) => {
                settings.sanitise();
                Loaded::Read(settings)
            }
            Err(_) => Loaded::Damaged(Settings::default()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Fresh(Settings::default()),
        // Too large to be ours, or unreadable.
        Ok(_) | Err(_) => Loaded::Damaged(Settings::default()),
    }
}

/// Writes the settings file: to a temporary file first, then renamed over the old one, so a crash can
/// never leave half a file.
///
/// # Errors
/// The operating-system error if the folder cannot be created or the file written.
pub fn save(path: &Path, settings: &Settings) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = parent {
        fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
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

    #[test]
    fn defaults_are_sensible() {
        let s = Settings::default();
        assert_eq!(s.auto_lock_seconds(), Some(300));
        assert_eq!(s.clipboard_clear_seconds(), Some(12));
        assert!(s.lock_on_minimize);
        assert!(!s.close_to_tray && !s.minimize_to_tray);
    }

    #[test]
    fn never_options_mean_none() {
        let s = Settings {
            auto_lock: 5,
            clipboard_clear: 4,
            ..Settings::default()
        };
        assert_eq!(s.auto_lock_seconds(), None);
        assert_eq!(s.clipboard_clear_seconds(), None);
        assert_eq!(AUTO_LOCK_SECONDS.len(), AUTO_LOCK_LABELS.len());
        assert_eq!(CLIPBOARD_SECONDS.len(), CLIPBOARD_LABELS.len());
        assert_eq!(BIN_DAYS.len(), BIN_LABELS.len());
    }

    #[test]
    fn round_trips_through_a_file() {
        let dir = scratch("roundtrip");
        let file = dir.join("nested").join("settings.json");
        let mut s = Settings {
            theme: ThemeMode::Dark,
            table_view: true,
            ..Settings::default()
        };
        s.remember(Path::new("/a/b.pvault"), "B", 5);
        save(&file, &s).unwrap();
        assert_eq!(load(&file), Loaded::Read(s));
        assert!(!file.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_and_damaged_files_fall_back() {
        let dir = scratch("fallback");
        assert!(matches!(load(&dir.join("none.json")), Loaded::Fresh(_)));
        let bad = dir.join("bad.json");
        fs::write(&bad, b"{ not json").unwrap();
        assert_eq!(load(&bad), Loaded::Damaged(Settings::default()));
        // A directory where the file should be is also "damaged", not a crash.
        assert!(matches!(load(&dir), Loaded::Damaged(_)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tolerates_unknown_and_missing_fields_and_wild_indexes() {
        let dir = scratch("tolerant");
        let file = dir.join("s.json");
        fs::write(
            &file,
            br#"{"theme":"dark","auto_lock":99,"from_the_future":true}"#,
        )
        .unwrap();
        let Loaded::Read(s) = load(&file) else {
            panic!("should read")
        };
        assert_eq!(s.theme, ThemeMode::Dark);
        assert_eq!(s.auto_lock, AUTO_LOCK_SECONDS.len() - 1);
        assert_eq!(s.clipboard_clear, Settings::default().clipboard_clear);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn recents_are_unique_ordered_and_capped() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.remember(Path::new(&format!("/v/{i}.pvault")), &format!("V{i}"), i);
        }
        assert_eq!(s.recents.len(), MAX_RECENTS);
        assert_eq!(s.recents[0].name, "V11");
        s.remember(Path::new("/v/8.pvault"), "Renamed", 99);
        assert_eq!(s.recents[0].name, "Renamed");
        assert_eq!(
            s.recents
                .iter()
                .filter(|r| r.path == Path::new("/v/8.pvault"))
                .count(),
            1
        );
        s.forget(Path::new("/v/8.pvault"));
        assert!(s.recents.iter().all(|r| r.path != Path::new("/v/8.pvault")));
    }

    #[test]
    fn portable_mode_needs_the_flag_file() {
        let dir = scratch("portable");
        let config = dir.join("config");
        let normal = Paths::resolve(Some(&dir), Some(&config));
        assert!(!normal.portable);
        assert_eq!(
            normal.settings_file,
            config.join("PassVault").join("settings.json")
        );
        fs::write(dir.join("portable.flag"), b"").unwrap();
        let portable = Paths::resolve(Some(&dir), Some(&config));
        assert!(portable.portable);
        assert_eq!(portable.settings_file, dir.join("passvault-settings.json"));
        assert!(portable.note().contains("Portable"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn columns_can_be_toggled_and_unknown_ones_are_ignored() {
        let mut s = Settings::default();
        assert!(s.shows_column("url") && !s.shows_column("tags"));
        s.toggle_column("tags");
        s.toggle_column("url");
        s.toggle_column("no-such-column");
        assert!(s.shows_column("tags") && !s.shows_column("url"));
        assert!(!s.shows_column("no-such-column"));
        // An older settings file has no column list and gets the usual columns.
        let old: Settings = serde_json::from_slice(br#"{"theme":"dark"}"#).unwrap();
        assert_eq!(old.table_columns.len(), DEFAULT_COLUMNS.len());
    }

    #[test]
    fn theme_index_round_trips() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(ThemeMode::from_index(mode.index()), mode);
        }
        assert_eq!(ThemeMode::from_index(77), ThemeMode::System);
    }
}
