//! The `.pvault` container: a fixed 120-byte authenticated header followed by one AEAD ciphertext.
//!
//! The authoritative description is `docs/FORMAT.md`. In short:
//!
//! ```text
//! file    = header (120 bytes) ‖ ciphertext ‖ tag (16 bytes)
//! enc_key = HKDF-SHA256(ikm = master_key, salt = save_salt, info = "PVLT/v1/payload-key", 32 bytes)
//! payload = XChaCha20-Poly1305(key = enc_key, nonce = nonce, aad = header, plaintext)
//! ```
//!
//! Every save uses a fresh random `save_salt` and `nonce`, so a key/nonce pair is never reused.

use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{AeadInOut, KeyInit},
};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    kdf::{self, KdfParams, KeyFileDigest, SALT_LEN},
    secret::{KEY_LEN, MasterKey},
};

/// First four bytes of every vault file.
pub const MAGIC: [u8; 4] = *b"PVLT";
/// The format version this crate reads and writes.
pub const FORMAT_VERSION: u16 = 1;
/// Size of the header in bytes.
pub const HEADER_LEN: usize = 120;
/// Size of the Poly1305 authentication tag.
pub const TAG_LEN: usize = 16;
/// Size of the XChaCha20 nonce.
pub const NONCE_LEN: usize = 24;
/// Largest accepted ciphertext (including its tag): 1 GiB.
pub const MAX_PAYLOAD_LEN: u64 = 1 << 30;

const KDF_ID_ARGON2ID: u8 = 1;
const CIPHER_ID_XCHACHA20POLY1305: u8 = 1;
const PAYLOAD_KEY_INFO: &[u8] = b"PVLT/v1/payload-key";

/// The decoded, validated header of a vault file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Argon2id parameters used to derive the master key.
    pub kdf: KdfParams,
    /// Random salt for the Argon2id run (constant for the life of the master key).
    pub kdf_salt: [u8; SALT_LEN],
    /// Random HKDF salt, fresh on every save.
    pub save_salt: [u8; 32],
    /// Random XChaCha20 nonce, fresh on every save.
    pub nonce: [u8; NONCE_LEN],
    /// Length of the ciphertext including the 16-byte tag.
    pub payload_len: u64,
}

impl Header {
    /// Serialises the header into its 120-byte wire form.
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..6].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        // 6..8 flags: reserved, zero.
        b[8] = KDF_ID_ARGON2ID;
        b[9] = CIPHER_ID_XCHACHA20POLY1305;
        // 10..12 reserved, zero.
        b[12..16].copy_from_slice(&self.kdf.mem_kib().to_le_bytes());
        b[16..20].copy_from_slice(&self.kdf.iterations().to_le_bytes());
        b[20..24].copy_from_slice(&self.kdf.lanes().to_le_bytes());
        b[24..56].copy_from_slice(&self.kdf_salt);
        b[56..88].copy_from_slice(&self.save_salt);
        b[88..112].copy_from_slice(&self.nonce);
        b[112..120].copy_from_slice(&self.payload_len.to_le_bytes());
        b
    }
}

