//! A strict look at the unencrypted header of a KDBX file, before anything expensive happens.
//!
//! The header is not secret and not authenticated until the key has been derived, and deriving the key
//! is the costly step: a file can ask for terabytes of memory or years of hashing. So the cost settings
//! are read and checked here first, with a reader that fails on anything unexpected rather than guessing.

use crate::error::{Error, Result};

/// Largest file that will be read (the same ceiling as a PassVault payload).
pub(crate) const MAX_FILE_LEN: usize = 256 * 1024 * 1024;
/// Largest key file that will be read.
pub(crate) const MAX_KEYFILE_LEN: usize = 64 * 1024 * 1024;
/// Most AES-KDF rounds accepted (KeePass's own "one second" setting is a few million).
pub(crate) const MAX_AES_ROUNDS: u64 = 1 << 29;
/// Most Argon2 memory accepted, in bytes.
pub(crate) const MAX_ARGON2_MEMORY: u64 = 4 << 30;
/// Most Argon2 lanes accepted.
pub(crate) const MAX_ARGON2_LANES: u32 = 64;
/// Most Argon2 work accepted: mebibytes of memory times passes. 262,144 is, for example, 1 GiB for 256
/// passes, which takes minutes. Typical files are far below this (64 MiB for a few dozen passes).
pub(crate) const MAX_ARGON2_WORK: u64 = 262_144;

const SIGNATURE_1: [u8; 4] = [0x03, 0xD9, 0xA2, 0x9A];
const SIGNATURE_KDBX: [u8; 4] = [0x67, 0xFB, 0x4B, 0xB5];
const SIGNATURE_KDB1: [u8; 4] = [0x65, 0xFB, 0x4B, 0xB5];
const SIGNATURE_PRERELEASE: [u8; 4] = [0x66, 0xFB, 0x4B, 0xB5];

const UUID_AES_KDF: [u8; 16] = [
    0xC9, 0xD9, 0xF3, 0x9A, 0x62, 0x8A, 0x44, 0x60, 0xBF, 0x74, 0x0D, 0x08, 0xC1, 0x8A, 0x4F, 0xEA,
];
const UUID_ARGON2D: [u8; 16] = [
    0xEF, 0x63, 0x6D, 0xDF, 0x8C, 0x29, 0x44, 0x4B, 0x91, 0xF7, 0xA9, 0xA4, 0x03, 0xE3, 0x0A, 0x0C,
];
const UUID_ARGON2ID: [u8; 16] = [
    0x9E, 0x29, 0x8B, 0x19, 0x56, 0xDB, 0x47, 0x73, 0xB2, 0x3D, 0xFC, 0x3E, 0xC6, 0xF0, 0xA1, 0xE6,
];

/// What the header says about the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) major: u16,
    pub(crate) minor: u16,
    /// Bytes from the start of the file to the end of the header, which is what a KDBX 3 header hash covers.
    pub(crate) len: usize,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|end| *end <= self.data.len())
            .ok_or(Error::Malformed)?;
        let bytes = self.data.get(self.pos..end).ok_or(Error::Malformed)?;
        self.pos = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| Error::Malformed)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(u8::from_le_bytes(self.array()?))
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn len32(&mut self) -> Result<usize> {
        usize::try_from(self.u32()?).map_err(|_| Error::Malformed)
    }

    fn i32_len(&mut self) -> Result<usize> {
        let value = i32::from_le_bytes(self.array()?);
        usize::try_from(value).map_err(|_| Error::Malformed)
    }
}

/// The key-derivation settings found in a header.
#[derive(Debug, Default)]
struct Kdf {
    uuid: Option<[u8; 16]>,
    /// KDBX 3: the `TransformRounds` header field. KDBX 4: the `R` entry of AES-KDF.
    rounds: Option<u64>,
    memory: Option<u64>,
    iterations: Option<u64>,
    lanes: Option<u32>,
}

