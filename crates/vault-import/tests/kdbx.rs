//! Imports real KeePass files written by pykeepass (see `tools/gen_kdbx_fixtures.py`) and checks what
//! comes out. pykeepass shares no code with the parser PassVault uses, so these are cross-checks.

// A failing test should fail loudly, helpers included.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Long tests that walk one fixture through many checks read better as one piece.
#![allow(clippy::too_many_lines)]

use std::{fs, path::PathBuf};

use vault_core::{Credentials, Entry, Session, Vault, kdf::KdfParams, totp::Algorithm};
use vault_import::{Error, ImportReport, Imported, KdbxKey, import_kdbx};

const PASSWORD: &str = "fixture-password";
const NOW: i64 = 1_800_000_000;

// Expected times, computed independently in Python.
const GITHUB_CREATED: i64 = 1_577_872_800; // 2020-01-01 10:00:00
const GITHUB_MODIFIED: i64 = 1_588_680_000; // 2020-05-05 12:00:00
const GITHUB_EXPIRES: i64 = 1_924_992_000; // 2031-01-01 00:00:00
const MAIL_TIME: i64 = 1_551_582_183; // 2019-03-03 03:03:03
const BANK_EDIT_1: i64 = 1_612_325_106; // 2021-02-03 04:05:06
const BANK_CURRENT: i64 = 1_646_370_367; // 2022-03-04 05:06:07
const FORUM_CREATED: i64 = 1_580_608_922; // 2020-02-02 02:02:02
const ROUTER_EDIT_1: i64 = 1_593_561_600; // 2020-07-01
const TRASHED: i64 = 1_694_250_549; // 2023-09-09 09:09:09

fn fixture(name: &str) -> Vec<u8> {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", name]
        .iter()
        .collect();
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn password() -> KdbxKey<'static> {
    KdbxKey {
        password: Some(PASSWORD),
        keyfile: None,
    }
}

fn import(name: &str, key: &KdbxKey<'_>) -> Imported {
    import_kdbx(&fixture(name), key, NOW).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn entry<'a>(vault: &'a Vault, title: &str) -> &'a Entry {
    let matches: Vec<_> = vault
        .entries()
        .iter()
        .filter(|e| e.fields.title == title)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one entry titled {title:?}"
    );
    matches[0]
}

fn path_of(vault: &Vault, entry: &Entry) -> String {
    vault.group_path(entry.group).join("/")
}

// ---- the main file, in every container flavour ------------------------------------------------------------

/// Everything about an import that does not depend on when the fixture was generated.
fn canonical(vault: &Vault) -> Vec<String> {
    let mut lines: Vec<String> = vault
        .entries()
        .iter()
        .map(|e| {
            let f = &e.fields;
            let mut custom: Vec<_> =
                f.custom.iter().map(|c| format!("{}={}({})", c.name, c.value.expose(), c.protected)).collect();
            custom.sort();
            let history: Vec<_> =
                e.history.iter().map(|v| format!("{}:{}", v.fields.title, v.fields.password.expose())).collect();
            let attachments: Vec<_> =
                e.attachments.iter().map(|a| format!("{}:{}", a.name, a.data.len())).collect();
            format!(
                "{} | {} | {} | {} | {} | {} | {:?} | {:?} | {:?} | totp={:?} | hist={:?} | att={:?} | deleted={}",
                path_of(vault, e),
                f.title,
                f.username,
                f.password.expose(),
                f.url,
                f.notes.replace('\n', "\\n"),
                f.tags,
                f.expires_at,
                custom,
                f.totp.as_ref().map(|t| (t.secret.expose().to_vec(), t.algorithm, t.digits, t.period, &t.issuer)),
                history,
                attachments,
                e.deleted_at.is_some(),
            )
        })
        .collect();
    lines.sort();
    lines
}

