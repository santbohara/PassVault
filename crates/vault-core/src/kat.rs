//! Known-answer tests against vectors produced by the independent Python reference implementation
//! (`tools/gen_vectors.py`). If this passes, the Rust code implements `docs/FORMAT.md` exactly as an
//! implementation built on libsodium and the reference Argon2 C library does.

use std::collections::HashMap;

use crate::{
    format::{self, HEADER_LEN, NONCE_LEN},
    kdf::{self, KdfParams, SALT_LEN},
};

const VECTORS: &str = include_str!("../tests/vectors/v1.txt");

fn vectors() -> HashMap<&'static str, Vec<u8>> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let (name, hex) = l.split_once(" = ").expect("vector line is `name = hex`");
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("valid hex"))
                .collect();
            (name, bytes)
        })
        .collect()
}

fn arr<const N: usize>(v: &[u8]) -> [u8; N] {
    v.try_into().expect("vector has the expected length")
}

fn check(name: &str, with_keyfile: bool) {
    let v = vectors();
    let params = KdfParams::new(64 * 1024, 2, 1).unwrap();
    let kdf_salt: [u8; SALT_LEN] = arr(&v["kdf_salt"]);
    let save_salt: [u8; 32] = arr(&v["save_salt"]);
    let nonce: [u8; NONCE_LEN] = arr(&v["nonce"]);

    let digest = kdf::digest_keyfile(&v["keyfile"]);
    let composite = kdf::composite_key(&v["password"], with_keyfile.then_some(&digest));
    assert_eq!(
        &composite[..],
        &v[format!("composite_{name}").as_str()][..],
        "composite key"
    );

    let master = kdf::derive_master_key(&composite, &kdf_salt, &params).unwrap();
    assert_eq!(
        &master.as_bytes()[..],
        &v[format!("master_{name}").as_str()][..],
        "Argon2id master key"
    );

    let expected_file = &v[format!("file_{name}").as_str()];
    let file = format::seal_with(
        &master,
        &params,
        &kdf_salt,
        save_salt,
        nonce,
        &v["plaintext"],
    )
    .unwrap();
    assert_eq!(&file, expected_file, "sealed file bytes");

    // And the real decrypt path accepts the reference implementation's file.
    let kf = with_keyfile.then_some(&digest);
    let unlocked = format::unlock(&v["password"], kf, expected_file).unwrap();
    assert_eq!(&unlocked.plaintext[..], &v["plaintext"][..]);
    assert_eq!(unlocked.header.save_salt, save_salt);
    assert_eq!(unlocked.header.nonce, nonce);
    assert_eq!(
        expected_file.len(),
        HEADER_LEN + v["plaintext"].len() + format::TAG_LEN
    );
}

#[test]
fn keyfile_digest_matches_reference() {
    let v = vectors();
    let d = kdf::digest_keyfile(&v["keyfile"]);
    assert_eq!(&d.as_bytes()[..], &v["keyfile_digest"][..]);
}

#[test]
fn password_only_vector() {
    check("nokf", false);
}

#[test]
fn password_plus_keyfile_vector() {
    check("kf", true);
}
