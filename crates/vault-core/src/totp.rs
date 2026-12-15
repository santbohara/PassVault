//! Time-based one-time passwords (RFC 6238) on top of HOTP (RFC 4226).
//!
//! The clock is never read here: callers pass the Unix time, which keeps everything deterministic and
//! testable. Supports HMAC-SHA1, -SHA256 and -SHA512, 6 to 8 digits, and any period.

use core::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

use crate::{Error, Result, secret::SecretBytes};

/// Most bytes accepted for a shared secret.
pub const MAX_SECRET_LEN: usize = 1024;
/// Longest accepted period, in seconds.
pub const MAX_PERIOD: u32 = 3600;

const DEFAULT_DIGITS: u8 = 6;
const DEFAULT_PERIOD: u32 = 30;

/// The HMAC hash used to compute codes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    /// HMAC-SHA1: what almost every service uses.
    #[default]
    Sha1,
    /// HMAC-SHA256.
    Sha256,
    /// HMAC-SHA512.
    Sha512,
}

impl Algorithm {
    fn uri_name(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA1",
            Self::Sha256 => "SHA256",
            Self::Sha512 => "SHA512",
        }
    }
}

const fn default_digits() -> u8 {
    DEFAULT_DIGITS
}

const fn default_period() -> u32 {
    DEFAULT_PERIOD
}

/// Settings and shared secret for one time-based one-time-password generator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Totp {
    /// The shared secret (raw bytes, not base32 text).
    pub secret: SecretBytes,
    /// The HMAC hash.
    #[serde(default)]
    pub algorithm: Algorithm,
    /// Number of digits in a code (6 to 8).
    #[serde(default = "default_digits")]
    pub digits: u8,
    /// Seconds each code stays valid.
    #[serde(default = "default_period")]
    pub period: u32,
    /// The service that issued the secret (display only).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub issuer: String,
    /// The account the secret belongs to (display only).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
}

impl Totp {
    /// Creates a generator with the usual defaults (SHA-1, 6 digits, 30 seconds).
    ///
    /// # Errors
    /// [`Error::Totp`] if the secret is empty or too long.
    pub fn new(secret: Vec<u8>) -> Result<Self> {
        let totp = Self {
            secret: SecretBytes::new(secret),
            algorithm: Algorithm::Sha1,
            digits: DEFAULT_DIGITS,
            period: DEFAULT_PERIOD,
            issuer: String::new(),
            account: String::new(),
        };
        totp.validate()?;
        Ok(totp)
    }

    /// Creates a generator from a base32 secret as shown by most services ("JBSW Y3DP EHPK 3PXP").
    ///
    /// # Errors
    /// [`Error::Totp`] if the text is not valid base32 or the secret is empty or too long.
    pub fn from_base32(text: &str) -> Result<Self> {
        Self::new(base32_decode(text)?)
    }

    /// Checks that the settings are usable.
    ///
    /// # Errors
    /// [`Error::Totp`] describing the first problem found.
    pub fn validate(&self) -> Result<()> {
        if self.secret.is_empty() {
            return Err(Error::Totp("the secret is empty"));
        }
        if self.secret.len() > MAX_SECRET_LEN {
            return Err(Error::Totp("the secret is too long"));
        }
        if !(6..=8).contains(&self.digits) {
            return Err(Error::Totp("digits must be 6, 7 or 8"));
        }
        if self.period == 0 || self.period > MAX_PERIOD {
            return Err(Error::Totp("period must be between 1 and 3600 seconds"));
        }
        if self.issuer.len() > crate::limits::MAX_NAME_LEN
            || self.account.len() > crate::limits::MAX_NAME_LEN
        {
            return Err(Error::Totp("issuer or account is too long"));
        }
        Ok(())
    }

    /// The code valid at `unix_time` (seconds since 1970-01-01 UTC), zero-padded to `digits`.
    #[must_use]
    pub fn code_at(&self, unix_time: u64) -> String {
        let counter = unix_time / u64::from(self.period.max(1));
        let digest = self.hmac(&counter.to_be_bytes());
        // Dynamic truncation, RFC 4226 section 5.3.
        let offset = usize::from(digest[digest.len() - 1] & 0x0f);
        let binary = u32::from_be_bytes([
            digest[offset] & 0x7f,
            digest[offset + 1],
            digest[offset + 2],
            digest[offset + 3],
        ]);
        let modulus = 10u32.pow(u32::from(self.digits));
        format!(
            "{:0width$}",
            binary % modulus,
            width = usize::from(self.digits)
        )
    }