fn check_basic(imported: &Imported, version: (u16, u16)) {
    let Imported { vault, report } = imported;
    assert_eq!(report.kdbx_version, version);
    assert_eq!(vault.name(), "Fixture database");
    assert!(report.skipped.is_empty(), "{report}");
    assert_eq!(
        (
            report.entries,
            report.deleted_entries,
            report.groups,
            report.deleted_groups
        ),
        (14, 2, 4, 1),
        "{report}"
    );
    assert_eq!(
        (report.history_versions, report.attachments, report.totp),
        (5, 2, 2),
        "{report}"
    );
    assert_eq!(
        report.totp_kept_as_text, 2,
        "the two OTP values PassVault cannot use"
    );
    assert_eq!(report.autotype_entries, 1);
    assert_eq!(
        (
            report.history_dropped,
            report.flattened_groups,
            report.tags_adjusted
        ),
        (0, 0, 0)
    );
    assert!(!report.header_unverified, "{report}");
    vault.validate().unwrap();

    // Group tree.
    let mut groups: Vec<String> = vault
        .groups()
        .iter()
        .map(|g| {
            format!(
                "{}{}",
                vault.group_path(g.id).join("/"),
                if g.deleted_at.is_some() {
                    " [deleted]"
                } else {
                    ""
                }
            )
        })
        .collect();
    groups.sort();
    // `group_path` leaves out the root, so the root itself is the empty path.
    assert_eq!(
        groups,
        ["", "Banking", "Email", "Email/Work", "Old Group [deleted]"]
    );
}

#[test]
fn kdbx4_aes_argon2d_imports_everything() {
    let imported = import("basic-v4.kdbx", &password());
    check_basic(&imported, (4, 0));
    check_entries(&imported.vault);
}

#[test]
fn kdbx4_chacha20_argon2id_matches() {
    let a = import("basic-v4.kdbx", &password());
    let b = import("chacha-argon2id-v4.kdbx", &password());
    check_basic(&b, (4, 0));
    assert_eq!(canonical(&a.vault), canonical(&b.vault));
}

#[test]
fn kdbx3_matches_kdbx4_in_every_field() {
    let v4 = import("basic-v4.kdbx", &password());
    let v3 = import("basic-v3.kdbx", &password());
    check_basic(&v3, (3, 1));
    assert_eq!(
        canonical(&v4.vault),
        canonical(&v3.vault),
        "the same content through the older container"
    );
    check_entries(&v3.vault);
    let bare = import("v3-without-header-hash.kdbx", &password());
    assert_eq!(canonical(&v4.vault), canonical(&bare.vault));
    check_entries(&bare.vault);
}

