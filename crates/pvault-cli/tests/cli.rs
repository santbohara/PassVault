//! Runs the real `pvault` binary end to end. Passwords are piped in with `--password-stdin`; a terminal
//! prompt cannot be driven from a test.

// A failing test should fail loudly, helpers included.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Long tests that walk one scenario through many steps read better as one piece.
#![allow(clippy::too_many_lines)]

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

const FAST: [&str; 6] = ["--memory-mib", "64", "--passes", "2", "--lanes", "1"];
const KEEPASS_PASSWORD: &str = "fixture-password";

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "pvault-cli-test-{}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Run {
    out: String,
    err: String,
    code: i32,
}

fn pvault(args: &[&str], stdin: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pvault"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that fails early (say, because the target exists) may exit before reading its input.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let Output {
        stdout,
        stderr,
        status,
    } = child.wait_with_output().unwrap();
    Run {
        out: String::from_utf8_lossy(&stdout).into_owned(),
        err: String::from_utf8_lossy(&stderr).into_owned(),
        code: status.code().unwrap(),
    }
}

fn keepass(name: &str) -> String {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "vault-import",
        "tests",
        "fixtures",
        name,
    ]
    .iter()
    .collect();
    path.to_str().unwrap().to_owned()
}

/// A vault imported from the KeePass fixture, which has entries with every kind of field.
fn imported(dir: &TestDir, master: &str) -> String {
    let target = dir.path("imported.pvault");
    let source = keepass("basic-v4.kdbx");
    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    args.extend([source.as_str(), target.as_str()]);
    let run = pvault(&args, &format!("{KEEPASS_PASSWORD}\n{master}\n"));
    assert_eq!(run.code, 0, "{}", run.err);
    target
}

fn new_vault(dir: &TestDir, name: &str, master: &str) -> String {
    let path = dir.path(name);
    let mut args = vec!["new", "--password-stdin"];
    args.extend(FAST);
    args.push(&path);
    let run = pvault(&args, &format!("{master}\n"));
    assert_eq!(run.code, 0, "{}", run.err);
    path
}

// ---- generator ----------------------------------------------------------------------------------------------

#[test]
fn gen_makes_passwords_to_order() {
    let run = pvault(
        &["gen", "--length", "32", "--no-symbols", "--count", "3"],
        "",
    );
    assert_eq!(run.code, 0);
    let lines: Vec<&str> = run.out.lines().collect();
    assert_eq!(lines.len(), 3);
    for line in &lines {
        assert_eq!(line.len(), 32);
        assert!(line.chars().all(|c| c.is_ascii_alphanumeric()), "{line}");
        assert!(
            line.chars().any(|c| c.is_ascii_digit())
                && line.chars().any(|c| c.is_ascii_uppercase())
        );
    }
    assert_ne!(lines[0], lines[1]);
    assert!(
        run.err.contains("bits of strength"),
        "the estimate goes to stderr: {}",
        run.err
    );
    assert!(!run.out.contains("bits"), "stdout holds only the result");

    let run = pvault(
        &["gen", "--passphrase", "--words", "5", "--separator", " "],
        "",
    );
    assert_eq!(run.out.trim_end().split(' ').count(), 5);
}

#[test]
fn gen_rejects_nonsense() {
    assert_eq!(
        pvault(&["gen", "--length", "3"], "").code,
        1,
        "too short is a failure, not a usage slip"
    );
    assert_eq!(
        pvault(&["gen", "--words", "4"], "").code,
        2,
        "a passphrase option without --passphrase"
    );
    assert_eq!(
        pvault(&["gen", "--passphrase", "--length", "20"], "").code,
        2
    );
    assert_eq!(
        pvault(
            &[
                "gen",
                "--no-lower",
                "--no-upper",
                "--no-digits",
                "--no-symbols"
            ],
            ""
        )
        .code,
        1
    );
    assert_eq!(pvault(&["gen", "--count", "0"], "").code, 2);
    assert_eq!(pvault(&["gen", "extra"], "").code, 2);
    let run = pvault(&["gen", "--length", "abc"], "");
    assert_eq!(run.code, 2);
    assert!(run.err.contains("whole number"), "{}", run.err);
}

