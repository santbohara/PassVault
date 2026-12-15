//! Checking the KDBX 3 header hash.
//!
//! A KDBX 4 file authenticates its header (a hash and an HMAC), so damage there is always noticed. A
//! KDBX 3 file does not: the only protection is a `HeaderHash` element that KeePass writes into the XML. Without
//! checking it, a damaged header can change the key that scrambles the protected fields, and every
//! password then reads as garbage with no error at all. The `keepass` crate does not check it, so it is
//! checked here.

use sha2::{Digest, Sha256};

/// What the `HeaderHash` check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderCheck {
    /// The element is there and matches.
    Verified,
    /// The element is there and does not match: the header was changed after the file was written.
    Mismatch,
    /// The file has no such element, so nothing can be said.
    Absent,
}

/// Compares the hash of `header` with the `HeaderHash` element in the decrypted XML `xml`.
pub(crate) fn check_header_hash(header: &[u8], xml: &[u8]) -> HeaderCheck {
    const OPEN: &[u8] = b"<HeaderHash>";
    const CLOSE: &[u8] = b"</HeaderHash>";
    // It lives in `Meta`, ahead of the entries; looking only there keeps text further in out of the way.
    let meta = find(xml, b"<Root>").map_or(xml, |end| xml.get(..end).unwrap_or(xml));
    let Some(start) = find(meta, OPEN).map(|at| at + OPEN.len()) else {
        return HeaderCheck::Absent;
    };
    let Some(length) = meta.get(start..).and_then(|rest| find(rest, CLOSE)) else {
        return HeaderCheck::Absent;
    };
    let Some(recorded) = meta.get(start..start + length) else {
        return HeaderCheck::Absent;
    };
    let recorded: Vec<u8> = recorded
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if recorded.is_empty() {
        return HeaderCheck::Absent;
    }
    if recorded == base64(&Sha256::digest(header)).into_bytes() {
        HeaderCheck::Verified
    } else {
        HeaderCheck::Mismatch
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let symbol = |shift: u32| char::from(ALPHABET[((n >> shift) & 63) as usize]);
        out.push(symbol(18));
        out.push(symbol(12));
        out.push(if chunk.len() > 1 { symbol(6) } else { '=' });
        out.push(if chunk.len() > 2 { symbol(0) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_rfc_4648_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
        // A 32-byte value, as in a real header hash: SHA-256 of the empty string.
        assert_eq!(
            base64(&Sha256::digest(b"")),
            "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
    }

    #[test]
    fn finds_matches_mismatches_and_absence() {
        let header = b"pretend this is a header";
        let good = base64(&Sha256::digest(header));
        let xml = |hash: &str| {
            format!(
                "<KeePassFile><Meta><HeaderHash>{hash}</HeaderHash></Meta><Root></Root></KeePassFile>"
            )
        };
        assert_eq!(
            check_header_hash(header, xml(&good).as_bytes()),
            HeaderCheck::Verified
        );
        assert_eq!(
            check_header_hash(header, xml(&format!("\n  {good}\n")).as_bytes()),
            HeaderCheck::Verified,
            "surrounding whitespace"
        );
        assert_eq!(
            check_header_hash(b"a different header", xml(&good).as_bytes()),
            HeaderCheck::Mismatch
        );
        assert_eq!(
            check_header_hash(header, xml("AAAA").as_bytes()),
            HeaderCheck::Mismatch
        );
        assert_eq!(
            check_header_hash(
                header,
                b"<KeePassFile><Meta></Meta><Root></Root></KeePassFile>"
            ),
            HeaderCheck::Absent
        );
        assert_eq!(
            check_header_hash(header, xml("").as_bytes()),
            HeaderCheck::Absent,
            "an empty element says nothing"
        );
        assert_eq!(
            check_header_hash(header, b"<KeePassFile><Meta><HeaderHash>unterminated"),
            HeaderCheck::Absent
        );
        // The same text inside the entries is not the file's hash.
        let planted = format!(
            "<KeePassFile><Meta></Meta><Root><Entry><HeaderHash>{good}</HeaderHash></Entry></Root></KeePassFile>"
        );
        assert_eq!(
            check_header_hash(header, planted.as_bytes()),
            HeaderCheck::Absent
        );
    }
}
