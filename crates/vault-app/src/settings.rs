//! The app's own settings (not the vault's): colour mode, locking, tray behaviour, recent files.
//!
//! They live in one small JSON file. A damaged or unreadable file never stops the app: it falls back to
//! the defaults and says so. Nothing secret is ever stored here; recent vaults are remembered by path.

use std::collections::BTreeMap;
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

/// The key of the Title column, which is always shown and is not in [`TABLE_COLUMNS`].
pub const TITLE_COLUMN: &str = "title";
/// How narrow a column can be dragged, in pixels (the Title column keeps more room).
pub const NARROWEST_COLUMN: u32 = 56;
/// How narrow the Title column can be dragged.
pub const NARROWEST_TITLE: u32 = 120;
/// How wide a column can be dragged.
pub const WIDEST_COLUMN: u32 = 1200;
/// Room for the tick box in front of every row and the row menu behind it.
const TABLE_SIDE_COLUMNS: u32 = 88;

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

/// The colour palettes, by the name that is stored. The interface has the colours, in the same order
/// (`palettes.slint`, written by `tools/gen_palettes.py`).
pub const PALETTES: [&str; 15] = [
    "passvault",
    "soft",
    "midnight",
    "contrast",
    "gnome",
    "nord",
    "campbell",
    "dracula",
    "gruvbox",
    "horizon",
    "linux",
    "solarized",
    "tango",
    "vscode",
    "xterm",
];
/// How many accent choices there are (see [`Settings::accent`]).
pub const ACCENTS: usize = 7;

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

/// How much room each row of the entry list and the table takes, like the display density of a mail
/// client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    /// The usual rows.
    #[default]
    Default,
    /// Taller rows with more air around the text.
    Comfortable,
    /// Tight rows, to see as many entries as possible.
    Compact,
}

/// The labels for [`Density`], in the order of [`Density::index`].
pub const DENSITY_LABELS: [&str; 3] = ["Default", "Comfortable", "Compact"];

