//! Random 128-bit identifiers for entries and groups.

use core::{fmt, str::FromStr};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, Visitor},
};

use crate::{Error, Result};

struct IdVisitor;

impl Visitor<'_> for IdVisitor {
    type Value = [u8; 16];

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a 16-byte identifier")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> core::result::Result<Self::Value, E> {
        v.try_into().map_err(|_| E::invalid_length(v.len(), &self))
    }
}

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Creates a new random identifier from the operating system's random generator.
            ///
            /// # Errors
            /// [`Error::Rng`] if the system random generator fails.
            pub fn random() -> Result<Self> {
                let mut bytes = [0u8; 16];
                getrandom::fill(&mut bytes).map_err(|_| Error::Rng)?;
                Ok(Self(bytes))
            }

            /// Wraps raw identifier bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// The raw identifier bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                for (i, byte) in self.0.iter().enumerate() {
                    if matches!(i, 4 | 6 | 8 | 10) {
                        f.write_str("-")?;
                    }
                    write!(f, "{byte:02x}")?;
                }
                Ok(())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = Error;

            /// Parses the `8-4-4-4-12` hexadecimal form produced by `Display`.
            fn from_str(s: &str) -> Result<Self> {
                let hex: Vec<u8> = s.bytes().filter(|b| *b != b'-').collect();
                if hex.len() != 32 {
                    return Err(Error::Invalid("identifier must have 32 hex digits"));
                }
                let mut out = [0u8; 16];
                for (slot, pair) in out.iter_mut().zip(hex.chunks_exact(2)) {
                    let text = core::str::from_utf8(pair)
                        .map_err(|_| Error::Invalid("identifier is not hexadecimal"))?;
                    *slot = u8::from_str_radix(text, 16)
                        .map_err(|_| Error::Invalid("identifier is not hexadecimal"))?;
                }
                Ok(Self(out))
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error> {
                serializer.serialize_bytes(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> core::result::Result<Self, D::Error> {
                deserializer.deserialize_bytes(IdVisitor).map(Self)
            }
        }
    };
}

id_type! {
    /// Identifies one entry. Random and never reused.
    EntryId
}

id_type! {
    /// Identifies one group. Random and never reused.
    GroupId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_parse_roundtrip() {
        let id = EntryId::from_bytes(*b"0123456789abcdef");
        let text = id.to_string();
        assert_eq!(text, "30313233-3435-3637-3839-616263646566");
        assert_eq!(text.parse::<EntryId>().unwrap(), id);
        assert_eq!(text.replace('-', "").parse::<EntryId>().unwrap(), id);
    }

    #[test]
    fn parse_rejects_bad_text() {
        assert!("".parse::<GroupId>().is_err());
        assert!("zz".repeat(16).parse::<GroupId>().is_err());
        assert!("00".repeat(15).parse::<GroupId>().is_err());
        assert!("00".repeat(17).parse::<GroupId>().is_err());
    }

    #[test]
    fn random_ids_differ() {
        assert_ne!(EntryId::random().unwrap(), EntryId::random().unwrap());
    }

    #[test]
    fn debug_shows_type_and_value() {
        let id = GroupId::from_bytes([0xAB; 16]);
        assert!(format!("{id:?}").starts_with("GroupId(abababab-"));
    }
}