/// The detailed expectations, run against both container versions.
fn check_entries(vault: &Vault) {
    // GitHub: every kind of field.
    let github = entry(vault, "GitHub");
    assert_eq!(path_of(vault, github), "", "directly in the root");
    assert_eq!(github.fields.username, "octocat");
    assert_eq!(github.fields.password.expose(), "gh-p@ss/1 \u{fc}n\u{ef}");
    assert_eq!(github.fields.url, "https://github.com");
    assert_eq!(
        github.fields.notes,
        "line one\nline two \u{2014} \u{fc}n\u{ef}code \u{2713}"
    );
    assert_eq!(github.fields.tags, ["dev", "Work"]);
    assert_eq!(github.fields.expires_at, Some(GITHUB_EXPIRES));
    assert_eq!(
        (github.created_at, github.modified_at),
        (GITHUB_CREATED, GITHUB_MODIFIED)
    );
    let custom: Vec<_> = github
        .fields
        .custom
        .iter()
        .map(|c| (c.name.as_str(), c.value.expose(), c.protected))
        .collect();
    assert_eq!(
        custom,
        [
            ("Account ID", "12345", false),
            ("Recovery codes", "AAAA-BBBB", true)
        ]
    );
    let totp = github
        .fields
        .totp
        .as_ref()
        .expect("the otp field becomes a generator");
    assert_eq!(totp.secret.expose(), b"Hello!\xde\xad\xbe\xef");
    assert_eq!(
        (totp.algorithm, totp.digits, totp.period),
        (Algorithm::Sha256, 8, 60)
    );
    assert_eq!(
        (totp.issuer.as_str(), totp.account.as_str()),
        ("GitHub", "octocat")
    );
    assert!(
        github.fields.custom.iter().all(|c| c.name != "otp"),
        "no duplicate copy of the secret"
    );

    // Nested group.
    assert_eq!(path_of(vault, entry(vault, "Mail")), "Email/Work");
    assert_eq!(entry(vault, "Mail").created_at, MAIL_TIME);
    assert_eq!(path_of(vault, entry(vault, "Bank")), "Banking");

    // History and when the password was set.
    let bank = entry(vault, "Bank");
    let versions: Vec<_> = bank
        .history
        .iter()
        .map(|v| (v.at, v.fields.password.expose()))
        .collect();
    assert_eq!(
        versions,
        [(GITHUB_CREATED, "old-1"), (BANK_EDIT_1, "old-2")]
    );
    assert_eq!(bank.fields.password.expose(), "current-3");
    assert_eq!(
        bank.password_changed_at, BANK_CURRENT,
        "the latest edit changed the password"
    );

    let forum = entry(vault, "Forum (renamed)");
    assert_eq!(forum.history.len(), 1);
    assert_eq!(
        forum.password_changed_at, FORUM_CREATED,
        "only the title was ever edited"
    );

    let router = entry(vault, "Home router");
    assert_eq!(router.history.len(), 2);
    assert_eq!(router.fields.password.expose(), "r2");
    assert_eq!(
        router.password_changed_at, ROUTER_EDIT_1,
        "the title edit after it does not count"
    );

    // Attachments keep their exact bytes.
    let docs = entry(vault, "Documents");
    let attachments: Vec<_> = docs
        .attachments
        .iter()
        .map(|a| (a.name.as_str(), a.data.expose().to_vec()))
        .collect();
    assert_eq!(
        attachments,
        [
            ("blob.bin", (0..=255u8).collect::<Vec<_>>()),
            ("note.txt", b"hello attachment\n".to_vec())
        ]
    );

    // The older plug-in's TOTP fields, checked against the RFC 6238 SHA-256 test vector.
    let tray = entry(vault, "TrayTOTP");
    let totp = tray
        .fields
        .totp
        .as_ref()
        .expect("TimeOtp-* fields become a generator");
    assert_eq!(
        (totp.algorithm, totp.digits, totp.period),
        (Algorithm::Sha256, 8, 30)
    );
    assert_eq!(totp.code_at(59), "46119246");
    assert!(
        tray.fields.custom.is_empty(),
        "the TimeOtp-* fields are not kept twice"
    );

    // OTP values PassVault cannot use stay readable as ordinary fields.
    for (title, value) in [
        ("Odd OTP", "not a uri"),
        (
            "Steam",
            "otpauth://totp/Steam:s?secret=JBSWY3DPEHPK3PXP&encoder=steam",
        ),
    ] {
        let e = entry(vault, title);
        assert!(e.fields.totp.is_none());
        assert_eq!(e.fields.custom.len(), 1);
        assert_eq!(
            (
                e.fields.custom[0].name.as_str(),
                e.fields.custom[0].value.expose()
            ),
            ("otp", value)
        );
    }

    // Awkward titles.
    let untitled: Vec<_> = vault
        .entries()
        .iter()
        .filter(|e| e.fields.title.is_empty())
        .collect();
    assert_eq!(untitled.len(), 1);
    assert_eq!(untitled[0].fields.username, "no-title-user");
    assert_eq!(
        vault
            .entries()
            .iter()
            .filter(|e| e.fields.title == "Twin")
            .count(),
        2
    );

    // The recycle bin.
    let old = entry(vault, "Old Account");
    assert_eq!(old.deleted_at, Some(TRASHED));
    assert_eq!(
        path_of(vault, old),
        "",
        "directly in the bin: restorable to the top level"
    );
    let nested = entry(vault, "Old Group Entry");
    assert_eq!(nested.deleted_at, Some(TRASHED));
    assert_eq!(path_of(vault, nested), "Old Group");
    let old_group = vault
        .groups()
        .iter()
        .find(|g| g.name == "Old Group")
        .unwrap();
    assert_eq!(old_group.deleted_at, Some(TRASHED));
    assert_eq!(old_group.parent, Some(vault.root()));
    for e in vault
        .entries()
        .iter()
        .filter(|e| !e.fields.title.starts_with("Old "))
    {
        assert_eq!(e.deleted_at, None, "{:?} is not in the bin", e.fields.title);
    }
}

#[test]
fn imported_ids_are_fresh_every_time() {
    let a = import("basic-v4.kdbx", &password());
    let b = import("basic-v4.kdbx", &password());
    assert_ne!(entry(&a.vault, "GitHub").id, entry(&b.vault, "GitHub").id);
    assert_ne!(a.vault.root(), b.vault.root());
}