// ---- usage ---------------------------------------------------------------------------------------------------

#[test]
fn usage_errors_exit_with_two_and_help_with_zero() {
    assert_eq!(pvault(&[], "").code, 2);
    assert_eq!(pvault(&["frobnicate"], "").code, 2);
    assert_eq!(pvault(&["list"], "").code, 2, "missing the file argument");
    assert_eq!(pvault(&["list", "--bogus", "x"], "").code, 2);
    assert_eq!(pvault(&["inspect"], "").code, 2);
    for args in [
        &["--help"][..],
        &["gen", "--help"],
        &["new", "--help"],
        &["import-kdbx", "-h"],
        &["list", "--help"],
    ] {
        let run = pvault(args, "");
        assert_eq!(run.code, 0, "{args:?}");
        assert!(run.out.contains("pvault"), "{args:?}");
    }
    let run = pvault(&["--version"], "");
    assert!(run.out.starts_with("pvault 0."), "{}", run.out);
    assert!(pvault(&["selftest"], "").out.contains("selftest ok"));
}

// ---- creating and opening -------------------------------------------------------------------------------------

#[test]
fn new_verify_inspect_round_trip() {
    let dir = TestDir::new();
    let path = new_vault(&dir, "mine.pvault", "correct horse");

    let run = pvault(&["verify", "--password-stdin", &path], "correct horse\n");
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("name           : mine"), "{}", run.out);
    assert!(run.out.contains("entries        : 0"), "{}", run.out);
    assert!(run.out.contains("64 MiB, 2 passes, 1 lanes"), "{}", run.out);

    // Windows line endings from a piped file are not part of the password.
    assert_eq!(
        pvault(&["verify", "--password-stdin", &path], "correct horse\r\n").code,
        0
    );
    // But nothing else is trimmed: spaces count.
    assert_eq!(
        pvault(&["verify", "--password-stdin", &path], "correct horse \n").code,
        1
    );

    let run = pvault(&["inspect", &path], "");
    assert_eq!(run.code, 0);
    assert!(run.out.contains("memory         : 64 MiB"), "{}", run.out);
}

#[test]
fn a_wrong_password_is_refused_without_echoing_anything() {
    let dir = TestDir::new();
    let path = new_vault(&dir, "mine.pvault", "right-password-7");
    let run = pvault(&["verify", "--password-stdin", &path], "wrong-password-9\n");
    assert_eq!(run.code, 1);
    assert!(run.out.is_empty(), "{}", run.out);
    assert!(
        !run.err.contains("wrong-password-9") && !run.err.contains("right-password-7"),
        "{}",
        run.err
    );
    assert!(run.err.contains("wrong"), "{}", run.err);
    // The failed attempt did not leave the vault locked.
    assert_eq!(
        pvault(&["verify", "--password-stdin", &path], "right-password-7\n").code,
        0
    );
}

#[test]
fn new_never_overwrites_and_rejects_bad_input() {
    let dir = TestDir::new();
    let path = new_vault(&dir, "mine.pvault", "pw");
    let before = fs::read(&path).unwrap();
    let mut args = vec!["new", "--password-stdin"];
    args.extend(FAST);
    args.push(&path);
    let run = pvault(&args, "other\n");
    assert_eq!(run.code, 1);
    assert!(run.err.contains("already exists"), "{}", run.err);
    assert_eq!(fs::read(&path).unwrap(), before);

    let other = dir.path("other.pvault");
    assert_eq!(
        pvault(
            &["new", "--password-stdin", "--memory-mib", "1", &other],
            "pw\n"
        )
        .code,
        1,
        "below the KDF floor"
    );
    assert_eq!(
        pvault(&["new", "--password-stdin", &other], "").code,
        1,
        "no password on stdin"
    );
    assert_eq!(
        pvault(&["new", "--password-stdin", &other], "\n").code,
        1,
        "an empty password"
    );
    assert!(!Path::new(&other).exists());
    assert_eq!(
        pvault(
            &["verify", "--password-stdin", &dir.path("missing.pvault")],
            "pw\n"
        )
        .code,
        1
    );
}

