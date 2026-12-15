//! Any payload must survive seal → open unchanged, and any single-byte change must be detected.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_core::{format, kdf::KdfParams, secret::MasterKey};

fuzz_target!(|data: &[u8]| {
    let key = MasterKey::from_bytes_for_testing([0x24; 32]);
    let kdf = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap();
    let file = format::seal(&key, &kdf, &[7; 32], data).unwrap();
    assert_eq!(&format::open(&key, &file).unwrap()[..], data);

    // Corrupt one byte chosen from the input itself.
    let index = data.iter().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(usize::from(*b))) % file.len();
    let mut bad = file;
    bad[index] ^= 0x01;
    assert!(format::open(&key, &bad).is_err());
});