/// Checks the signature, rejects what PassVault does not read, and enforces the cost limits.
pub(crate) fn scan(data: &[u8]) -> Result<Header> {
    if data.len() > MAX_FILE_LEN {
        return Err(Error::TooLarge);
    }
    let mut reader = Reader { data, pos: 0 };
    let first: [u8; 4] = reader.array().map_err(|_| Error::NotKdbx)?;
    let second: [u8; 4] = reader.array().map_err(|_| Error::NotKdbx)?;
    if first != SIGNATURE_1 {
        return Err(Error::NotKdbx);
    }
    if second == SIGNATURE_KDB1 {
        return Err(Error::Unsupported(
            "KeePass 1 (.kdb) files; export from KeePass as KDBX first",
        ));
    }
    if second == SIGNATURE_PRERELEASE {
        return Err(Error::Unsupported("pre-release KeePass 2 files"));
    }
    if second != SIGNATURE_KDBX {
        return Err(Error::NotKdbx);
    }
    let minor = reader.u16()?;
    let major = reader.u16()?;

    let kdf = match major {
        3 => scan_v3_fields(&mut reader)?,
        4 => scan_v4_fields(&mut reader)?,
        _ => return Err(Error::Unsupported("this KeePass file version")),
    };
    check_cost(major, &kdf)?;
    Ok(Header {
        major,
        minor,
        len: reader.pos,
    })
}

fn scan_v3_fields(reader: &mut Reader<'_>) -> Result<Kdf> {
    const TRANSFORM_ROUNDS: u8 = 6;
    let mut kdf = Kdf {
        uuid: Some(UUID_AES_KDF),
        ..Kdf::default()
    };
    let mut seen = [false; 256];
    loop {
        let id = reader.u8()?;
        let len = usize::from(reader.u16()?);
        let value = reader.take(len)?;
        if let Some(slot) = seen.get_mut(usize::from(id)) {
            if *slot {
                return Err(Error::Malformed);
            }
            *slot = true;
        }
        if id == 0 {
            return Ok(kdf);
        }
        if id == TRANSFORM_ROUNDS {
            kdf.rounds = Some(u64::from_le_bytes(
                value.try_into().map_err(|_| Error::Malformed)?,
            ));
        }
    }
}

fn scan_v4_fields(reader: &mut Reader<'_>) -> Result<Kdf> {
    const KDF_PARAMETERS: u8 = 11;
    let mut kdf = None;
    let mut seen = [false; 256];
    loop {
        let id = reader.u8()?;
        let len = reader.len32()?;
        let value = reader.take(len)?;
        if let Some(slot) = seen.get_mut(usize::from(id)) {
            if *slot {
                return Err(Error::Malformed);
            }
            *slot = true;
        }
        if id == 0 {
            return kdf.ok_or(Error::Malformed);
        }
        if id == KDF_PARAMETERS {
            kdf = Some(parse_kdf_parameters(value)?);
        }
    }
}

/// Reads KeePass's "variant dictionary": typed, named values with explicit lengths.
fn parse_kdf_parameters(data: &[u8]) -> Result<Kdf> {
    let mut reader = Reader { data, pos: 0 };
    if reader.u16()? >> 8 != 1 {
        return Err(Error::Malformed);
    }
    let mut kdf = Kdf::default();
    let mut names: Vec<&[u8]> = Vec::new();
    loop {
        let kind = reader.u8()?;
        if kind == 0 {
            return Ok(kdf);
        }
        let name_len = reader.i32_len()?;
        let name = reader.take(name_len)?;
        if names.contains(&name) {
            return Err(Error::Malformed);
        }
        names.push(name);
        let value_len = reader.i32_len()?;
        let value = reader.take(value_len)?;
        match (name, kind) {
            (b"$UUID", 0x42) => kdf.uuid = Some(value.try_into().map_err(|_| Error::Malformed)?),
            (b"R", 0x05) => {
                kdf.rounds = Some(u64::from_le_bytes(
                    value.try_into().map_err(|_| Error::Malformed)?,
                ));
            }
            (b"M", 0x05) => {
                kdf.memory = Some(u64::from_le_bytes(
                    value.try_into().map_err(|_| Error::Malformed)?,
                ));
            }
            (b"I", 0x05) => {
                kdf.iterations = Some(u64::from_le_bytes(
                    value.try_into().map_err(|_| Error::Malformed)?,
                ));
            }
            (b"P", 0x04) => {
                kdf.lanes = Some(u32::from_le_bytes(
                    value.try_into().map_err(|_| Error::Malformed)?,
                ));
            }
            _ => {}
        }
    }
}

