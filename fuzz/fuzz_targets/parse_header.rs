//! Feeds arbitrary bytes to the header parser. It must never panic, and anything it accepts must
//! re-encode to exactly the bytes it was parsed from.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_core::format::{self, HEADER_LEN};

fuzz_target!(|data: &[u8]| {
    if let Ok((header, ciphertext)) = format::parse(data) {
        assert_eq!(header.encode()[..], data[..HEADER_LEN]);
        assert_eq!(ciphertext.len() as u64, header.payload_len);
    }
});