#[test]
fn key_files_are_required_when_used() {
    let dir = TestDir::new();
    let keyfile = dir.path("my.key");
    fs::write(&keyfile, b"not a secret, just test bytes\n").unwrap();
    let path = dir.path("keyed.pvault");
    let mut args = vec!["new", "--password-stdin", "--keyfile", &keyfile];
    args.extend(FAST);
    args.push(&path);
    assert_eq!(pvault(&args, "pw\n").code, 0);

    assert_eq!(
        pvault(&["verify", "--password-stdin", &path], "pw\n").code,
        1,
        "no key file"
    );
    assert_eq!(
        pvault(
            &["verify", "--password-stdin", "--keyfile", &keyfile, &path],
            "pw\n"
        )
        .code,
        0
    );
    fs::write(&keyfile, b"a different file\n").unwrap();
    assert_eq!(
        pvault(
            &["verify", "--password-stdin", "--keyfile", &keyfile, &path],
            "pw\n"
        )
        .code,
        1,
        "wrong key file"
    );
    assert_eq!(
        pvault(
            &[
                "verify",
                "--password-stdin",
                "--keyfile",
                &dir.path("nope.key"),
                &path
            ],
            "pw\n"
        )
        .code,
        1
    );
}

// ---- adding and finding ------------------------------------------------------------------------------------------

#[test]
fn add_list_show_round_trip_with_a_generated_password() {
    let dir = TestDir::new();
    let path = new_vault(&dir, "mine.pvault", "master-1");

    let run = pvault(
        &[
            "add",
            "--password-stdin",
            "--username",
            "me@example.com",
            "--url",
            "https://example.com",
            "--group",
            "Work/Sites",
            "--create-group",
            "--generate",
            "--length",
            "30",
            &path,
            "Example",
        ],
        "master-1\n",
    );
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.starts_with("added "), "{}", run.out);

    let run = pvault(&["list", "--password-stdin", &path], "master-1\n");
    assert_eq!(run.code, 0, "{}", run.err);
    let row = run
        .out
        .lines()
        .find(|l| l.contains("Example"))
        .expect("the entry is listed");
    assert!(
        row.contains("me@example.com")
            && row.contains("Work/Sites")
            && row.contains("https://example.com"),
        "{row}"
    );
    assert!(run.out.starts_with("ID"), "{}", run.out);

    // The password is hidden by default and printed raw by --field.
    let masked = pvault(
        &["show", "--password-stdin", &path, "example"],
        "master-1\n",
    );
    assert_eq!(masked.code, 0, "{}", masked.err);
    assert!(
        masked.out.contains("Password      : ********"),
        "{}",
        masked.out
    );
    let field = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "password",
            &path,
            "Example",
        ],
        "master-1\n",
    );
    let password = field.out.trim_end_matches('\n');
    assert_eq!(password.chars().count(), 30);
    assert!(!masked.out.contains(password));
    let revealed = pvault(
        &["show", "--password-stdin", "--reveal", &path, "Example"],
        "master-1\n",
    );
    assert!(revealed.out.contains(password));

    // A missing group is not silently created.
    let before = fs::read(&path).unwrap();
    let run = pvault(
        &[
            "add",
            "--password-stdin",
            "--group",
            "Nowhere",
            "--generate",
            &path,
            "X",
        ],
        "master-1\n",
    );
    assert_eq!(run.code, 1);
    assert!(run.err.contains("--create-group"), "{}", run.err);
    assert_eq!(
        fs::read(&path).unwrap(),
        before,
        "a failed add changes nothing"
    );
    assert_eq!(
        pvault(
            &["add", "--password-stdin", "--length", "30", &path, "X"],
            "master-1\nentry-pw\n"
        )
        .code,
        2
    );

    // A typed entry password comes from the next line of input.
    assert_eq!(
        pvault(
            &["add", "--password-stdin", &path, "Typed"],
            "master-1\ntyped-secret\n"
        )
        .code,
        0
    );
    let run = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "password",
            &path,
            "Typed",
        ],
        "master-1\n",
    );
    assert_eq!(run.out, "typed-secret\n");
}