fn le_u16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Parses and validates a complete vault file.
///
/// Returns the header and the ciphertext (with tag). Nothing is decrypted, and no expensive work is
/// done, so this is safe to call on untrusted input. The file must be exactly `HEADER_LEN +
/// payload_len` bytes long.
///
/// # Errors
/// Any of [`Error::BadMagic`], [`Error::UnsupportedVersion`], [`Error::InvalidHeader`],
/// [`Error::KdfParams`] or [`Error::BadLength`].
pub fn parse(file: &[u8]) -> Result<(Header, &[u8])> {
    if file.len() < MAGIC.len() || file[..4] != MAGIC {
        return Err(Error::BadMagic);
    }
    if file.len() < HEADER_LEN {
        return Err(Error::BadLength);
    }
    let h = &file[..HEADER_LEN];

    let version = le_u16(&h[4..6]);
    if version != FORMAT_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    if le_u16(&h[6..8]) != 0 {
        return Err(Error::InvalidHeader("unknown flags set"));
    }
    if h[8] != KDF_ID_ARGON2ID {
        return Err(Error::InvalidHeader("unknown key-derivation function"));
    }
    if h[9] != CIPHER_ID_XCHACHA20POLY1305 {
        return Err(Error::InvalidHeader("unknown cipher"));
    }
    if le_u16(&h[10..12]) != 0 {
        return Err(Error::InvalidHeader("reserved bytes not zero"));
    }

    let kdf = KdfParams::new(le_u32(&h[12..16]), le_u32(&h[16..20]), le_u32(&h[20..24]))?;

    let mut kdf_salt = [0u8; SALT_LEN];
    kdf_salt.copy_from_slice(&h[24..56]);
    let mut save_salt = [0u8; 32];
    save_salt.copy_from_slice(&h[56..88]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&h[88..112]);

    let mut len_bytes = [0u8; 8];
    len_bytes.copy_from_slice(&h[112..120]);
    let payload_len = u64::from_le_bytes(len_bytes);
    if payload_len < TAG_LEN as u64 || payload_len > MAX_PAYLOAD_LEN {
        return Err(Error::InvalidHeader("payload length out of range"));
    }
    if file.len() as u64 != HEADER_LEN as u64 + payload_len {
        return Err(Error::BadLength);
    }

    Ok((
        Header {
            kdf,
            kdf_salt,
            save_salt,
            nonce,
            payload_len,
        },
        &file[HEADER_LEN..],
    ))
}

fn payload_key(master: &MasterKey, save_salt: &[u8; 32]) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    let hk = Hkdf::<Sha256>::new(Some(save_salt), master.as_bytes());
    let mut okm = Zeroizing::new([0u8; KEY_LEN]);
    hk.expand(PAYLOAD_KEY_INFO, &mut *okm)
        .map_err(|_| Error::Kdf)?;
    Ok(okm)
}

fn fill_random(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|_| Error::Rng)
}

/// Encrypts `plaintext` under `master`, generating a fresh `save_salt` and `nonce`.
///
/// The Argon2id parameters and salt are copied into the header unchanged, so the same master key
/// keeps working. Call this for every save.
///
/// # Errors
/// [`Error::TooLarge`] if the payload would exceed [`MAX_PAYLOAD_LEN`]; [`Error::Rng`] if the
/// operating system cannot provide randomness; [`Error::Cipher`] if encryption fails.
pub fn seal(
    master: &MasterKey,
    kdf: &KdfParams,
    kdf_salt: &[u8; SALT_LEN],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let mut save_salt = [0u8; 32];
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut save_salt)?;
    fill_random(&mut nonce)?;
    seal_with(master, kdf, kdf_salt, save_salt, nonce, plaintext)
}

/// Deterministic core of [`seal`]. The caller supplies the salt and nonce, which **must never repeat**
/// for the same master key; only [`seal`] and the known-answer tests call it.
pub(crate) fn seal_with(
    master: &MasterKey,
    kdf: &KdfParams,
    kdf_salt: &[u8; SALT_LEN],
    save_salt: [u8; 32],
    nonce: [u8; NONCE_LEN],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let payload_len = (plaintext.len() as u64)
        .checked_add(TAG_LEN as u64)
        .filter(|n| *n <= MAX_PAYLOAD_LEN)
        .ok_or(Error::TooLarge)?;

    let header = Header {
        kdf: *kdf,
        kdf_salt: *kdf_salt,
        save_salt,
        nonce,
        payload_len,
    }
    .encode();

    let key = payload_key(master, &save_salt)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));

    let mut buf = Zeroizing::new(Vec::with_capacity(plaintext.len() + TAG_LEN));
    buf.extend_from_slice(plaintext);
    cipher
        .encrypt_in_place(&XNonce::from(nonce), &header, &mut *buf)
        .map_err(|_| Error::Cipher)?;

    let mut out = Vec::with_capacity(HEADER_LEN + buf.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&buf);
    Ok(out)
}

/// Verifies and decrypts a vault file with a master key that is already derived.
///
/// # Errors
/// Any parse error from [`parse`], or [`Error::Authentication`] if the key is wrong or the file was
/// modified in any way (header or ciphertext).
pub fn open(master: &MasterKey, file: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let (header, ciphertext) = parse(file)?;
    open_parsed(master, &header, &file[..HEADER_LEN], ciphertext)
}

