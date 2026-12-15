//! Feeds arbitrary bytes to `open` with a fixed key (no Argon2, so it runs fast). Random input must
//! be rejected cleanly: never a panic, and never a successful decryption.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_core::{format, secret::MasterKey};

fuzz_target!(|data: &[u8]| {
    let key = MasterKey::from_bytes_for_testing([0x42; 32]);
    if let Ok(plain) = format::open(&key, data) {
        // Only a file produced with this exact key can authenticate. If the fuzzer ever finds one
        // that is not self-consistent, that is a bug worth knowing about.
        let (header, _) = format::parse(data).expect("open succeeded, so parse must too");
        let again = format::seal(&key, &header.kdf, &header.kdf_salt, &plain).expect("re-seal");
        assert_eq!(&format::open(&key, &again).expect("re-open")[..], &plain[..]);
    }
});