impl Density {
    /// The number the interface uses (0 default, 1 comfortable, 2 compact).
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Default => 0,
            Self::Comfortable => 1,
            Self::Compact => 2,
        }
    }

    /// The inverse of [`Density::index`]; anything unknown means "default".
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Comfortable,
            2 => Self::Compact,
            _ => Self::Default,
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
    /// The colour palette: one of [`PALETTES`].
    pub palette: String,
    /// Accent colour: 0 the palette's own, or one of its colours (1 blue, 2 violet, 3 pink, 4 orange,
    /// 5 graphite, 6 green).
    pub accent: usize,
    /// Until 0.4 the light and dark schemes each had a style instead of a palette. Only read, to carry an
    /// old choice over (see [`Settings::sanitise`]).
    #[serde(rename = "light_style", skip_serializing)]
    pub old_light_style: usize,
    /// See [`Settings::old_light_style`].
    #[serde(rename = "dark_style", skip_serializing)]
    pub old_dark_style: usize,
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
    /// How tight the rows of the list and the table are.
    pub density: Density,
    /// Whether the sidebar is open beside the list. It starts closed; the handle in the header opens it,
    /// and what the user left is what they find next time.
    pub sidebar_open: bool,
    /// Which optional columns the table shows (keys from [`TABLE_COLUMNS`]); they keep their usual order.
    pub table_columns: Vec<String>,
    /// The widths in pixels that the user dragged columns to, by column key (`"title"` is the Title
    /// column). A column with no entry shares the free space with the other such columns.
    pub table_widths: BTreeMap<String, u32>,
    /// The size of the vault window in logical pixels, as the user last left it (0: not known yet).
    pub window_width: u32,
    /// See [`Settings::window_width`].
    pub window_height: u32,
    /// Whether the vault window was maximised.
    pub window_maximized: bool,
    /// Recently opened vaults, most recent first.
    pub recents: Vec<Recent>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            palette: PALETTES[0].to_owned(),
            accent: 0,
            old_light_style: 0,
            old_dark_style: 0,
            auto_lock: 2,
            lock_on_minimize: true,
            clipboard_clear: 1,
            tray_icon: true,
            minimize_to_tray: false,
            close_to_tray: false,
            start_minimized: false,
            table_view: false,
            density: Density::Default,
            sidebar_open: false,
            table_columns: DEFAULT_COLUMNS.iter().map(|c| (*c).to_owned()).collect(),
            table_widths: BTreeMap::new(),
            window_width: 0,
            window_height: 0,
            window_maximized: false,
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

    /// The width the user gave a column, or 0 if it shares the free space.
    #[must_use]
    pub fn column_width(&self, key: &str) -> u32 {
        self.table_widths.get(key).copied().unwrap_or(0)
    }

    /// Gives a column a width in pixels, kept between the narrowest and widest a column can be. Zero or less
    /// goes back to sharing the free space. Unknown keys are ignored.
    pub fn set_column_width(&mut self, key: &str, pixels: i32) {
        if !is_column(key) {
            return;
        }
        match u32::try_from(pixels).ok().filter(|p| *p > 0) {
            Some(p) => {
                let narrowest = narrowest(key);
                self.table_widths
                    .insert(key.to_owned(), p.clamp(narrowest, WIDEST_COLUMN));
            }
            None => {
                self.table_widths.remove(key);
            }
        }
    }

    /// Every column goes back to sharing the free space.
    pub fn reset_column_widths(&mut self) {
        self.table_widths.clear();
    }

    /// The least width the table can be laid out in without squeezing a column below its smallest size, in
    /// pixels. A pane narrower than this scrolls sideways.
    #[must_use]
    pub fn table_min_width(&self) -> u32 {
        let own = |key: &str| match self.column_width(key) {
            0 => auto_min_width(key),
            fixed => fixed,
        };
        let shown: u32 = TABLE_COLUMNS
            .iter()
            .filter(|c| self.shows_column(c.0))
            .map(|c| own(c.0))
            .sum();
        TABLE_SIDE_COLUMNS + own(TITLE_COLUMN) + shown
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

    /// The number the interface uses for the palette.
    #[must_use]
    pub fn palette_index(&self) -> i32 {
        PALETTES
            .iter()
            .position(|p| *p == self.palette)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0)
    }

    /// Chooses a palette by the interface's number. Returns whether it is another one than before.
    pub fn choose_palette(&mut self, index: i32) -> bool {
        let Some(name) = usize::try_from(index).ok().and_then(|i| PALETTES.get(i)) else {
            return false;
        };
        let changed = self.palette != *name;
        if changed {
            (*name).clone_into(&mut self.palette);
        }
        changed
    }

    /// Clamps indexes that came from a file edited by hand or by a newer version, and brings over what an
    /// older version stored differently.
    fn sanitise(&mut self) {
        // The style that was in use most says which palette comes closest: "soft" and "dimmed" are now the
        // two halves of one palette, and so are the two high-contrast styles.
        let light = ["passvault", "soft", "contrast"].get(self.old_light_style);
        let dark = ["passvault", "soft", "midnight", "contrast"].get(self.old_dark_style);
        let (first, second) = if self.theme == ThemeMode::Light {
            (light, dark)
        } else {
            (dark, light)
        };
        if let Some(name) = [first, second]
            .into_iter()
            .flatten()
            .find(|p| **p != PALETTES[0])
        {
            (*name).clone_into(&mut self.palette);
        }
        (self.old_light_style, self.old_dark_style) = (0, 0);
        if !PALETTES.contains(&self.palette.as_str()) {
            PALETTES[0].clone_into(&mut self.palette);
        }
        self.accent = self.accent.min(ACCENTS - 1);
        self.auto_lock = self.auto_lock.min(AUTO_LOCK_SECONDS.len() - 1);
        self.clipboard_clear = self.clipboard_clear.min(CLIPBOARD_SECONDS.len() - 1);
        self.recents.truncate(MAX_RECENTS);
        // Widths of columns that do not exist (a newer version's, or a typo) are dropped; the rest are
        // brought back between the narrowest and widest.
        self.table_widths.retain(|key, _| is_column(key));
        for (key, width) in &mut self.table_widths {
            *width = (*width).clamp(narrowest(key), WIDEST_COLUMN);
        }
    }
}