    /// Seconds until the code at `unix_time` stops being valid (between 1 and `period`).
    #[must_use]
    pub fn seconds_remaining(&self, unix_time: u64) -> u32 {
        let period = u64::from(self.period.max(1));
        let left = period - (unix_time % period);
        u32::try_from(left).unwrap_or(self.period)
    }

    fn hmac(&self, message: &[u8]) -> Vec<u8> {
        // HMAC accepts keys of any length, so building one cannot fail.
        #[allow(clippy::expect_used)]
        fn run<M: Mac + KeyInit>(key: &[u8], message: &[u8]) -> Vec<u8> {
            let mut mac = <M as KeyInit>::new_from_slice(key).expect("HMAC accepts any key length");
            mac.update(message);
            mac.finalize().into_bytes().to_vec()
        }
        let key = self.secret.expose();
        match self.algorithm {
            Algorithm::Sha1 => run::<Hmac<Sha1>>(key, message),
            Algorithm::Sha256 => run::<Hmac<Sha256>>(key, message),
            Algorithm::Sha512 => run::<Hmac<Sha512>>(key, message),
        }
    }

    /// Parses an `otpauth://totp/...` URI as produced by QR codes and exported by other managers.
    ///
    /// Counter-based (`hotp`) and Steam Guard codes are refused rather than silently mis-computed.
    ///
    /// # Errors
    /// [`Error::Totp`] if the URI is malformed or uses something unsupported.
    pub fn from_uri(uri: &str) -> Result<Self> {
        let uri = uri.trim();
        let rest = strip_prefix_ignore_case(uri, "otpauth://")
            .ok_or(Error::Totp("not an otpauth:// address"))?;
        let (kind_and_label, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (kind, label) = kind_and_label
            .split_once('/')
            .unwrap_or((kind_and_label, ""));
        if kind.eq_ignore_ascii_case("hotp") {
            return Err(Error::Totp("counter-based (HOTP) codes are not supported"));
        }
        if !kind.eq_ignore_ascii_case("totp") {
            return Err(Error::Totp("only totp addresses are supported"));
        }

        let label = percent_decode(label, false)?;
        let (label_issuer, account) = match label.split_once(':') {
            Some((issuer, account)) => (issuer.trim().to_owned(), account.trim().to_owned()),
            None => (String::new(), label.trim().to_owned()),
        };

        let mut secret = None;
        let mut issuer = label_issuer;
        let mut algorithm = Algorithm::Sha1;
        let mut digits = DEFAULT_DIGITS;
        let mut period = DEFAULT_PERIOD;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = percent_decode(value, true)?;
            match key.to_ascii_lowercase().as_str() {
                "secret" => secret = Some(base32_decode(&value)?),
                "issuer" if !value.is_empty() => issuer = value,
                "algorithm" => {
                    algorithm = match value.to_ascii_uppercase().as_str() {
                        "SHA1" => Algorithm::Sha1,
                        "SHA256" => Algorithm::Sha256,
                        "SHA512" => Algorithm::Sha512,
                        _ => return Err(Error::Totp("unsupported algorithm")),
                    };
                }
                "digits" => {
                    digits = value
                        .parse()
                        .map_err(|_| Error::Totp("digits is not a number"))?;
                }
                "period" => {
                    period = value
                        .parse()
                        .map_err(|_| Error::Totp("period is not a number"))?;
                }
                "encoder" if !value.is_empty() => {
                    return Err(Error::Totp(
                        "Steam Guard and other custom encoders are not supported",
                    ));
                }
                _ => {}
            }
        }

        let totp = Self {
            secret: SecretBytes::new(secret.ok_or(Error::Totp("the address has no secret"))?),
            algorithm,
            digits,
            period,
            issuer,
            account,
        };
        totp.validate()?;
        Ok(totp)
    }

