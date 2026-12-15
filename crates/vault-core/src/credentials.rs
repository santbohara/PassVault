//! What a person supplies to unlock a vault: a password and, optionally, a key file.

use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    kdf::{self, KeyFileDigest},
    secret::KEY_LEN,
};

/// Size of a generated key file, in bytes.
pub const GENERATED_KEYFILE_LEN: usize = 32;

/// Normalises a typed password so that it is the same on every platform and keyboard.
///
/// Uses Unicode NFKC, then UTF-8. NFKC folds look-alike forms (a composed "é" versus "e" plus an
/// accent, full-width digits from an input method, the "ﬁ" ligature) to one spelling, so the same
/// password typed on macOS, Windows and Linux unlocks the same vault. Nothing else is changed: case,
/// spaces and punctuation are kept exactly.
#[must_use]
pub fn normalize_password(password: &str) -> Zeroizing<String> {
    // Reserve generously: NFKC can expand text, and growing the buffer would leave copies behind.
    let mut out = Zeroizing::new(String::with_capacity(
        password.len().saturating_mul(3).max(16),
    ));
    out.extend(password.nfkc());
    out
}

/// A password and an optional key file digest. Wiped when dropped.
pub struct Credentials {
    password: Zeroizing<Vec<u8>>,
    keyfile: Option<KeyFileDigest>,
}

impl core::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Credentials")
            .field("password", &"<redacted>")
            .field("keyfile", &self.keyfile.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Credentials {
    /// Builds credentials from typed text (normalised, see [`normalize_password`]) and the contents of
    /// the key file, if one is used.
    #[must_use]
    pub fn new(password: &str, keyfile: Option<&[u8]>) -> Self {
        let normalized = normalize_password(password);
        Self {
            password: Zeroizing::new(normalized.as_bytes().to_vec()),
            keyfile: keyfile.map(kdf::digest_keyfile),
        }
    }

    /// Builds credentials from typed text and an already computed key file digest (use this for big
    /// key files that are hashed while reading).
    #[must_use]
    pub fn with_keyfile_digest(password: &str, keyfile: Option<KeyFileDigest>) -> Self {
        let normalized = normalize_password(password);
        Self {
            password: Zeroizing::new(normalized.as_bytes().to_vec()),
            keyfile,
        }
    }

    /// Builds credentials from exact password bytes, with no normalisation. For tests and tools that need
    /// byte-for-byte control; people typing passwords should go through [`Credentials::new`].
    #[must_use]
    pub fn from_raw(password: &[u8], keyfile: Option<KeyFileDigest>) -> Self {
        Self {
            password: Zeroizing::new(password.to_vec()),
            keyfile,
        }
    }

    /// Whether there is neither a password nor a key file.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.password.is_empty() && self.keyfile.is_none()
    }

    /// Computes the composite key (see `docs/FORMAT.md`, section 3).
    pub(crate) fn composite(&self) -> Zeroizing<[u8; KEY_LEN]> {
        kdf::composite_key(&self.password, self.keyfile.as_ref())
    }

    /// Fails with [`Error::EmptyCredentials`] if there is nothing to derive a key from.
    pub(crate) fn require_non_empty(&self) -> Result<()> {
        if self.is_empty() {
            Err(Error::EmptyCredentials)
        } else {
            Ok(())
        }
    }
}

/// Generates the contents of a new key file: 32 random bytes from the operating system.
///
/// # Errors
/// [`Error::Rng`] if the system random generator fails.
pub fn generate_keyfile() -> Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(vec![0u8; GENERATED_KEYFILE_LEN]);
    getrandom::fill(&mut bytes).map_err(|_| Error::Rng)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_and_decomposed_accents_are_the_same_password() {
        let composed = "caf\u{00e9}"; // é as one character
        let decomposed = "cafe\u{0301}"; // e + combining accent
        assert_ne!(composed.as_bytes(), decomposed.as_bytes());
        assert_eq!(
            normalize_password(composed).as_bytes(),
            normalize_password(decomposed).as_bytes()
        );
        assert_eq!(
            Credentials::new(composed, None).composite()[..],
            Credentials::new(decomposed, None).composite()[..]
        );
    }

    #[test]
    fn compatibility_forms_fold() {
        // Full-width digits (typed with some input methods) and the "fi" ligature.
        assert_eq!(&*normalize_password("\u{ff11}\u{ff12}\u{ff13}"), "123");
        assert_eq!(&*normalize_password("\u{fb01}sh"), "fish");
    }

    #[test]
    fn normalisation_keeps_case_spaces_and_ascii() {
        let text = " Hello, World!  ~ 123 ";
        assert_eq!(&*normalize_password(text), text);
    }

    #[test]
    fn empty_credentials_are_detected() {
        assert!(Credentials::new("", None).is_empty());
        assert!(!Credentials::new("x", None).is_empty());
        assert!(!Credentials::new("", Some(b"key")).is_empty());
        assert!(Credentials::new("", None).require_non_empty().is_err());
    }

    #[test]
    fn debug_never_shows_secrets() {
        let text = format!("{:?}", Credentials::new("hunter2", Some(b"key")));
        assert!(!text.contains("hunter2"));
        assert!(text.contains("redacted"));
    }

    #[test]
    fn generated_keyfiles_are_random_and_32_bytes() {
        let a = generate_keyfile().unwrap();
        let b = generate_keyfile().unwrap();
        assert_eq!(a.len(), GENERATED_KEYFILE_LEN);
        assert_ne!(*a, *b);
    }
}