#[test]
fn the_result_can_be_saved_and_reopened() {
    let imported = import("basic-v3.kdbx", &password());
    let before = canonical(&imported.vault);
    let params = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap();
    let credentials = Credentials::new("a new PassVault password", None);
    let session = Session::create(imported.vault, &credentials, params).unwrap();
    let sealed = session.seal().unwrap();
    let reopened = Session::open(&sealed.bytes, &credentials).unwrap();
    assert_eq!(canonical(reopened.vault()), before);
}

#[test]
fn the_report_reads_clearly() {
    let text = import("basic-v4.kdbx", &password()).report.to_string();
    assert!(text.contains("KeePass 4.0 database"), "{text}");
    assert!(text.contains("12 entries and 3 groups"), "{text}");
    assert!(
        text.contains("2 entries and 1 group from the recycle bin"),
        "{text}"
    );
    assert!(
        text.contains("1 entry with auto-type settings (not imported)"),
        "{text}"
    );
    assert!(
        text.contains("5 history versions, 2 attachments, 2 one-time-password generators"),
        "{text}"
    );
    assert!(
        text.contains("note: 2 one-time-password settings kept as plain custom fields"),
        "{text}"
    );
    assert!(!text.contains("fixture-password") && !text.contains("s3cret"));
}

// ---- keys ---------------------------------------------------------------------------------------------------

#[test]
fn key_files_work_alone_and_together_with_a_password() {
    let bare = fixture("fixture.key");
    let xml = fixture("fixture.keyx");

    let both = KdbxKey {
        password: Some(PASSWORD),
        keyfile: Some(&bare),
    };
    assert_eq!(
        canonical(&import("password-and-keyfile-v4.kdbx", &both).vault),
        canonical(&import("basic-v4.kdbx", &password()).vault)
    );

    let only = KdbxKey {
        password: None,
        keyfile: Some(&xml),
    };
    check_basic(&import("keyfile-only-v4.kdbx", &only), (4, 0));
}

#[test]
fn a_missing_or_wrong_key_is_reported_as_such() {
    let bare = fixture("fixture.key");
    let xml = fixture("fixture.keyx");
    let wrong = |p: Option<&'static str>, k: Option<&[u8]>, file: &str| {
        import_kdbx(
            &fixture(file),
            &KdbxKey {
                password: p,
                keyfile: k,
            },
            NOW,
        )
        .unwrap_err()
    };
    for file in ["basic-v4.kdbx", "basic-v3.kdbx", "chacha-argon2id-v4.kdbx"] {
        assert!(
            matches!(wrong(Some("not the password"), None, file), Error::WrongKey),
            "{file}"
        );
        assert!(matches!(wrong(None, None, file), Error::NoKey), "{file}");
    }
    // The file needs both parts.
    assert!(matches!(
        wrong(Some(PASSWORD), None, "password-and-keyfile-v4.kdbx"),
        Error::WrongKey
    ));
    assert!(matches!(
        wrong(None, Some(&bare), "password-and-keyfile-v4.kdbx"),
        Error::WrongKey
    ));
    assert!(matches!(
        wrong(Some(PASSWORD), Some(&xml), "password-and-keyfile-v4.kdbx"),
        Error::WrongKey
    ));
    // The file needs only the key file.
    assert!(matches!(
        wrong(Some(PASSWORD), Some(&xml), "keyfile-only-v4.kdbx"),
        Error::WrongKey
    ));
    assert!(matches!(
        wrong(None, Some(&bare), "keyfile-only-v4.kdbx"),
        Error::WrongKey
    ));
    // Neither a password nor a key file: refused before any work is done.
    assert!(matches!(
        wrong(None, None, "keyfile-only-v4.kdbx"),
        Error::NoKey
    ));
}

#[test]
fn password_text_is_taken_exactly_as_typed() {
    // KeePass hashes the exact bytes of the password. PassVault's own vaults normalise passwords (NFKC),
    // but an import must not, or a database whose password has a decomposed character (typical of text
    // typed on macOS) would stop opening. The password is "cafe" + combining acute, then a precomposed
    // e-acute, then a circled digit one.
    let exact = "cafe\u{301}-\u{e9}-\u{2460}";
    let open = |password: &str| {
        import_kdbx(
            &fixture("unicode-password-v4.kdbx"),
            &KdbxKey {
                password: Some(password),
                keyfile: None,
            },
            NOW,
        )
    };
    assert!(open(exact).is_ok());
    for (form, text) in [
        ("NFC", "caf\u{e9}-\u{e9}-\u{2460}"),
        ("NFD", "cafe\u{301}-e\u{301}-\u{2460}"),
        ("NFKC", "caf\u{e9}-\u{e9}-1"),
        ("NFKD", "cafe\u{301}-e\u{301}-1"),
    ] {
        assert!(
            matches!(open(text), Err(Error::WrongKey)),
            "{form} form must not unlock it"
        );
    }
}

