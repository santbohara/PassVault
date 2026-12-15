//! End-to-end tests of file storage, using only the public API.

// A failing test should fail loudly, helpers included.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use vault_core::{Credentials, Fields, Secret, Session, Vault, kdf::KdfParams};
use vault_store::{Error, Options, VaultFile};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A scratch folder that is deleted when it goes out of scope.
struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let unique = format!(
            "pvault-store-test-{}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        // Make sure a test that made something read-only can still be cleaned up.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn every_save() -> Options {
    Options {
        min_backup_interval: Duration::ZERO,
        ..Options::default()
    }
}

fn temp_files(dir: &TestDir) -> Vec<String> {
    dir.names()
        .into_iter()
        .filter(|n| Path::new(n).extension().is_some_and(|e| e == "tmp"))
        .collect()
}

fn session(password: &str, title: &str) -> Session {
    let mut vault = Vault::new("Test", 1_700_000_000).unwrap();
    let root = vault.root();
    vault
        .add_entry(
            root,
            Fields {
                title: title.to_owned(),
                password: Secret::new("pw"),
                ..Fields::default()
            },
            1_700_000_000,
        )
        .unwrap();
    let params = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap();
    Session::create(vault, &Credentials::new(password, None), params).unwrap()
}

// ---- create / open -----------------------------------------------------------------------------

#[test]
fn create_then_open_returns_the_same_bytes() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let file = VaultFile::create(&path, b"hello vault", Options::default()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"hello vault");
    drop(file);
    let (_file, bytes) = VaultFile::open(&path, Options::default()).unwrap();
    assert_eq!(bytes, b"hello vault");
}

#[test]
fn create_never_overwrites() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    fs::write(&path, b"precious").unwrap();
    assert!(matches!(
        VaultFile::create(&path, b"new", Options::default()),
        Err(Error::Exists)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"precious");
}

#[test]
fn create_fails_cleanly_when_the_folder_is_missing() {
    let dir = TestDir::new();
    let result = VaultFile::create(
        &dir.file("no-such-folder").join("a.pvault"),
        b"x",
        Options::default(),
    );
    assert!(matches!(result, Err(Error::Io { .. })));
}

#[test]
fn open_rejects_missing_files_and_folders() {
    let dir = TestDir::new();
    assert!(matches!(
        VaultFile::open(&dir.file("nope.pvault"), Options::default()),
        Err(Error::Io { .. })
    ));
    assert!(matches!(
        VaultFile::open(&dir.0, Options::default()),
        Err(Error::NotAFile)
    ));
}

#[cfg(unix)]
#[test]
fn new_files_are_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"one", every_save()).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    file.save(b"two").unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600,
        "kept after a save"
    );
    let backup = fs::read_dir(file.backup_dir())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::metadata(backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

// ---- atomic saves --------------------------------------------------------------------------------

#[test]
fn save_replaces_the_contents_and_leaves_no_temporary_files() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"v1", every_save()).unwrap();
    file.save(b"v2 is longer").unwrap();
    file.save(b"v3").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"v3");
    assert!(temp_files(&dir).is_empty(), "leftovers: {:?}", dir.names());
}

#[cfg(unix)]
#[test]
fn a_failed_save_keeps_the_old_file_and_cleans_up() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(
        &path,
        b"original",
        Options {
            backups_to_keep: 0,
            ..Options::default()
        },
    )
    .unwrap();

    // A folder nobody can write to: the temporary file cannot be created.
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o500)).unwrap();
    let result = file.save(b"replacement");
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();

    if result.is_ok() {
        return; // running as a user who ignores permissions (root): nothing to check
    }
    assert!(matches!(result, Err(Error::Io { .. })));
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert!(temp_files(&dir).is_empty());
    file.save(b"works again").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"works again");
}

#[cfg(unix)]
#[test]
fn saving_through_a_symlink_updates_the_real_file() {
    let dir = TestDir::new();
    let real = dir.file("real.pvault");
    let link = dir.file("link.pvault");
    fs::write(&real, b"v1").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (mut file, _) = VaultFile::open(
        &link,
        Options {
            backups_to_keep: 0,
            ..Options::default()
        },
    )
    .unwrap();
    file.save(b"v2").unwrap();
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is still a link"
    );
    assert_eq!(fs::read(&real).unwrap(), b"v2");
}

// ---- locking ---------------------------------------------------------------------------------------

