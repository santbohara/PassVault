//! Turning a [`Vault`] into the bytes that get encrypted, and back.
//!
//! The payload is CBOR (RFC 8949): a map with named fields. It starts with a `schema` number. Decoding is
//! strict: unknown fields, wrong types, trailing bytes, excessive nesting and anything that breaks the
//! data-model rules are all errors, because the payload is only produced by this program.

use std::io;

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    limits::MAX_PLAINTEXT_LEN,
    vault::{SCHEMA_VERSION, Vault},
};

/// Nesting limit passed to the CBOR decoder. The real structure is about six levels deep.
const RECURSION_LIMIT: usize = 16;

/// Counts bytes without storing them, to size the output buffer exactly.
struct Counter(usize);

impl io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Deserialize)]
struct SchemaProbe {
    schema: u32,
}

impl Vault {
    /// Encodes the vault as CBOR, ready to be encrypted. Validates first.
    ///
    /// The buffer is allocated at its final size (the vault is measured once, then written), so no
    /// intermediate copies of secrets are left behind by buffer growth; it is wiped when dropped.
    ///
    /// # Errors
    /// Any validation error, or [`Error::TooLarge`].
    pub fn to_payload(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.validate()?;
        let mut counter = Counter(0);
        ciborium::into_writer(self, &mut counter).map_err(|_| Error::Malformed)?;
        if counter.0 > MAX_PLAINTEXT_LEN {
            return Err(Error::TooLarge);
        }
        let mut out = Zeroizing::new(Vec::with_capacity(counter.0));
        ciborium::into_writer(self, &mut *out).map_err(|_| Error::Malformed)?;
        Ok(out)
    }

    /// Decodes and validates a payload produced by [`Vault::to_payload`].
    ///
    /// # Errors
    /// [`Error::TooLarge`], [`Error::Malformed`] (not CBOR of the expected shape, or trailing bytes),
    /// [`Error::UnsupportedSchema`], or any validation error.
    pub fn from_payload(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_PLAINTEXT_LEN {
            return Err(Error::TooLarge);
        }
        let probe: SchemaProbe =
            ciborium::de::from_reader_with_recursion_limit(bytes, RECURSION_LIMIT)
                .map_err(|_| Error::Malformed)?;
        if probe.schema != SCHEMA_VERSION {
            return Err(Error::UnsupportedSchema(probe.schema));
        }

        let mut cursor = bytes;
        let vault: Self =
            ciborium::de::from_reader_with_recursion_limit(&mut cursor, RECURSION_LIMIT)
                .map_err(|_| Error::Malformed)?;
        if !cursor.is_empty() {
            return Err(Error::Malformed);
        }
        vault.validate()?;
        Ok(vault)
    }
}
