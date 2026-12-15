//! Key derivation: password (+ optional key file) → composite key → Argon2id → master key.
//!
//! See `docs/FORMAT.md`, section "Key schedule".

use argon2::{Algorithm, Argon2, Block, Params, Version};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    secret::{KEY_LEN, MasterKey},
};

/// Length of the random Argon2 salt stored in the file header.
pub const SALT_LEN: usize = 32;

const COMPOSITE_DOMAIN: &[u8] = b"PVLT/v1/composite";
const KEYFILE_DOMAIN: &[u8] = b"PVLT/v1/keyfile";

/// Argon2id cost parameters.
///
/// Values are validated against hard floors and ceilings both when a vault is created and when one is
/// opened, so a tampered file cannot downgrade the key derivation or ask for unbounded memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    mem_kib: u32,
    iterations: u32,
    lanes: u32,
}

impl KdfParams {
    /// Smallest accepted memory cost: 64 MiB.
    pub const MIN_MEM_KIB: u32 = 64 * 1024;
    /// Largest accepted memory cost: 4 GiB.
    pub const MAX_MEM_KIB: u32 = 4 * 1024 * 1024;
    /// Smallest accepted number of passes.
    pub const MIN_ITERATIONS: u32 = 2;
    /// Largest accepted number of passes.
    pub const MAX_ITERATIONS: u32 = 64;
    /// Smallest accepted parallelism.
    pub const MIN_LANES: u32 = 1;
    /// Largest accepted parallelism.
    pub const MAX_LANES: u32 = 16;

    /// 128 MiB, 3 passes, 4 lanes: roughly half a second on a modern laptop.
    pub const BALANCED: Self = Self {
        mem_kib: 128 * 1024,
        iterations: 3,
        lanes: 4,
    };
    /// 256 MiB, 3 passes, 4 lanes: roughly one second. The default.
    pub const STRONG: Self = Self {
        mem_kib: 256 * 1024,
        iterations: 3,
        lanes: 4,
    };
    /// 1 GiB, 4 passes, 4 lanes: several seconds; for people who want maximum resistance.
    pub const PARANOID: Self = Self {
        mem_kib: 1024 * 1024,
        iterations: 4,
        lanes: 4,
    };

    /// Validates and builds a parameter set.
    ///
    /// # Errors
    /// [`Error::KdfParams`] if any value is outside the accepted range.
    pub fn new(mem_kib: u32, iterations: u32, lanes: u32) -> Result<Self> {
        if mem_kib < Self::MIN_MEM_KIB {
            return Err(Error::KdfParams("memory cost below 64 MiB"));
        }
        if mem_kib > Self::MAX_MEM_KIB {
            return Err(Error::KdfParams("memory cost above 4 GiB"));
        }
        if iterations < Self::MIN_ITERATIONS {
            return Err(Error::KdfParams("fewer than 2 passes"));
        }
        if iterations > Self::MAX_ITERATIONS {
            return Err(Error::KdfParams("more than 64 passes"));
        }
        if lanes < Self::MIN_LANES {
            return Err(Error::KdfParams("fewer than 1 lane"));
        }
        if lanes > Self::MAX_LANES {
            return Err(Error::KdfParams("more than 16 lanes"));
        }
        Ok(Self {
            mem_kib,
            iterations,
            lanes,
        })
    }

    /// Memory cost in KiB.
    #[must_use]
    pub const fn mem_kib(&self) -> u32 {
        self.mem_kib
    }

    /// Number of passes over memory.
    #[must_use]
    pub const fn iterations(&self) -> u32 {
        self.iterations
    }

    /// Degree of parallelism.
    #[must_use]
    pub const fn lanes(&self) -> u32 {
        self.lanes
    }
}

impl Default for KdfParams {
    fn default() -> Self {
        Self::STRONG
    }
}

/// SHA-256 digest of a key file, with domain separation. Wiped on drop.
///
/// Key files can be large, so the digest is computed incrementally with [`KeyFileHasher`].
pub struct KeyFileDigest([u8; KEY_LEN]);

impl KeyFileDigest {
    /// Raw digest bytes, for the known-answer tests.
    #[cfg(test)]
    pub(crate) fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl core::fmt::Debug for KeyFileDigest {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("KeyFileDigest(<redacted>)")
    }
}

impl Drop for KeyFileDigest {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

/// Incremental hasher that turns the bytes of a key file into a [`KeyFileDigest`].
#[derive(Debug, Clone)]
pub struct KeyFileHasher(Sha256);

impl Default for KeyFileHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyFileHasher {
    /// Starts a new digest.
    #[must_use]
    pub fn new() -> Self {
        let mut h = Sha256::new();
        h.update(KEYFILE_DOMAIN);
        Self(h)
    }