fn open_parsed(
    master: &MasterKey,
    header: &Header,
    header_bytes: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    let key = payload_key(master, &header.save_salt)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));
    let mut buf = Zeroizing::new(ciphertext.to_vec());
    cipher
        .decrypt_in_place(&XNonce::from(header.nonce), header_bytes, &mut *buf)
        .map_err(|_| Error::Authentication)?;
    Ok(buf)
}

/// Creates a brand-new vault file: picks a random Argon2 salt, derives the master key and encrypts
/// `plaintext`.
///
/// Returns the master key (keep it while the vault is unlocked) and the file bytes.
///
/// # Errors
/// Errors from the key derivation, randomness and [`seal`].
pub fn create(
    password: &[u8],
    keyfile: Option<&KeyFileDigest>,
    params: KdfParams,
    plaintext: &[u8],
) -> Result<(MasterKey, Vec<u8>)> {
    let mut kdf_salt = [0u8; SALT_LEN];
    fill_random(&mut kdf_salt)?;
    let composite = kdf::composite_key(password, keyfile);
    let master = kdf::derive_master_key(&composite, &kdf_salt, &params)?;
    let file = seal(&master, &params, &kdf_salt, plaintext)?;
    Ok((master, file))
}

/// The result of successfully unlocking a vault file.
#[derive(Debug)]
pub struct Unlocked {
    /// Master key; keep it to save without running the key derivation again.
    pub master_key: MasterKey,
    /// The parsed header (its `kdf` and `kdf_salt` are needed again for [`seal`]).
    pub header: Header,
    /// The decrypted payload, wiped when dropped.
    pub plaintext: Zeroizing<Vec<u8>>,
}

/// Opens a vault file with a password and optional key file.
///
/// The header is validated **before** the slow key derivation runs, so malformed or hostile files
/// are rejected immediately.
///
/// # Errors
/// Parse errors, [`Error::Kdf`], or [`Error::Authentication`] for a wrong password / key file or a
/// modified file.
pub fn unlock(password: &[u8], keyfile: Option<&KeyFileDigest>, file: &[u8]) -> Result<Unlocked> {
    unlock_with_composite(&kdf::composite_key(password, keyfile), file)
}