#[test]
fn only_one_holder_at_a_time() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let first = VaultFile::create(&path, b"x", Options::default()).unwrap();
    assert!(matches!(
        VaultFile::open(&path, Options::default()),
        Err(Error::Locked)
    ));
    drop(first);
    let (second, _) = VaultFile::open(&path, Options::default()).unwrap();
    assert!(matches!(
        VaultFile::open(&path, Options::default()),
        Err(Error::Locked)
    ));
    drop(second);
}

#[test]
fn a_wrong_password_does_not_keep_the_vault_locked() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut s = session("right", "site");
    drop(VaultFile::create_session(&path, &mut s, Options::default()).unwrap());

    let wrong =
        VaultFile::open_session(&path, &Credentials::new("wrong", None), Options::default());
    assert!(matches!(
        wrong,
        Err(Error::Core(vault_core::Error::Authentication))
    ));
    let (_file, reopened) =
        VaultFile::open_session(&path, &Credentials::new("right", None), Options::default())
            .unwrap();
    assert_eq!(reopened.vault().entries().len(), 1);
}

// ---- external changes ---------------------------------------------------------------------------------

#[test]
fn outside_changes_are_detected_and_can_be_resolved() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"mine", every_save()).unwrap();
    assert!(!file.has_changed().unwrap());

    fs::write(&path, b"theirs").unwrap(); // e.g. a sync tool delivered another version
    assert!(file.has_changed().unwrap());
    assert!(matches!(
        file.save(b"mine, edited"),
        Err(Error::ExternalChange)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"theirs", "nothing was written");

    // Option 1: take their version, then carry on.
    assert_eq!(file.reload().unwrap(), b"theirs");
    assert!(!file.has_changed().unwrap());
    file.save(b"merged by hand").unwrap();

    // Option 2: overwrite them (their version is still kept as a backup).
    fs::write(&path, b"theirs again").unwrap();
    let report = file.save_overwriting(b"definitely mine").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"definitely mine");
    assert_eq!(fs::read(report.backup.unwrap()).unwrap(), b"theirs again");
}

#[test]
fn a_deleted_file_is_reported_and_can_be_recreated() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"v1", every_save()).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(matches!(file.has_changed(), Err(Error::Missing)));
    assert!(matches!(file.save(b"v2"), Err(Error::Missing)));
    assert!(
        !path.exists(),
        "a plain save does not silently bring it back"
    );
    assert!(matches!(file.reload(), Err(Error::Missing)));
    file.save_overwriting(b"v2").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"v2");
    assert!(!file.has_changed().unwrap());
}

#[test]
fn rewriting_identical_bytes_is_not_a_change() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"same", every_save()).unwrap();
    fs::write(&path, b"same").unwrap(); // touched, but identical
    assert!(!file.has_changed().unwrap());
    file.save(b"next").unwrap();
}

// ---- backups -----------------------------------------------------------------------------------------

fn backups(file: &VaultFile) -> Vec<(String, Vec<u8>)> {
    let mut found: Vec<_> = match fs::read_dir(file.backup_dir()) {
        Ok(entries) => entries
            .map(|e| e.unwrap().path())
            .map(|p| {
                (
                    p.file_name().unwrap().to_str().unwrap().to_owned(),
                    fs::read(&p).unwrap(),
                )
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    found.sort();
    found
}

#[test]
fn backups_keep_the_newest_few_previous_versions() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(
        &path,
        b"v0",
        Options {
            backups_to_keep: 3,
            ..every_save()
        },
    )
    .unwrap();
    for i in 1..=6 {
        file.save(format!("v{i}").as_bytes()).unwrap();
    }
    let kept = backups(&file);
    let contents: Vec<&[u8]> = kept.iter().map(|(_, bytes)| bytes.as_slice()).collect();
    assert_eq!(
        contents,
        [&b"v3"[..], b"v4", b"v5"],
        "the three versions before the latest save"
    );
    assert!(kept.iter().all(|(name, _)| name.starts_with("a.pvault.")
        && Path::new(name).extension().is_some_and(|e| e == "bak")));
    assert_eq!(fs::read(&path).unwrap(), b"v6");
}

#[test]
fn quick_successive_saves_make_one_backup() {
    let dir = TestDir::new();
    let path = dir.file("a.pvault");
    let mut file = VaultFile::create(&path, b"v0", Options::default()).unwrap(); // 10-minute interval
    assert!(file.save(b"v1").unwrap().backup.is_some());
    assert!(
        file.save(b"v2").unwrap().backup.is_none(),
        "the previous backup is too recent"
    );
    assert!(file.save(b"v3").unwrap().backup.is_none());
    let kept = backups(&file);
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0].1, b"v0",
        "it holds the state from before the burst of edits"
    );
}

