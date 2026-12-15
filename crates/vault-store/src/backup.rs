//! Rolling backups: naming, rotation and the date format they use.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::error::{IoContext, Result};

/// Formats a Unix time (seconds, UTC) as `YYYYMMDD-HHMMSS`, which sorts in time order.
#[must_use]
pub fn format_utc(unix_seconds: u64) -> String {
    let days = i64::try_from(unix_seconds / 86_400).unwrap_or(i64::MAX / 2);
    let secs_of_day = unix_seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        secs_of_day / 3600,
        (secs_of_day / 60) % 60,
        secs_of_day % 60
    )
}

/// Days since 1970-01-01 to (year, month, day) in the proleptic Gregorian calendar
/// (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The folder backups go in when none is configured: `<vault file name>.backups` beside the vault.
pub(crate) fn default_dir(vault_path: &Path) -> PathBuf {
    let mut name = vault_path
        .file_name()
        .map_or_default(std::ffi::OsString::from);
    name.push(".backups");
    vault_path.with_file_name(name)
}

/// Existing backups of `vault_name` in `dir`, oldest first.
fn list(dir: &Path, vault_name: &str) -> Result<Vec<PathBuf>> {
    let prefix = format!("{vault_name}.");
    let mut found: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                let is_backup_file = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bak"));
                is_backup_file
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(&prefix))
            })
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).context("listing backups"),
    };
    // Names are `<vault>.<YYYYMMDD-HHMMSS>-<NNN>.bak`: lexicographic order is time order.
    found.sort();
    Ok(found)
}

/// Splits `<vault>.<YYYYMMDD-HHMMSS>-<NNN>.bak` into its stamp and sequence number.
fn parse_name<'a>(path: &'a Path, vault_name: &str) -> Option<(&'a str, u32)> {
    let name = path.file_name()?.to_str()?;
    let rest = name
        .strip_prefix(vault_name)?
        .strip_prefix('.')?
        .strip_suffix(".bak")?;
    let (stamp, sequence) = rest.rsplit_once('-')?;
    (stamp.len() == 15).then_some(())?;
    Some((stamp, sequence.parse().ok()?))
}

/// Chooses the name for the next backup so that it always sorts after every existing one.
///
/// Normally that is the current time with sequence 0. If a backup with the same (or, after a clock
/// change, a later) stamp already exists, the new one continues after it. Sequence numbers of deleted
/// backups are never reused, because a reused low number would sort as the oldest and be deleted first.
/// Returns `None` after 1000 backups in one second.
fn next_name(existing: &[PathBuf], vault_name: &str, now_stamp: &str) -> Option<(String, u32)> {
    let latest = existing
        .iter()
        .filter_map(|p| parse_name(p, vault_name))
        .max();
    match latest {
        Some((stamp, sequence)) if stamp >= now_stamp => {
            let next = sequence + 1;
            (next < 1000).then(|| (stamp.to_owned(), next))
        }
        _ => Some((now_stamp.to_owned(), 0)),
    }
}

/// Copies `source` into the backup folder, unless the newest backup is younger than `min_interval`, then
/// deletes the oldest backups beyond `keep`. Returns the new backup's path if one was made.
pub(crate) fn rotate(
    source: &Path,
    dir: &Path,
    keep: usize,
    min_interval: Duration,
) -> Result<Option<PathBuf>> {
    if keep == 0 {
        return Ok(None);
    }
    let vault_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault")
        .to_owned();
    let existing = list(dir, &vault_name)?;

    if !min_interval.is_zero() {
        let recent = existing
            .last()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < min_interval);
        if recent {
            return Ok(None);
        }
    }

    fs::create_dir_all(dir).context("creating the backups folder")?;
    let Some((stamp, sequence)) = next_name(&existing, &vault_name, &format_utc(now_seconds()))
    else {
        return Ok(None);
    };
    let target = dir.join(format!("{vault_name}.{stamp}-{sequence:03}.bak"));
    fs::copy(source, &target).context("copying the backup")?;
    restrict_permissions(&target);

    let mut all = list(dir, &vault_name)?;
    while all.len() > keep {
        let oldest = all.remove(0);
        fs::remove_file(&oldest).context("removing an old backup")?;
    }
    Ok(Some(target))
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_dates() {
        assert_eq!(format_utc(0), "19700101-000000");
        assert_eq!(format_utc(951_782_400), "20000229-000000", "a leap day");
        assert_eq!(format_utc(1_700_000_000), "20231114-221320");
        assert_eq!(format_utc(4_102_444_799), "20991231-235959");
        assert_eq!(format_utc(1_709_164_800), "20240229-000000");
    }

    #[test]
    fn stamps_sort_in_time_order() {
        let times = [
            0u64,
            59,
            3600,
            86_399,
            86_400,
            951_782_400,
            1_700_000_000,
            4_102_444_799,
        ];
        let stamps: Vec<_> = times.iter().map(|t| format_utc(*t)).collect();
        let mut sorted = stamps.clone();
        sorted.sort();
        assert_eq!(stamps, sorted);
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn names_continue_after_the_highest_existing_backup() {
        let now = "20240101-120000";
        assert_eq!(next_name(&[], "a.pvault", now), Some((now.to_owned(), 0)));

        // Older stamps: start a new second at sequence 0.
        let old = paths(&["a.pvault.20231231-235959-007.bak"]);
        assert_eq!(next_name(&old, "a.pvault", now), Some((now.to_owned(), 0)));

        // Same second: continue after the highest, even when lower numbers were deleted.
        let same = paths(&[
            "a.pvault.20240101-120000-003.bak",
            "a.pvault.20240101-120000-004.bak",
        ]);
        assert_eq!(next_name(&same, "a.pvault", now), Some((now.to_owned(), 5)));

        // The clock went backwards: stay on the latest stamp so the new backup still sorts last.
        let future = paths(&["a.pvault.20240101-130000-001.bak"]);
        assert_eq!(
            next_name(&future, "a.pvault", now),
            Some(("20240101-130000".to_owned(), 2))
        );

        // Other vaults' backups and stray files are ignored.
        let mixed = paths(&[
            "b.pvault.20240101-120000-009.bak",
            "a.pvault.notes.txt",
            "a.pvault.bak",
        ]);
        assert_eq!(
            next_name(&mixed, "a.pvault", now),
            Some((now.to_owned(), 0))
        );

        // A thousand in one second is the limit.
        let full = paths(&["a.pvault.20240101-120000-999.bak"]);
        assert_eq!(next_name(&full, "a.pvault", now), None);
    }

    #[test]
    fn default_folder_sits_beside_the_vault() {
        assert_eq!(
            default_dir(Path::new("/data/my.pvault")),
            Path::new("/data/my.pvault.backups")
        );
    }
}