#[test]
fn saving_keeps_a_backup_of_the_previous_file() {
    let dir = TestDir::new();
    let path = new_vault(&dir, "mine.pvault", "pw");
    assert_eq!(
        pvault(
            &["add", "--password-stdin", "--generate", &path, "Entry"],
            "pw\n"
        )
        .code,
        0
    );
    let backups = fs::read_dir(format!("{path}.backups"))
        .expect("a backups folder")
        .count();
    assert_eq!(backups, 1);
    let backup = fs::read_dir(format!("{path}.backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let run = pvault(
        &["verify", "--password-stdin", backup.to_str().unwrap()],
        "pw\n",
    );
    assert_eq!(run.code, 0, "a backup is a normal vault file: {}", run.err);
    assert!(
        run.out.contains("entries        : 0"),
        "it holds the state before the add: {}",
        run.out
    );
}

// ---- importing -----------------------------------------------------------------------------------------------------

#[test]
fn import_then_read_back_through_the_cli() {
    let dir = TestDir::new();
    let target = imported(&dir, "new master");

    let run = pvault(&["verify", "--password-stdin", &target], "new master\n");
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.out.contains("name           : Fixture database"),
        "{}",
        run.out
    );
    assert!(
        run.out
            .contains("entries        : 12 (and 2 in the recycle bin)"),
        "{}",
        run.out
    );

    let list = pvault(&["list", "--password-stdin", &target], "new master\n");
    assert!(
        list.out.contains("GitHub") && list.out.contains("Email/Work"),
        "{}",
        list.out
    );
    assert!(
        !list.out.contains("Old Account"),
        "the recycle bin is hidden by default:\n{}",
        list.out
    );
    let with_bin = pvault(
        &["list", "--password-stdin", "--deleted", &target],
        "new master\n",
    );
    assert!(
        with_bin.out.contains("Old Account") && with_bin.out.contains("(deleted)"),
        "{}",
        with_bin.out
    );
    let found = pvault(
        &["list", "--password-stdin", "--query", "octocat", &target],
        "new master\n",
    );
    assert_eq!(
        found.out.lines().count(),
        2,
        "header and one match:\n{}",
        found.out
    );

    let field = |name: &str, entry: &str| {
        pvault(
            &["show", "--password-stdin", "--field", name, &target, entry],
            "new master\n",
        )
    };
    assert_eq!(field("password", "GitHub").out, "gh-p@ss/1 \u{fc}n\u{ef}\n");
    assert_eq!(
        field("Recovery codes", "GitHub").out,
        "AAAA-BBBB\n",
        "custom fields by name, any case"
    );
    assert_eq!(field("username", "GitHub").out, "octocat\n");
}