    /// Feeds more key-file bytes.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Finishes the digest.
    #[must_use]
    pub fn finish(self) -> KeyFileDigest {
        let out = self.0.finalize();
        let mut d = [0u8; KEY_LEN];
        d.copy_from_slice(&out);
        KeyFileDigest(d)
    }
}

/// Convenience wrapper: digest of a key file that is already in memory.
#[must_use]
pub fn digest_keyfile(bytes: &[u8]) -> KeyFileDigest {
    let mut h = KeyFileHasher::new();
    h.update(bytes);
    h.finish()
}

/// Combines the master password and the optional key file into one 32-byte input for Argon2id.
///
/// `SHA-256( "PVLT/v1/composite" ‖ u64le(len(password)) ‖ password ‖ flag ‖ [keyfile_digest] )`
/// where `flag` is `0x00` without a key file and `0x01` with one.
#[must_use]
pub fn composite_key(password: &[u8], keyfile: Option<&KeyFileDigest>) -> Zeroizing<[u8; KEY_LEN]> {
    let mut h = Sha256::new();
    h.update(COMPOSITE_DOMAIN);
    h.update((password.len() as u64).to_le_bytes());
    h.update(password);
    match keyfile {
        Some(k) => {
            h.update([1u8]);
            h.update(k.0);
        }
        None => h.update([0u8]),
    }
    let out = h.finalize();
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(&out);
    key
}

/// Runs Argon2id (version 1.3) over the composite key and returns the master key.
///
/// The Argon2 working memory is allocated here, with a fallible allocation, and wiped before it is
/// freed. Allocation failure (for example, a file asking for far more memory than the machine has)
/// returns [`Error::Kdf`] instead of aborting.
///
/// # Errors
/// [`Error::Kdf`] if the memory cannot be allocated or Argon2 rejects its inputs.
pub fn derive_master_key(
    composite: &[u8; KEY_LEN],
    salt: &[u8; SALT_LEN],
    params: &KdfParams,
) -> Result<MasterKey> {
    let argon_params = Params::new(
        params.mem_kib,
        params.iterations,
        params.lanes,
        Some(KEY_LEN),
    )
    .map_err(|_| Error::Kdf)?;
    let blocks_len = argon_params.block_count();
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);

    let mut memory: Vec<Block> = Vec::new();
    memory
        .try_reserve_exact(blocks_len)
        .map_err(|_| Error::Kdf)?;
    memory.resize(blocks_len, Block::new());
    let mut memory = Zeroizing::new(memory);

    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into_with_memory(composite, salt, &mut *out, memory.as_mut_slice())
        .map_err(|_| Error::Kdf)?;
    Ok(MasterKey::from_bytes(*out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_enforce_floors_and_ceilings() {
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB, 2, 1).is_ok());
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB - 1, 2, 1).is_err());
        assert!(KdfParams::new(KdfParams::MAX_MEM_KIB, 2, 1).is_ok());
        assert!(KdfParams::new(KdfParams::MAX_MEM_KIB + 1, 2, 1).is_err());
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB, 1, 1).is_err());
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB, 65, 1).is_err());
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB, 2, 0).is_err());
        assert!(KdfParams::new(KdfParams::MIN_MEM_KIB, 2, 17).is_err());
    }

    #[test]
    fn presets_are_valid() {
        for p in [KdfParams::BALANCED, KdfParams::STRONG, KdfParams::PARANOID] {
            assert_eq!(
                KdfParams::new(p.mem_kib(), p.iterations(), p.lanes()),
                Ok(p)
            );
        }
        assert_eq!(KdfParams::default(), KdfParams::STRONG);
    }

    #[test]
    fn composite_changes_with_password_and_keyfile() {
        let kf = digest_keyfile(b"key file");
        let a = composite_key(b"pw", None);
        let b = composite_key(b"pw2", None);
        let c = composite_key(b"pw", Some(&kf));
        assert_ne!(*a, *b);
        assert_ne!(*a, *c);
        assert_eq!(*a, *composite_key(b"pw", None));
    }

    #[test]
    fn composite_is_unambiguous_across_password_and_keyfile_boundary() {
        // Without the length prefix and flag, "pw" + keyfile digest could collide with a longer password.
        let kf = digest_keyfile(b"k");
        let mut crafted = b"pw".to_vec();
        crafted.push(1);
        crafted.extend_from_slice(&kf.0);
        assert_ne!(
            *composite_key(&crafted, None),
            *composite_key(b"pw", Some(&kf))
        );
    }

    #[test]
    fn keyfile_hasher_matches_one_shot() {
        let mut h = KeyFileHasher::new();
        h.update(b"ab");
        h.update(b"cd");
        assert_eq!(h.finish().0, digest_keyfile(b"abcd").0);
    }

    #[test]
    fn secrets_do_not_debug_print() {
        assert_eq!(
            format!("{:?}", digest_keyfile(b"x")),
            "KeyFileDigest(<redacted>)"
        );
    }
}