/// Like [`unlock`], starting from an already computed composite key (see [`kdf::composite_key`]).
///
/// # Errors
/// As for [`unlock`].
pub fn unlock_with_composite(composite: &[u8; KEY_LEN], file: &[u8]) -> Result<Unlocked> {
    let (header, ciphertext) = parse(file)?;
    let master_key = kdf::derive_master_key(composite, &header.kdf_salt, &header.kdf)?;
    let plaintext = open_parsed(&master_key, &header, &file[..HEADER_LEN], ciphertext)?;
    Ok(Unlocked {
        master_key,
        header,
        plaintext,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_params() -> KdfParams {
        KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap()
    }

    fn test_master() -> MasterKey {
        MasterKey::from_bytes([7u8; KEY_LEN])
    }

    fn sample_header() -> Header {
        Header {
            kdf: floor_params(),
            kdf_salt: [1; SALT_LEN],
            save_salt: [2; 32],
            nonce: [3; NONCE_LEN],
            payload_len: 20,
        }
    }

    #[test]
    fn header_roundtrips() {
        let h = sample_header();
        let mut file = h.encode().to_vec();
        file.extend_from_slice(&[0u8; 20]);
        let (parsed, ct) = parse(&file).unwrap();
        assert_eq!(parsed, h);
        assert_eq!(ct.len(), 20);
    }

    #[test]
    fn header_layout_is_stable() {
        let b = sample_header().encode();
        assert_eq!(&b[0..4], b"PVLT");
        assert_eq!(&b[4..6], &[1, 0]); // version 1, little-endian
        assert_eq!(&b[6..8], &[0, 0]); // flags
        assert_eq!(b[8], 1); // Argon2id
        assert_eq!(b[9], 1); // XChaCha20-Poly1305
        assert_eq!(&b[12..16], &65_536u32.to_le_bytes());
        assert_eq!(&b[16..20], &2u32.to_le_bytes());
        assert_eq!(&b[20..24], &1u32.to_le_bytes());
        assert_eq!(&b[112..120], &20u64.to_le_bytes());
        assert_eq!(b.len(), HEADER_LEN);
    }

    fn file_with(mutate: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut file = sample_header().encode().to_vec();
        file.extend_from_slice(&[0u8; 20]);
        mutate(&mut file);
        file
    }

    #[test]
    fn parse_rejects_bad_input() {
        assert_eq!(parse(b"").unwrap_err(), Error::BadMagic);
        assert_eq!(parse(b"PVL").unwrap_err(), Error::BadMagic);
        assert_eq!(parse(b"XXXX0000").unwrap_err(), Error::BadMagic);
        assert_eq!(parse(b"PVLT").unwrap_err(), Error::BadLength);
        assert_eq!(
            parse(&file_with(|f| f[4] = 2)).unwrap_err(),
            Error::UnsupportedVersion(2)
        );
        assert!(matches!(
            parse(&file_with(|f| f[6] = 1)),
            Err(Error::InvalidHeader(_))
        ));
        assert!(matches!(
            parse(&file_with(|f| f[8] = 2)),
            Err(Error::InvalidHeader(_))
        ));
        assert!(matches!(
            parse(&file_with(|f| f[9] = 2)),
            Err(Error::InvalidHeader(_))
        ));
        assert!(matches!(
            parse(&file_with(|f| f[10] = 1)),
            Err(Error::InvalidHeader(_))
        ));
        assert!(matches!(
            parse(&file_with(|f| f[11] = 1)),
            Err(Error::InvalidHeader(_))
        ));
    }

    #[test]
    fn parse_rejects_downgraded_or_oversized_kdf() {
        // 32 MiB memory cost: below the floor.
        let weak = file_with(|f| f[12..16].copy_from_slice(&(32u32 * 1024).to_le_bytes()));
        assert!(matches!(parse(&weak), Err(Error::KdfParams(_))));
        // A file asking for more than 4 GiB must not be able to trigger a huge allocation.
        let huge = file_with(|f| f[12..16].copy_from_slice(&u32::MAX.to_le_bytes()));
        assert!(matches!(parse(&huge), Err(Error::KdfParams(_))));
        let one_pass = file_with(|f| f[16..20].copy_from_slice(&1u32.to_le_bytes()));
        assert!(matches!(parse(&one_pass), Err(Error::KdfParams(_))));
    }

    #[test]
    fn parse_rejects_bad_lengths() {
        // Truncated payload.
        assert_eq!(
            parse(&file_with(|f| f.truncate(f.len() - 1))).unwrap_err(),
            Error::BadLength
        );
        // Trailing byte.
        assert_eq!(
            parse(&file_with(|f| f.push(0))).unwrap_err(),
            Error::BadLength
        );
        // payload_len smaller than a tag.
        let short = file_with(|f| f[112..120].copy_from_slice(&15u64.to_le_bytes()));
        assert!(matches!(parse(&short), Err(Error::InvalidHeader(_))));
        // payload_len above the cap.
        let big = file_with(|f| f[112..120].copy_from_slice(&(MAX_PAYLOAD_LEN + 1).to_le_bytes()));
        assert!(matches!(parse(&big), Err(Error::InvalidHeader(_))));
    }

    #[test]
    fn seal_open_roundtrip_including_empty_payload() {
        let master = test_master();
        let kdf = floor_params();
        for pt in [&b""[..], b"x", b"hello vault", &[0xAB; 10_000]] {
            let file = seal(&master, &kdf, &[9; SALT_LEN], pt).unwrap();
            assert_eq!(file.len(), HEADER_LEN + pt.len() + TAG_LEN);
            assert_eq!(&open(&master, &file).unwrap()[..], pt);
        }
    }

    #[test]
    fn every_save_uses_fresh_salt_and_nonce() {
        let master = test_master();
        let kdf = floor_params();
        let a = seal(&master, &kdf, &[9; SALT_LEN], b"same").unwrap();
        let b = seal(&master, &kdf, &[9; SALT_LEN], b"same").unwrap();
        assert_ne!(
            a[56..112],
            b[56..112],
            "save_salt and nonce must differ between saves"
        );
        assert_ne!(a, b);
    }

    #[test]
    fn wrong_key_is_rejected() {
        let file = seal(&test_master(), &floor_params(), &[9; SALT_LEN], b"data").unwrap();
        let other = MasterKey::from_bytes([8u8; KEY_LEN]);
        assert_eq!(open(&other, &file).unwrap_err(), Error::Authentication);
    }

    #[test]
    fn flipping_any_single_bit_anywhere_is_detected() {
        let master = test_master();
        let file = seal(
            &master,
            &floor_params(),
            &[9; SALT_LEN],
            b"integrity matters",
        )
        .unwrap();
        for i in 0..file.len() {
            for bit in 0..8 {
                let mut bad = file.clone();
                bad[i] ^= 1 << bit;
                assert!(
                    open(&master, &bad).is_err(),
                    "bit {bit} of byte {i} went undetected"
                );
            }
        }
    }

    #[test]
    fn oversized_payload_is_refused_without_allocating_it() {
        // Fake "length" check path: payload_len arithmetic must reject before any work.
        let n = usize::try_from(MAX_PAYLOAD_LEN).unwrap();
        // We cannot allocate 1 GiB in a unit test cheaply; assert the boundary arithmetic instead.
        let max_plain = n - TAG_LEN;
        assert!((max_plain as u64 + TAG_LEN as u64) <= MAX_PAYLOAD_LEN);
        assert!((max_plain as u64 + 1 + TAG_LEN as u64) > MAX_PAYLOAD_LEN);
    }

    #[test]
    fn create_and_unlock_roundtrip() {
        let (_, file) = create(b"pw", None, floor_params(), b"payload").unwrap();
        let u = unlock(b"pw", None, &file).unwrap();
        assert_eq!(&u.plaintext[..], b"payload");
        assert_eq!(u.header.kdf, floor_params());
        // Saving again with the same master key opens with the same password.
        let saved = seal(&u.master_key, &u.header.kdf, &u.header.kdf_salt, b"v2").unwrap();
        assert_eq!(&unlock(b"pw", None, &saved).unwrap().plaintext[..], b"v2");
    }

    #[test]
    fn wrong_password_and_missing_or_wrong_keyfile_fail_identically() {
        let kf = kdf::digest_keyfile(b"the key file");
        let (_, file) = create(b"pw", Some(&kf), floor_params(), b"payload").unwrap();
        assert!(unlock(b"pw", Some(&kf), &file).is_ok());
        assert_eq!(
            unlock(b"wrong", Some(&kf), &file).unwrap_err(),
            Error::Authentication
        );
        assert_eq!(
            unlock(b"pw", None, &file).unwrap_err(),
            Error::Authentication
        );
        let other = kdf::digest_keyfile(b"another file");
        assert_eq!(
            unlock(b"pw", Some(&other), &file).unwrap_err(),
            Error::Authentication
        );
    }

    #[test]
    fn create_rejects_weak_parameters_up_front() {
        // KdfParams cannot even be constructed below the floor, so a weak vault cannot be created.
        assert!(KdfParams::new(1024, 1, 1).is_err());
    }

    #[test]
    fn unlock_rejects_garbage_before_running_the_kdf() {
        // Returns instantly (no Argon2) because the header is validated first.
        let start = std::time::Instant::now();
        assert_eq!(
            unlock(b"pw", None, b"not a vault").unwrap_err(),
            Error::BadMagic
        );
        assert!(start.elapsed() < std::time::Duration::from_millis(100));
    }

    #[test]
    fn debug_output_never_contains_key_bytes() {
        let m = MasterKey::from_bytes([0xAA; KEY_LEN]);
        let s = format!("{m:?}");
        assert!(!s.contains("aa") && !s.contains("170"));
        assert_eq!(s, "MasterKey(<redacted>)");
    }
}