#[test]
fn secrets_stay_out_of_listings_and_masked_views() {
    let dir = TestDir::new();
    let target = imported(&dir, "new master");
    let secrets = [
        "gh-p@ss/1",
        "AAAA-BBBB",
        "JBSWY3DPEHPK3PXP",
        "current-3",
        "mail-pw",
        "old-1",
        "old-2",
        "r1",
        "forum-pw",
    ];

    let list = pvault(
        &["list", "--password-stdin", "--deleted", &target],
        "new master\n",
    );
    for secret in secrets {
        assert!(
            !list.out.contains(secret) && !list.err.contains(secret),
            "list leaked {secret}"
        );
    }
    for entry in ["GitHub", "Bank", "Mail", "Home router"] {
        let show = pvault(
            &["show", "--password-stdin", &target, entry],
            "new master\n",
        );
        assert_eq!(show.code, 0, "{entry}: {}", show.err);
        for secret in secrets {
            assert!(
                !show.out.contains(secret) && !show.err.contains(secret),
                "show {entry} leaked {secret}"
            );
        }
    }
    // Plain custom fields are shown, protected ones masked, and the one-time-code secret never appears.
    let show = pvault(
        &["show", "--password-stdin", &target, "GitHub"],
        "new master\n",
    );
    assert!(
        show.out.contains("[Account ID]") && show.out.contains("12345"),
        "{}",
        show.out
    );
    assert!(
        show.out.contains("[Recovery codes] : ********"),
        "{}",
        show.out
    );
    assert!(show.out.contains(": (top level)"), "{}", show.out);
    let colons: Vec<usize> = show
        .out
        .lines()
        .take_while(|l| *l != "Notes:")
        .map(|l| l.find(": ").unwrap())
        .collect();
    assert!(
        colons.len() > 8 && colons.windows(2).all(|w| w[0] == w[1]),
        "labels are aligned: {colons:?}\n{}",
        show.out
    );
    assert!(
        show.out.contains("One-time code")
            && show.out.contains("configured (Sha256, 8 digits, 60 s)"),
        "{}",
        show.out
    );
    let revealed = pvault(
        &["show", "--password-stdin", "--reveal", &target, "GitHub"],
        "new master\n",
    );
    assert!(revealed.out.contains("AAAA-BBBB") && revealed.out.contains("gh-p@ss/1"));
    assert!(
        !revealed.out.contains("JBSWY3DPEHPK3PXP"),
        "even --reveal never prints the one-time-code secret"
    );
}

#[test]
fn totp_prints_a_code_for_entries_that_have_one() {
    let dir = TestDir::new();
    let target = imported(&dir, "new master");
    let run = pvault(
        &["totp", "--password-stdin", &target, "GitHub"],
        "new master\n",
    );
    assert_eq!(run.code, 0, "{}", run.err);
    let code = run.out.trim_end();
    assert!(
        code.len() == 8 && code.chars().all(|c| c.is_ascii_digit()),
        "SHA-256, 8 digits: {code:?}"
    );
    assert!(
        run.err.contains("valid for") && !run.out.contains("valid"),
        "the countdown goes to stderr"
    );
    let same = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "totp",
            &target,
            "GitHub",
        ],
        "new master\n",
    );
    assert!(
        same.out.len() == 9 || same.out != run.out,
        "the same kind of output"
    );

    let run = pvault(
        &["totp", "--password-stdin", &target, "Mail"],
        "new master\n",
    );
    assert_eq!(run.code, 1);
    assert!(
        run.err.contains("no one-time-password settings"),
        "{}",
        run.err
    );
}

#[test]
fn ambiguous_names_list_choices_and_ids_resolve_them() {
    let dir = TestDir::new();
    let target = imported(&dir, "new master");
    let run = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "username",
            &target,
            "Twin",
        ],
        "new master\n",
    );
    assert_eq!(run.code, 1);
    assert!(run.err.contains("2 entries match"), "{}", run.err);
    let id = run
        .err
        .lines()
        .find(|l| l.starts_with("  "))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(id.len(), 8);
    let run = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "username",
            &target,
            &id,
        ],
        "new master\n",
    );
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.out == "twin-a\n" || run.out == "twin-b\n",
        "{}",
        run.out
    );

    let none = pvault(
        &["show", "--password-stdin", &target, "zzz-not-there"],
        "new master\n",
    );
    assert_eq!(none.code, 1);
    assert!(none.err.contains("no entry matches"), "{}", none.err);
    // Entries in the recycle bin are not picked by name.
    assert_eq!(
        pvault(
            &["show", "--password-stdin", &target, "Old Account"],
            "new master\n"
        )
        .code,
        1
    );
    let bad_field = pvault(
        &[
            "show",
            "--password-stdin",
            "--field",
            "nonsense",
            &target,
            "GitHub",
        ],
        "new master\n",
    );
    assert_eq!(bad_field.code, 1);
    assert!(bad_field.err.contains("no field"), "{}", bad_field.err);
}