#[test]
fn backups_can_be_turned_off_or_moved() {
    let dir = TestDir::new();
    let off = dir.file("off.pvault");
    let mut file = VaultFile::create(
        &off,
        b"a",
        Options {
            backups_to_keep: 0,
            ..every_save()
        },
    )
    .unwrap();
    file.save(b"b").unwrap();
    assert!(!file.backup_dir().exists());

    let elsewhere = TestDir::new();
    let moved = dir.file("moved.pvault");
    let options = Options {
        backup_dir: Some(elsewhere.0.clone()),
        ..every_save()
    };
    let mut file = VaultFile::create(&moved, b"a", options).unwrap();
    file.save(b"b").unwrap();
    assert_eq!(elsewhere.names().len(), 1);
    assert!(!dir.names().iter().any(|n| n.ends_with(".backups")));
}

#[test]
fn backups_of_different_vaults_in_one_folder_do_not_mix() {
    let dir = TestDir::new();
    let shared = TestDir::new();
    let options = |keep| Options {
        backups_to_keep: keep,
        backup_dir: Some(shared.0.clone()),
        ..every_save()
    };
    let mut one = VaultFile::create(&dir.file("one.pvault"), b"1a", options(1)).unwrap();
    let mut two = VaultFile::create(&dir.file("two.pvault"), b"2a", options(1)).unwrap();
    one.save(b"1b").unwrap();
    two.save(b"2b").unwrap();
    one.save(b"1c").unwrap();
    let names = shared.names();
    assert_eq!(names.len(), 2, "one backup each: {names:?}");
    let contents: Vec<_> = names
        .iter()
        .map(|n| fs::read(shared.file(n)).unwrap())
        .collect();
    assert!(contents.contains(&b"1b".to_vec()) && contents.contains(&b"2a".to_vec()));
}

// ---- with real encrypted sessions ----------------------------------------------------------------------

#[test]
fn full_cycle_create_edit_save_reopen() {
    let dir = TestDir::new();
    let path = dir.file("real.pvault");
    let creds = Credentials::new("correct horse", None);

    let mut s = session("correct horse", "first");
    let mut file = VaultFile::create_session(&path, &mut s, every_save()).unwrap();
    assert!(!s.is_dirty());

    let root = s.vault().root();
    s.vault_mut()
        .add_entry(
            root,
            Fields {
                title: "second".into(),
                ..Fields::default()
            },
            1_700_000_100,
        )
        .unwrap();
    assert!(s.is_dirty());
    file.save_session(&mut s).unwrap();
    assert!(!s.is_dirty());
    drop(file);

    let (mut file, reopened) = VaultFile::open_session(&path, &creds, every_save()).unwrap();
    let mut titles: Vec<_> = reopened
        .vault()
        .entries()
        .iter()
        .map(|e| e.fields.title.clone())
        .collect();
    titles.sort();
    assert_eq!(titles, ["first", "second"]);

    // A backup of the first save exists and still opens with the same password.
    let kept = backups(&file);
    assert_eq!(kept.len(), 1);
    let old = Session::open(&kept[0].1, &creds).unwrap();
    assert_eq!(old.vault().entries().len(), 1);
    assert!(
        file.save(b"").is_ok(),
        "raw saves are allowed (callers own the bytes)"
    );
}

#[test]
fn a_conflict_leaves_the_session_dirty() {
    let dir = TestDir::new();
    let path = dir.file("real.pvault");
    let mut s = session("pw", "site");
    let mut file = VaultFile::create_session(&path, &mut s, every_save()).unwrap();

    fs::write(&path, b"someone else").unwrap();
    let root = s.vault().root();
    s.vault_mut()
        .add_entry(
            root,
            Fields {
                title: "new".into(),
                ..Fields::default()
            },
            1_700_000_200,
        )
        .unwrap();
    assert!(matches!(
        file.save_session(&mut s),
        Err(Error::ExternalChange)
    ));
    assert!(s.is_dirty(), "the edit has not been saved");
    file.save_session_overwriting(&mut s).unwrap();
    assert!(!s.is_dirty());
}

#[test]
fn paths_work_relative_to_the_current_folder_name() {
    // Only the file name is given: the folder defaults to the current directory, which must exist.
    let dir = TestDir::new();
    let path: &Path = &dir.file("plain.pvault");
    let file = VaultFile::create(path, b"x", Options::default()).unwrap();
    assert_eq!(file.path().file_name().unwrap(), "plain.pvault");
}
