//! Builds a KeePass database from arbitrary bytes (odd names, hostile one-time-password fields, huge
//! values, deep nesting, long histories, a recycle bin) and converts it. The conversion must always
//! produce a valid vault, and its report must add up.
#![no_main]

use chrono::DateTime;
use keepass::{Database, db::{GroupId, Value, fields}};
use libfuzzer_sys::fuzz_target;

/// Hands out bytes from the input, then zeros.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn next(&mut self) -> u8 {
        match self.0.split_first() {
            Some((&b, rest)) => {
                self.0 = rest;
                b
            }
            None => 0,
        }
    }

    fn number(&mut self) -> i64 {
        (0..8).fold(0i64, |n, _| (n << 8) | i64::from(self.next()))
    }

    /// Mostly short ordinary text, sometimes one of the values that tend to break parsers.
    fn text(&mut self) -> String {
        const CURIOUS: [&str; 14] = [
            "",
            " ",
            "\u{0}",
            "\u{301}e",
            "otpauth://totp/x:y?secret=JBSWY3DPEHPK3PXP&digits=8&period=45&algorithm=SHA512",
            "otpauth://totp/x?secret=",
            "otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1",
            "JBSWY3DPEHPK3PXP",
            "HMAC-SHA-256",
            "HMAC-SHA-9",
            "8",
            "-1",
            "99999999999999999999",
            "a;b,c;;A",
        ];
        match self.next() % 8 {
            0 => CURIOUS[usize::from(self.next()) % CURIOUS.len()].to_owned(),
            1 => "x".repeat(usize::from(self.next()) * 300), // up to ~76 KB: past several limits
            _ => {
                let len = usize::from(self.next() % 24);
                (0..len).map(|_| char::from(32 + self.next() % 95)).collect()
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data);
    let mut database = Database::new();
    let root = database.root().id();
    let mut groups = vec![root];

    // Groups: nested at random, or in one long chain to pass the depth limit.
    for _ in 0..b.next() % 80 {
        let parent = if b.next() & 1 == 0 { groups[usize::from(b.next()) % groups.len()] } else { *groups.last().unwrap() };
        let name = b.text();
        let id = {
            let mut parent = database.group_mut(parent).unwrap();
            let mut group = parent.add_group();
            group.name = name;
            group.id()
        };
        groups.push(id);
    }

    // A recycle bin, sometimes.
    if b.next() & 1 == 0 {
        let bin: GroupId = groups[usize::from(b.next()) % groups.len()];
        if bin != root {
            database.meta.recyclebin_uuid = Some(bin.uuid());
        }
    }

    // Entries.
    let standard = [fields::TITLE, fields::USERNAME, fields::PASSWORD, fields::URL, fields::NOTES, fields::OTP];
    let tray = ["TimeOtp-Secret-Base32", "TimeOtp-Length", "TimeOtp-Period", "TimeOtp-Algorithm"];
    for _ in 0..b.next() % 40 {
        let parent = groups[usize::from(b.next()) % groups.len()];
        let mut parent = database.group_mut(parent).unwrap();
        let mut entry = parent.add_entry();
        for key in standard.iter().chain(&tray) {
            match b.next() % 3 {
                0 => {}
                1 => entry.set_unprotected(*key, b.text()),
                _ => entry.set_protected(*key, b.text()),
            }
        }
        for _ in 0..b.next() % 6 {
            let (key, value) = (b.text(), b.text());
            entry.set_unprotected(key, value);
        }
        for _ in 0..b.next() % 8 {
            let tag = b.text();
            entry.tags.push(tag);
        }
        entry.times.creation = DateTime::from_timestamp(b.number(), 0).map(|t| t.naive_utc());
        entry.times.last_modification = DateTime::from_timestamp(b.number(), 0).map(|t| t.naive_utc());
        entry.times.location_changed = DateTime::from_timestamp(b.number(), 0).map(|t| t.naive_utc());
        entry.times.expires = Some(b.next() & 1 == 0);
        if let Some(t) = DateTime::from_timestamp(b.number(), 0) {
            entry.times.expiry = t.naive_utc();
        }
        for i in 0..b.next() % 130 {
            let password = format!("p{i}-{}", b.next());
            entry.edit_tracking(|e| e.set_unprotected(fields::PASSWORD, password));
        }
        for _ in 0..b.next() % 4 {
            let name = b.text();
            let bytes = vec![b.next(); usize::from(b.next()) * 8];
            entry.add_attachment(name, Value::Unprotected(bytes));
        }
    }

    let imported = vault_import::convert_for_fuzzing(&database, 1_700_000_000).expect("any content converts");
    let (vault, report) = (&imported.vault, &imported.report);
    vault.validate().expect("the result is valid");
    assert_eq!(report.entries, vault.entries().len());
    assert_eq!(report.groups + 1, vault.groups().len(), "every group but the root is counted");
    assert_eq!(report.deleted_entries, vault.entries().iter().filter(|e| e.is_deleted()).count());
    assert_eq!(report.deleted_groups, vault.groups().iter().filter(|g| g.deleted_at.is_some()).count());
    assert!(report.entries + report.skipped.len() >= database.iter_all_entries().count().min(1));
    vault.to_payload().expect("the result can be stored");
});