#[test]
fn the_key_is_never_printed() {
    let key = KdbxKey {
        password: Some("hunter2-secret"),
        keyfile: Some(b"KEYFILE-BYTES"),
    };
    let shown = format!("{key:?}");
    assert!(
        !shown.contains("hunter2") && !shown.contains("KEYFILE"),
        "{shown}"
    );
}

// ---- bad input ------------------------------------------------------------------------------------------------

#[test]
fn files_that_are_not_databases_are_recognised() {
    assert!(matches!(
        import_kdbx(b"", &password(), NOW),
        Err(Error::NotKdbx)
    ));
    assert!(matches!(
        import_kdbx(b"password,url\nx,y\n", &password(), NOW),
        Err(Error::NotKdbx)
    ));
    assert!(matches!(
        import_kdbx(&fixture("fixture.key"), &password(), NOW),
        Err(Error::NotKdbx)
    ));
    // A KeePass 1 database.
    let kdb1 = [
        0x03, 0xD9, 0xA2, 0x9A, 0x65, 0xFB, 0x4B, 0xB5, 0, 0, 3, 0, 1, 2, 3, 4,
    ];
    assert!(matches!(
        import_kdbx(&kdb1, &password(), NOW),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn truncated_files_fail_cleanly_and_never_panic() {
    for name in [
        "basic-v4.kdbx",
        "basic-v3.kdbx",
        "v3-without-header-hash.kdbx",
    ] {
        let good = fixture(name);
        let mut cuts: Vec<usize> = (0..200).collect();
        cuts.extend([
            good.len() / 3,
            good.len() / 2,
            good.len() - 33,
            good.len() - 1,
        ]);
        for cut in cuts {
            assert!(
                import_kdbx(&good[..cut], &password(), NOW).is_err(),
                "{name} cut at {cut} was accepted"
            );
        }
    }
}

/// The one rule that matters for damaged files: a flipped byte is either refused, or it changed nothing
/// that was imported. It must never turn into different data without an error.
fn assert_flips_never_change_data(
    name: &str,
    positions: impl Iterator<Item = usize>,
    must_not_be_accepted: impl Fn(usize) -> bool,
) {
    let good = fixture(name);
    let original = canonical(&import_kdbx(&good, &password(), NOW).unwrap().vault);
    for position in positions {
        let mut bad = good.clone();
        bad[position] ^= 0x40;
        match import_kdbx(&bad, &password(), NOW) {
            Err(_) => {}
            Ok(imported) => {
                assert!(
                    !must_not_be_accepted(position),
                    "{name}: a flip at byte {position} was accepted"
                );
                assert_eq!(
                    canonical(&imported.vault),
                    original,
                    "{name}: a flip at byte {position} silently changed the data"
                );
            }
        }
    }
}

#[test]
fn damage_never_silently_changes_imported_data() {
    // KDBX 4 authenticates the whole file; try a spread of positions (each attempt derives a key).
    let v4_len = fixture("basic-v4.kdbx").len();
    assert_flips_never_change_data("basic-v4.kdbx", (0..v4_len).step_by(29), |_| false);

    // KDBX 3 with its header hash: every single byte.
    let v3_len = fixture("basic-v3.kdbx").len();
    assert_flips_never_change_data("basic-v3.kdbx", 0..v3_len, |_| false);
}

/// The data range of a KDBX 3 header field.
fn v3_field(file: &[u8], wanted: u8) -> std::ops::Range<usize> {
    let mut at = 12;
    loop {
        let id = file[at];
        let len = usize::from(u16::from_le_bytes([file[at + 1], file[at + 2]]));
        if id == wanted {
            return at + 3..at + 3 + len;
        }
        assert_ne!(id, 0, "field {wanted} not found");
        at += 3 + len;
    }
}

#[test]
fn kdbx3_header_damage_is_caught_by_the_header_hash() {
    let good = fixture("basic-v3.kdbx");
    let header_len = good
        .windows(4)
        .position(|w| w == [0x0D, 0x0A, 0x0D, 0x0A])
        .unwrap()
        + 4;

    // Every byte of the header, including the protected-stream key, which the encryption itself does not
    // protect: damage there would otherwise scramble every password without any error.
    for position in 0..header_len {
        let mut bad = good.clone();
        bad[position] ^= 0x01;
        assert!(
            import_kdbx(&bad, &password(), NOW).is_err(),
            "header byte {position} changed without notice"
        );
    }
    let mut bad = good.clone();
    let key = v3_field(&good, 8); // protected stream key
    bad[key.start + 5] ^= 0xFF;
    match import_kdbx(&bad, &password(), NOW) {
        Err(Error::Damaged(why)) => assert!(why.contains("checksum"), "{why}"),
        other => panic!("expected a checksum error, got {other:?}"),
    }
}

#[test]
fn kdbx3_without_a_header_hash_is_imported_but_flagged() {
    let plain = import("v3-without-header-hash.kdbx", &password());
    assert!(plain.report.header_unverified);
    assert!(
        plain.report.to_string().contains("no header checksum"),
        "{}",
        plain.report
    );
    assert_eq!(
        canonical(&plain.vault),
        canonical(&import("basic-v4.kdbx", &password()).vault)
    );
    assert!(
        !import("basic-v3.kdbx", &password())
            .report
            .header_unverified
    );
    assert!(
        !import("basic-v4.kdbx", &password())
            .report
            .header_unverified,
        "KDBX 4 authenticates its own header"
    );

    // This is the hazard the flag exists for: with no checksum, a damaged protected-stream key goes through
    // and every password reads as garbage. The import cannot know, so it must say so.
    let good = fixture("v3-without-header-hash.kdbx");
    let mut bad = good.clone();
    let key = v3_field(&good, 8);
    bad[key.start + 5] ^= 0xFF;
    let imported =
        import_kdbx(&bad, &password(), NOW).expect("nothing in the file can detect this");
    assert_ne!(
        canonical(&imported.vault),
        canonical(&plain.vault),
        "the passwords really are scrambled"
    );
    assert!(
        imported.report.header_unverified,
        "and the report warns that the header was never verified"
    );
}

/// Finds `needle` in `haystack` once and returns where it starts.
fn find(haystack: &[u8], needle: &[u8]) -> usize {
    let at: Vec<_> = haystack
        .windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(at.len(), 1, "expected the pattern exactly once");
    at[0]
}

#[test]
fn hostile_key_derivation_settings_are_refused_before_any_work() {
    // Rewrite the Argon2 memory setting in the header to 64 GiB. The header is not yet authenticated at
    // this point (that needs the derived key), so only the pre-check stands between this and an
    // out-of-memory crash.
    let mut file = fixture("basic-v4.kdbx");
    let start = find(&file, &[0x05, 0x01, 0, 0, 0, b'M', 0x08, 0, 0, 0]) + 10;
    file[start..start + 8].copy_from_slice(&(64u64 << 30).to_le_bytes());
    let started = std::time::Instant::now();
    assert!(matches!(
        import_kdbx(&file, &password(), NOW),
        Err(Error::TooExpensive(_))
    ));
    assert!(
        started.elapsed().as_millis() < 500,
        "must fail fast, not after trying"
    );

    // The same for KDBX 3's round count.
    let mut file = fixture("basic-v3.kdbx");
    let start = find(&file, &[6, 8, 0, 0x70, 0x17, 0, 0, 0, 0, 0, 0]) + 3; // 6000 rounds = 0x1770
    file[start..start + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(
        import_kdbx(&file, &password(), NOW),
        Err(Error::TooExpensive(_))
    ));
}

#[test]
fn oversized_input_is_refused() {
    let huge_keyfile = vec![0u8; 64 * 1024 * 1024 + 1];
    let key = KdbxKey {
        password: Some(PASSWORD),
        keyfile: Some(&huge_keyfile),
    };
    assert!(matches!(
        import_kdbx(&fixture("basic-v4.kdbx"), &key, NOW),
        Err(Error::TooLarge)
    ));
}

// Keeps the otherwise-unused import honest if the report type is ever reshaped.
const _: fn(&ImportReport) -> String = |r| r.to_string();
