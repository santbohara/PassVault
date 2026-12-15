//! An unlocked vault together with the key material needed to save it.

use zeroize::Zeroizing;

use crate::{
    Error, Result,
    credentials::Credentials,
    format,
    kdf::{self, KdfParams, SALT_LEN},
    secret::MasterKey,
    vault::Vault,
};

/// A vault that has been unlocked (or newly created), plus its master key.
///
/// Keeping the master key means saving only costs a fast key-derivation step, not another Argon2 run.
/// Dropping the session wipes the key and the vault's secret fields.
#[derive(Debug)]
pub struct Session {
    vault: Vault,
    master: MasterKey,
    kdf: KdfParams,
    kdf_salt: [u8; SALT_LEN],
    saved_revision: Option<u64>,
}

/// An encrypted copy of a vault, ready to be written to disk.
#[derive(Debug)]
pub struct Sealed {
    /// The complete vault file.
    pub bytes: Vec<u8>,
    /// The vault revision this file captures. Pass it to [`Session::mark_saved`] once it is written.
    pub revision: u64,
}

impl Session {
    /// Starts a session for a brand-new vault. Runs the (slow) key derivation once.
    ///
    /// The vault counts as unsaved until the first successful save.
    ///
    /// # Errors
    /// [`Error::EmptyCredentials`], or an error from validation or the key derivation.
    pub fn create(vault: Vault, credentials: &Credentials, params: KdfParams) -> Result<Self> {
        credentials.require_non_empty()?;
        vault.validate()?;
        let mut kdf_salt = [0u8; SALT_LEN];
        getrandom::fill(&mut kdf_salt).map_err(|_| Error::Rng)?;
        let master = kdf::derive_master_key(&credentials.composite(), &kdf_salt, &params)?;
        Ok(Self {
            vault,
            master,
            kdf: params,
            kdf_salt,
            saved_revision: None,
        })
    }

    /// Opens a vault file. Runs the (slow) key derivation once.
    ///
    /// # Errors
    /// Header errors, [`Error::Authentication`] for a wrong password or key file or a damaged file, or
    /// a payload error if the decrypted data is not a valid vault.
    pub fn open(file: &[u8], credentials: &Credentials) -> Result<Self> {
        let unlocked = format::unlock_with_composite(&credentials.composite(), file)?;
        let vault = Vault::from_payload(&unlocked.plaintext)?;
        Ok(Self {
            saved_revision: Some(vault.revision()),
            vault,
            master: unlocked.master_key,
            kdf: unlocked.header.kdf,
            kdf_salt: unlocked.header.kdf_salt,
        })
    }

    /// The vault, for reading.
    #[must_use]
    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// The vault, for changing.
    pub fn vault_mut(&mut self) -> &mut Vault {
        &mut self.vault
    }

    /// The key-derivation cost this vault is protected with.
    #[must_use]
    pub fn kdf_params(&self) -> KdfParams {
        self.kdf
    }

    /// Whether there are changes that have not been saved.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved_revision != Some(self.vault.revision())
    }

    /// Encrypts the current vault. Uses a fresh nonce and salt each time, so calling it twice gives two
    /// different files that both open with the same credentials.
    ///
    /// # Errors
    /// Validation errors, [`Error::TooLarge`], or [`Error::Rng`].
    pub fn seal(&self) -> Result<Sealed> {
        let payload: Zeroizing<Vec<u8>> = self.vault.to_payload()?;
        let bytes = format::seal(&self.master, &self.kdf, &self.kdf_salt, &payload)?;
        Ok(Sealed {
            bytes,
            revision: self.vault.revision(),
        })
    }

    /// Records that the file made from `revision` was written to disk successfully. If the vault changed
    /// since then, it stays marked as unsaved.
    pub fn mark_saved(&mut self, revision: u64) {
        self.saved_revision = Some(revision);
    }

    /// Replaces the password and/or key file (and optionally the key-derivation cost).
    ///
    /// A new random Argon2 salt is drawn and the key derivation runs again, so the old credentials cannot
    /// open files saved from now on. The vault is marked as unsaved.
    ///
    /// # Errors
    /// [`Error::EmptyCredentials`], or an error from the key derivation.
    pub fn change_credentials(
        &mut self,
        credentials: &Credentials,
        params: KdfParams,
    ) -> Result<()> {
        credentials.require_non_empty()?;
        let mut kdf_salt = [0u8; SALT_LEN];
        getrandom::fill(&mut kdf_salt).map_err(|_| Error::Rng)?;
        let master = kdf::derive_master_key(&credentials.composite(), &kdf_salt, &params)?;
        self.master = master;
        self.kdf = params;
        self.kdf_salt = kdf_salt;
        self.vault.revision += 1;
        Ok(())
    }
}