/// Whether `key` names the Title column or one of [`TABLE_COLUMNS`].
fn is_column(key: &str) -> bool {
    key == TITLE_COLUMN || TABLE_COLUMNS.iter().any(|c| c.0 == key)
}

/// The least a column can be dragged to.
#[must_use]
pub fn narrowest(key: &str) -> u32 {
    if key == TITLE_COLUMN {
        NARROWEST_TITLE
    } else {
        NARROWEST_COLUMN
    }
}

/// The least width the table gives a column that shares the free space: enough for its title and for values
/// that are no use cut short, such as a date without its year.
#[must_use]
pub fn auto_min_width(key: &str) -> u32 {
    match key {
        TITLE_COLUMN => 200,
        "modified" | "created" => 100,
        "password" => 92,
        "strength" => 88,
        "favourite" => 76,
        "expires" => 68,
        "username" | "url" | "notes" => 80,
        _ => NARROWEST_COLUMN,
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
        if let Some(dir) = exe_dir.map(program_folder)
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

/// The folder that counts as "next to the program". On macOS the program sits inside
/// `PassVault.app/Contents/MacOS`, so it is the folder that holds the bundle: that is where the user can
/// put a file beside what they see, without opening the bundle up.
fn program_folder(exe_dir: &Path) -> &Path {
    exe_dir
        .ends_with("Contents/MacOS")
        .then(|| exe_dir.parent().and_then(Path::parent))
        .flatten()
        .filter(|bundle| bundle.extension().is_some_and(|e| e == "app"))
        .and_then(Path::parent)
        .unwrap_or(exe_dir)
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
    fn a_program_in_a_macos_bundle_is_portable_by_a_flag_beside_the_bundle() {
        let dir = Path::new("usb");
        let inside = dir.join("PassVault.app").join("Contents").join("MacOS");
        assert_eq!(program_folder(&inside), dir);
        // Anything that only looks a little like a bundle is an ordinary folder.
        let plain = dir.join("Contents").join("MacOS");
        assert_eq!(program_folder(&plain), plain);
        assert_eq!(program_folder(dir), dir);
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
    fn column_widths_are_kept_in_range_and_unknown_columns_ignored() {
        let mut s = Settings::default();
        assert_eq!(s.column_width("url"), 0, "nothing is fixed to begin with");
        s.set_column_width("url", 300);
        s.set_column_width("title", 10);
        s.set_column_width("notes", 99_999);
        s.set_column_width("no-such-column", 300);
        assert_eq!(s.column_width("url"), 300);
        assert_eq!(
            s.column_width("title"),
            NARROWEST_TITLE,
            "the title keeps some room"
        );
        assert_eq!(s.column_width("notes"), WIDEST_COLUMN);
        assert_eq!(s.column_width("no-such-column"), 0);
        // Zero or less hands the width back to the layout.
        s.set_column_width("url", 0);
        assert_eq!(s.column_width("url"), 0);
        s.set_column_width("notes", -5);
        assert_eq!(s.column_width("notes"), 0);
        s.reset_column_widths();
        assert!(s.table_widths.is_empty());
    }

    #[test]
    fn column_widths_survive_a_round_trip_and_a_damaged_file_cannot_break_them() {
        let mut s = Settings::default();
        s.set_column_width("url", 321);
        s.set_column_width("title", 280);
        let json = serde_json::to_vec(&s).unwrap();
        let back: Settings = serde_json::from_slice(&json).unwrap();
        assert_eq!(back.table_widths, s.table_widths);
        // An older file has none; a hand-edited one may hold nonsense.
        let old: Settings = serde_json::from_slice(br#"{"theme":"dark"}"#).unwrap();
        assert!(old.table_widths.is_empty());
        let mut odd: Settings = serde_json::from_slice(
            br#"{"table_widths":{"url":3,"notes":4000000000,"ghost":100,"title":500}}"#,
        )
        .unwrap();
        odd.sanitise();
        assert_eq!(odd.column_width("url"), NARROWEST_COLUMN);
        assert_eq!(odd.column_width("notes"), WIDEST_COLUMN);
        assert_eq!(odd.column_width("ghost"), 0);
        assert_eq!(odd.column_width("title"), 500);
        assert_eq!(odd.table_widths.len(), 3);
    }

    #[test]
    fn the_least_width_of_the_table_follows_the_columns_and_their_widths() {
        let mut s = Settings::default();
        // Title 200, username 80, password 92, address 80, group 56, expires 68, modified 100, plus the
        // tick box and the row menu.
        assert_eq!(s.table_min_width(), 88 + 200 + 80 + 92 + 80 + 56 + 68 + 100);
        let before = s.table_min_width();
        s.set_column_width("url", 400);
        assert_eq!(s.table_min_width(), before - 80 + 400);
        // A column that is not shown does not count, whatever its width.
        s.set_column_width("notes", 900);
        assert_eq!(s.table_min_width(), before - 80 + 400);
        s.toggle_column("notes");
        assert_eq!(s.table_min_width(), before - 80 + 400 + 900);
    }

    #[test]
    fn density_and_sidebar_start_as_they_always_were_and_are_remembered() {
        let s = Settings::default();
        assert_eq!(s.density, Density::Default);
        assert!(!s.sidebar_open, "the sidebar starts closed");
        let chosen = Settings {
            density: Density::Compact,
            sidebar_open: true,
            ..Settings::default()
        };
        let json = serde_json::to_vec(&chosen).unwrap();
        assert_eq!(serde_json::from_slice::<Settings>(&json).unwrap(), chosen);
        // The file stores the density by name, so it stays readable and does not depend on the order.
        assert!(
            String::from_utf8(json)
                .unwrap()
                .contains(r#""density":"compact""#)
        );
        // A file from before these existed keeps working, and a value this version does not know is a
        // damaged file (the defaults), not a crash.
        let old: Settings = serde_json::from_slice(br#"{"theme":"dark"}"#).unwrap();
        assert_eq!((old.density, old.sidebar_open), (Density::Default, false));
        assert!(serde_json::from_slice::<Settings>(br#"{"density":"huge"}"#).is_err());
    }

    #[test]
    fn density_index_round_trips() {
        for density in [Density::Default, Density::Comfortable, Density::Compact] {
            assert_eq!(Density::from_index(density.index()), density);
        }
        assert_eq!(Density::from_index(-1), Density::Default);
        assert_eq!(Density::from_index(99), Density::Default);
        assert_eq!(DENSITY_LABELS.len(), 3);
    }

    #[test]
    fn an_old_files_styles_become_the_nearest_palette() {
        let read = |json: &str| {
            let mut s: Settings = serde_json::from_str(json).unwrap();
            s.sanitise();
            s
        };
        for (json, palette) in [
            (r#"{"theme":"dark"}"#, "passvault"),
            (r#"{"theme":"dark","dark_style":1}"#, "soft"),
            (
                r#"{"theme":"system","dark_style":2,"light_style":1}"#,
                "midnight",
            ),
            (
                r#"{"theme":"light","dark_style":2,"light_style":1}"#,
                "soft",
            ),
            (r#"{"theme":"light","dark_style":3}"#, "contrast"),
            (r#"{"dark_style":99,"light_style":2}"#, "contrast"),
            (r#"{"palette":"nord"}"#, "nord"),
            (r#"{"palette":"from-the-future"}"#, "passvault"),
        ] {
            assert_eq!(read(json).palette, palette, "{json}");
        }
        // The old fields are not written again, so the choice is only carried over once.
        let mut s = read(r#"{"dark_style":2,"accent":3}"#);
        assert_eq!((s.palette_index(), s.accent), (2, 3));
        assert!(s.choose_palette(0) && !s.choose_palette(0) && !s.choose_palette(77));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("_style"), "{json}");
        assert_eq!(read(&json).palette, "passvault");
    }

    #[test]
    fn theme_index_round_trips() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(ThemeMode::from_index(mode.index()), mode);
        }
        assert_eq!(ThemeMode::from_index(77), ThemeMode::System);
    }
}