    /// Builds the `otpauth://` URI for these settings (for display as text or a QR code).
    ///
    /// The result contains the secret; treat it as sensitive.
    #[must_use]
    pub fn to_uri(&self) -> crate::secret::Secret {
        let label = match (self.issuer.is_empty(), self.account.is_empty()) {
            (false, false) => format!(
                "{}:{}",
                percent_encode(&self.issuer),
                percent_encode(&self.account)
            ),
            (false, true) => percent_encode(&self.issuer),
            (true, _) => percent_encode(&self.account),
        };
        let mut uri = format!(
            "otpauth://totp/{label}?secret={}&algorithm={}&digits={}&period={}",
            base32_encode(self.secret.expose()),
            self.algorithm.uri_name(),
            self.digits,
            self.period,
        );
        if !self.issuer.is_empty() {
            uri.push_str("&issuer=");
            uri.push_str(&percent_encode(&self.issuer));
        }
        crate::secret::Secret::new(uri)
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Encodes bytes as unpadded upper-case base32 (RFC 4648).
#[must_use]
pub fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(
                BASE32_ALPHABET[((buffer >> bits) & 0x1f) as usize],
            ));
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(
            BASE32_ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize],
        ));
    }
    out
}

/// Decodes base32 (RFC 4648). Case-insensitive; spaces, dashes and trailing `=` padding are ignored.
///
/// # Errors
/// [`Error::Totp`] for any other character, for a length that no byte string can produce, or for an
/// empty result.
pub fn base32_decode(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut symbols = 0usize;
    let mut padding = false;
    for ch in text.chars() {
        if ch == ' ' || ch == '-' || ch == '\t' {
            continue;
        }
        if ch == '=' {
            padding = true;
            continue;
        }
        if padding {
            return Err(Error::Totp("base32 text continues after padding"));
        }
        let value = match ch.to_ascii_uppercase() {
            c @ 'A'..='Z' => u32::from(c) - u32::from('A'),
            c @ '2'..='7' => u32::from(c) - u32::from('2') + 26,
            _ => return Err(Error::Totp("the secret is not valid base32")),
        };
        symbols += 1;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).unwrap_or(0));
            buffer &= (1 << bits) - 1;
        }
    }
    // 1, 3 and 6 leftover symbols cannot come from whole bytes.
    if matches!(symbols % 8, 1 | 3 | 6) {
        return Err(Error::Totp("the secret has an impossible base32 length"));
    }
    if out.is_empty() {
        return Err(Error::Totp("the secret is empty"));
    }
    Ok(out)
}

