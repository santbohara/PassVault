//! Feeds arbitrary bytes to the KeePass importer, seeded with real files from `fuzz/seeds/kdbx_import`.
//! Whatever the bytes are, the result must be a clean error or a valid vault, reached without a panic and
//! without running the key derivation for hostile settings.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_import::{KdbxKey, import_kdbx};

fuzz_target!(|data: &[u8]| {
    let key = KdbxKey { password: Some("fixture-password"), keyfile: None };
    if let Ok(imported) = import_kdbx(data, &key, 1_700_000_000) {
        imported.vault.validate().expect("an import is always a valid vault");
    }
});