fn check_cost(major: u16, kdf: &Kdf) -> Result<()> {
    let uuid = kdf.uuid.ok_or(Error::Malformed)?;
    if uuid == UUID_AES_KDF {
        let rounds = kdf.rounds.ok_or(Error::Malformed)?;
        if rounds > MAX_AES_ROUNDS {
            return Err(Error::TooExpensive(format!("{rounds} AES rounds")));
        }
        return Ok(());
    }
    if major != 4 || (uuid != UUID_ARGON2D && uuid != UUID_ARGON2ID) {
        return Err(Error::Unsupported("this key derivation function"));
    }
    let memory = kdf.memory.ok_or(Error::Malformed)?;
    let iterations = kdf.iterations.ok_or(Error::Malformed)?;
    let lanes = kdf.lanes.ok_or(Error::Malformed)?;
    let memory_mib = memory >> 20;
    let work = memory_mib.saturating_mul(iterations);
    if memory > MAX_ARGON2_MEMORY || lanes > MAX_ARGON2_LANES || work > MAX_ARGON2_WORK {
        return Err(Error::TooExpensive(format!(
            "Argon2 with {memory_mib} MiB of memory, {iterations} passes and {lanes} lanes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A KDBX 4 header carrying the given variant-dictionary entries, ending the way a real one does.
    fn v4_header(entries: &[(u8, &str, Vec<u8>)]) -> Vec<u8> {
        let mut dict = vec![0x00, 0x01];
        for (kind, name, value) in entries {
            dict.push(*kind);
            dict.extend(i32::try_from(name.len()).unwrap().to_le_bytes());
            dict.extend(name.as_bytes());
            dict.extend(i32::try_from(value.len()).unwrap().to_le_bytes());
            dict.extend(value);
        }
        dict.push(0);
        let mut out = vec![
            0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0x00, 0x00, 0x04, 0x00,
        ];
        out.push(11);
        out.extend(u32::try_from(dict.len()).unwrap().to_le_bytes());
        out.extend(dict);
        out.extend([0, 4, 0, 0, 0, 0x0D, 0x0A, 0x0D, 0x0A]);
        out
    }

    fn argon2(id: bool, memory: u64, iterations: u64, lanes: u32) -> Vec<u8> {
        v4_header(&[
            (
                0x42,
                "$UUID",
                if id { UUID_ARGON2ID } else { UUID_ARGON2D }.to_vec(),
            ),
            (0x05, "M", memory.to_le_bytes().to_vec()),
            (0x05, "I", iterations.to_le_bytes().to_vec()),
            (0x04, "P", lanes.to_le_bytes().to_vec()),
        ])
    }

    fn v3_header(rounds: u64, extra: &[u8]) -> Vec<u8> {
        let mut out = vec![
            0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0x01, 0x00, 0x03, 0x00,
        ];
        out.extend([6, 8, 0]);
        out.extend(rounds.to_le_bytes());
        out.extend(extra);
        out.extend([0, 4, 0, 0x0D, 0x0A, 0x0D, 0x0A]);
        out
    }

    #[test]
    fn accepts_ordinary_settings() {
        let header = scan(&argon2(false, 64 << 20, 12, 2)).unwrap();
        assert_eq!((header.major, header.minor), (4, 0));
        assert_eq!(
            header.len,
            argon2(false, 64 << 20, 12, 2).len(),
            "the whole header, nothing after it"
        );
        assert_eq!(scan(&argon2(true, 1 << 30, 100, 8)).unwrap().major, 4);
        let v3 = v3_header(6000, &[]);
        let header = scan(&v3).unwrap();
        assert_eq!((header.major, header.minor, header.len), (3, 1, v3.len()));
        assert!(scan(&v3_header(50_000_000, &[])).is_ok());
    }

    #[test]
    fn refuses_hostile_costs_before_doing_any_work() {
        for (header, what) in [
            (argon2(false, 64 << 30, 1, 1), "memory"),
            (argon2(false, 1 << 30, 100_000, 1), "passes"),
            (argon2(true, 1 << 20, u64::MAX, 1), "overflowing passes"),
            (argon2(true, 8 << 20, 1, 4_000_000), "lanes"),
            (argon2(true, u64::MAX, 1, 1), "huge memory"),
            (v3_header(u64::MAX, &[]), "AES rounds"),
            (v3_header((1 << 29) + 1, &[]), "AES rounds just over"),
        ] {
            assert!(
                matches!(scan(&header), Err(Error::TooExpensive(_))),
                "{what} should be refused"
            );
        }
        assert!(
            scan(&argon2(false, 4 << 30, 1, 64)).is_ok(),
            "right at the limits is fine"
        );
        assert!(
            scan(&argon2(false, 1 << 30, 256, 1)).is_ok(),
            "1 GiB x 256 passes is the work limit"
        );
        assert!(scan(&argon2(false, 1 << 30, 257, 1)).is_err());
    }

    #[test]
    fn recognises_files_it_does_not_read() {
        assert!(matches!(scan(b""), Err(Error::NotKdbx)));
        assert!(matches!(
            scan(b"just some text, not a database"),
            Err(Error::NotKdbx)
        ));
        assert!(matches!(
            scan(&[0x03, 0xD9, 0xA2, 0x9A, 0x65, 0xFB, 0x4B, 0xB5, 0, 0, 3, 0]),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(
            scan(&[0x03, 0xD9, 0xA2, 0x9A, 0x66, 0xFB, 0x4B, 0xB5, 0, 0, 3, 0]),
            Err(Error::Unsupported(_))
        ));
        let mut v5 = v3_header(6000, &[]);
        v5[10] = 5;
        assert!(matches!(scan(&v5), Err(Error::Unsupported(_))));
    }

    #[test]
    fn rejects_inconsistent_headers() {
        // Cut short at every possible length.
        let good = argon2(false, 8 << 20, 2, 2);
        for len in 8..good.len() {
            assert!(scan(&good[..len]).is_err(), "truncated at {len} accepted");
        }
        // The same setting twice, so that the scanner and the real parser could disagree about which counts.
        let twice = v4_header(&[
            (0x42, "$UUID", UUID_ARGON2D.to_vec()),
            (0x05, "M", (8u64 << 20).to_le_bytes().to_vec()),
            (0x05, "M", (64u64 << 30).to_le_bytes().to_vec()),
            (0x05, "I", 2u64.to_le_bytes().to_vec()),
            (0x04, "P", 2u32.to_le_bytes().to_vec()),
        ]);
        assert!(matches!(scan(&twice), Err(Error::Malformed)));
        let mut doubled = v3_header(6000, &[6, 8, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(matches!(scan(&doubled), Err(Error::Malformed)));
        // A length that runs past the end of the file.
        doubled.truncate(14);
        assert!(scan(&doubled).is_err());
        // A negative length in the dictionary.
        let mut negative = argon2(false, 8 << 20, 2, 2);
        negative[22] = 0xFF;
        negative[23] = 0xFF;
        negative[24] = 0xFF;
        negative[25] = 0xFF;
        assert!(scan(&negative).is_err());
        // Settings missing altogether.
        assert!(matches!(
            scan(&v4_header(&[(0x42, "$UUID", UUID_ARGON2ID.to_vec())])),
            Err(Error::Malformed)
        ));
        assert!(matches!(
            scan(&v4_header(&[(0x42, "$UUID", vec![7; 16])])),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn never_panics_on_arbitrary_bytes() {
        // A cheap deterministic stand-in for fuzzing: mutate a good header one byte at a time.
        let good = argon2(false, 8 << 20, 2, 2);
        for position in 0..good.len() {
            for value in [0u8, 1, 0x7F, 0x80, 0xFF] {
                let mut copy = good.clone();
                copy[position] = value;
                let _ = scan(&copy);
            }
        }
    }
}
