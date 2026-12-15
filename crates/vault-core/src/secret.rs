//! Types that hold key material. They are wiped on drop and never print their contents.

use core::fmt;

use zeroize::Zeroize;

/// Length of every symmetric key in the format, in bytes.
pub const KEY_LEN: usize = 32;

/// The 256-bit master key produced by the key derivation.
///
/// It is kept while a vault is unlocked so that saving does not need a second (slow) key derivation.
/// The bytes are zeroized when the value is dropped and are not exposed outside this crate.
pub struct MasterKey([u8; KEY_LEN]);

impl MasterKey {
    /// Wraps raw key bytes. Intended for the key-derivation code and for tests.
    #[must_use]
    pub(crate) fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Borrows the raw bytes for use by the cipher code in this crate.
    pub(crate) fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Builds a key from raw bytes. Only for fuzz targets and test code; real keys come from
    /// [`crate::kdf::derive_master_key`].
    #[doc(hidden)]
    #[must_use]
    pub fn from_bytes_for_testing(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }
}

impl Drop for MasterKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}