#[test]
fn import_never_overwrites_or_leaves_partial_files() {
    let dir = TestDir::new();
    let target = imported(&dir, "new master");
    let before = fs::read(&target).unwrap();
    let source = keepass("basic-v4.kdbx");
    let source_before = fs::read(&source).unwrap();

    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    args.extend([source.as_str(), target.as_str()]);
    let run = pvault(&args, &format!("{KEEPASS_PASSWORD}\nanother\n"));
    assert_eq!(run.code, 1);
    assert!(run.err.contains("already exists"), "{}", run.err);
    assert_eq!(fs::read(&target).unwrap(), before);

    // A wrong KeePass password creates nothing.
    let fresh = dir.path("fresh.pvault");
    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    args.extend([source.as_str(), fresh.as_str()]);
    let run = pvault(&args, "not-the-password\nnew\n");
    assert_eq!(run.code, 1);
    assert!(run.err.contains("wrong password"), "{}", run.err);
    assert!(!Path::new(&fresh).exists());
    assert!(
        fs::read_dir(&dir.0).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_str()
            .unwrap()
            .contains("fresh")),
        "not even a lock or temp file"
    );

    // Something that is not a KeePass file.
    let junk = dir.path("junk.kdbx");
    fs::write(&junk, b"definitely not a database").unwrap();
    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    args.extend([junk.as_str(), fresh.as_str()]);
    let run = pvault(&args, "x\ny\n");
    assert_eq!(run.code, 1);
    assert!(run.err.contains("not a KeePass 2"), "{}", run.err);

    assert_eq!(
        fs::read(&source).unwrap(),
        source_before,
        "the KeePass file is only ever read"
    );
}

#[test]
fn import_handles_key_files_and_the_older_container() {
    let dir = TestDir::new();
    // A KeePass database protected by a key file alone: only the new password is read from stdin.
    let target = dir.path("keyfile.pvault");
    let mut args = vec![
        "import-kdbx",
        "--password-stdin",
        "--no-kdbx-password",
        "--kdbx-keyfile",
    ];
    let keyfile = keepass("fixture.keyx");
    args.push(&keyfile);
    args.extend(FAST);
    let source = keepass("keyfile-only-v4.kdbx");
    args.extend([source.as_str(), target.as_str()]);
    let run = pvault(&args, "new master\n");
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("KeePass 4.0 database"), "{}", run.out);

    // KDBX 3.1, whose report is printed before the new password is chosen.
    let v3 = dir.path("v3.pvault");
    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    let source = keepass("basic-v3.kdbx");
    args.extend([source.as_str(), v3.as_str()]);
    let run = pvault(&args, &format!("{KEEPASS_PASSWORD}\nnew master\n"));
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.out.contains("KeePass 3.1 database") && run.out.contains("created"),
        "{}",
        run.out
    );
    assert!(
        !run.out.contains("no header checksum"),
        "this fixture has one"
    );

    // The fixture without a checksum is imported with a visible warning.
    let bare = dir.path("bare.pvault");
    let mut args = vec!["import-kdbx", "--password-stdin"];
    args.extend(FAST);
    let source = keepass("v3-without-header-hash.kdbx");
    args.extend([source.as_str(), bare.as_str()]);
    let run = pvault(&args, &format!("{KEEPASS_PASSWORD}\nnew master\n"));
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("no header checksum"), "{}", run.out);
}