fn percent_decode(text: &str, plus_is_space: bool) -> Result<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = bytes
                    .get(i + 1..i + 3)
                    .ok_or(Error::Totp("bad %-escape in address"))?;
                let hex = core::str::from_utf8(hex)
                    .map_err(|_| Error::Totp("bad %-escape in address"))?;
                out.push(
                    u8::from_str_radix(hex, 16)
                        .map_err(|_| Error::Totp("bad %-escape in address"))?,
                );
                i += 3;
            }
            b'+' if plus_is_space => {
                out.push(b' ');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| Error::Totp("address is not valid UTF-8"))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1_KEY: &[u8] = b"12345678901234567890";
    const SHA256_KEY: &[u8] = b"12345678901234567890123456789012";
    const SHA512_KEY: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";

    fn totp(key: &[u8], algorithm: Algorithm, digits: u8) -> Totp {
        Totp {
            secret: SecretBytes::new(key.to_vec()),
            algorithm,
            digits,
            period: 30,
            issuer: String::new(),
            account: String::new(),
        }
    }

    /// RFC 6238, appendix B (8-digit codes).
    #[test]
    fn rfc6238_test_vectors() {
        let cases: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        for (time, sha1, sha256, sha512) in cases {
            assert_eq!(
                totp(SHA1_KEY, Algorithm::Sha1, 8).code_at(time),
                sha1,
                "sha1 at {time}"
            );
            assert_eq!(
                totp(SHA256_KEY, Algorithm::Sha256, 8).code_at(time),
                sha256,
                "sha256 at {time}"
            );
            assert_eq!(
                totp(SHA512_KEY, Algorithm::Sha512, 8).code_at(time),
                sha512,
                "sha512 at {time}"
            );
        }
    }

    /// RFC 4226, appendix D: HOTP values for counters 0..9 equal TOTP at `counter * period`.
    #[test]
    fn rfc4226_hotp_values_via_totp() {
        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        let generator = totp(SHA1_KEY, Algorithm::Sha1, 6);
        for (counter, code) in expected.iter().enumerate() {
            assert_eq!(generator.code_at(counter as u64 * 30), *code);
        }
    }

    #[test]
    fn codes_keep_leading_zeros() {
        // RFC 6238 at T=1111111109 with 8 digits starts with a zero.
        assert_eq!(
            totp(SHA1_KEY, Algorithm::Sha1, 8).code_at(1_111_111_109),
            "07081804"
        );
        assert_eq!(
            totp(SHA1_KEY, Algorithm::Sha1, 7)
                .code_at(1_111_111_109)
                .len(),
            7
        );
    }

    #[test]
    fn countdown_is_between_one_and_period() {
        let t = totp(SHA1_KEY, Algorithm::Sha1, 6);
        assert_eq!(t.seconds_remaining(0), 30);
        assert_eq!(t.seconds_remaining(29), 1);
        assert_eq!(t.seconds_remaining(30), 30);
        assert_eq!(t.seconds_remaining(59), 1);
    }

    #[test]
    fn base32_roundtrip_and_known_values() {
        // RFC 4648 section 10 test vectors (padding omitted).
        for (plain, encoded) in [
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ] {
            assert_eq!(base32_encode(plain.as_bytes()), encoded);
            assert_eq!(base32_decode(encoded).unwrap(), plain.as_bytes());
        }
        assert_eq!(base32_decode("mzxw 6ytb-oi======").unwrap(), b"foobar");
        for len in 1..40 {
            let data: Vec<u8> = (0..len)
                .map(|i| u8::try_from((i * 7 + 3) % 256).unwrap())
                .collect();
            assert_eq!(base32_decode(&base32_encode(&data)).unwrap(), data);
        }
    }

    #[test]
    fn base32_rejects_bad_input() {
        assert!(base32_decode("").is_err());
        assert!(base32_decode("   ").is_err());
        assert!(base32_decode("MZXW1").is_err()); // '1' is not in the alphabet
        assert!(base32_decode("M").is_err()); // impossible length
        assert!(base32_decode("MZXW6=YQ").is_err()); // data after padding
    }

    #[test]
    fn parses_standard_uri() {
        let t = Totp::from_uri(
            "otpauth://totp/Example:alice@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example&algorithm=SHA256&digits=8&period=60",
        )
        .unwrap();
        assert_eq!(t.issuer, "Example");
        assert_eq!(t.account, "alice@example.com");
        assert_eq!(t.algorithm, Algorithm::Sha256);
        assert_eq!((t.digits, t.period), (8, 60));
        assert_eq!(t.secret.expose(), b"Hello!\xde\xad\xbe\xef");
    }

    #[test]
    fn uri_defaults_and_encoding() {
        let t =
            Totp::from_uri("OTPAUTH://TOTP/My%20Bank:bob?secret=JBSWY3DPEHPK3PXP&issuer=My+Bank")
                .unwrap();
        assert_eq!((t.issuer.as_str(), t.account.as_str()), ("My Bank", "bob"));
        assert_eq!((t.algorithm, t.digits, t.period), (Algorithm::Sha1, 6, 30));
    }

    #[test]
    fn uri_roundtrip() {
        let mut t = Totp::from_base32("JBSW Y3DP EHPK 3PXP").unwrap();
        t.issuer = "Ex ample & Co".into();
        t.account = "a@b.c".into();
        t.digits = 7;
        t.period = 45;
        t.algorithm = Algorithm::Sha512;
        let back = Totp::from_uri(t.to_uri().expose()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn uri_rejects_unsupported_and_malformed() {
        for bad in [
            "https://example.com",
            "otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=!!!!",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=5",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=9",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=0",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&encoder=steam",
            "otpauth://totp/%zz?secret=JBSWY3DPEHPK3PXP",
        ] {
            assert!(
                matches!(Totp::from_uri(bad), Err(Error::Totp(_))),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn debug_hides_the_secret() {
        let t = Totp::from_base32("JBSWY3DPEHPK3PXP").unwrap();
        assert!(!format!("{t:?}").contains("Hello"));
        assert!(format!("{t:?}").contains("redacted"));
    }
}
