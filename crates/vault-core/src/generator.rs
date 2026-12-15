//! Random password and passphrase generation.
//!
//! All randomness comes from the operating system's generator. Choices are made by rejection sampling,
//! so every character (or word) is exactly equally likely: there is no modulo bias.
//!
//! "Require each class" is implemented by drawing complete candidates and starting over until every
//! chosen class appears. That keeps the result uniform over all valid passwords, which the common shortcut
//! (force one character per class, then shuffle) does not.

use std::sync::OnceLock;

use zeroize::Zeroizing;

use crate::{Error, Result, secret::Secret};

/// Shortest generated password.
pub const MIN_LENGTH: usize = 8;
/// Longest generated password.
pub const MAX_LENGTH: usize = 128;
/// Fewest words in a passphrase.
pub const MIN_WORDS: usize = 3;
/// Most words in a passphrase.
pub const MAX_WORDS: usize = 20;
/// Longest passphrase separator, in characters.
pub const MAX_SEPARATOR_LEN: usize = 8;

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
/// Symbols used when none are given. Avoids quotes, backslash and backtick, which break in shells and forms.
pub const DEFAULT_SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.<>/?";
/// Characters that are easy to confuse with each other when read or typed.
const AMBIGUOUS: &str = "0O1lI|";
/// Safety valve for the retry loop; with sane settings a handful of tries is enough.
const MAX_ATTEMPTS: usize = 10_000;

static WORDLIST: &str = include_str!("../data/eff_large_wordlist.txt");

/// The 7,776-word EFF large wordlist used for passphrases (see `THIRD_PARTY_NOTICES.md`).
#[must_use]
pub fn wordlist() -> &'static [&'static str] {
    static WORDS: OnceLock<Vec<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| WORDLIST.lines().collect())
}

/// A source of random 32-bit numbers. The real one is the operating system; tests supply scripted ones.
pub(crate) trait Source {
    fn next_u32(&mut self) -> Result<u32>;
}

/// Reads the operating system's random generator in blocks.
struct OsSource {
    pool: Zeroizing<[u8; 512]>,
    used: usize,
}

impl OsSource {
    fn new() -> Self {
        Self {
            pool: Zeroizing::new([0; 512]),
            used: 512,
        }
    }
}

impl Source for OsSource {
    fn next_u32(&mut self) -> Result<u32> {
        if self.used + 4 > self.pool.len() {
            getrandom::fill(&mut self.pool[..]).map_err(|_| Error::Rng)?;
            self.used = 0;
        }
        let bytes = [
            self.pool[self.used],
            self.pool[self.used + 1],
            self.pool[self.used + 2],
            self.pool[self.used + 3],
        ];
        self.used += 4;
        Ok(u32::from_le_bytes(bytes))
    }
}

/// A uniformly random number in `0..n` (`n` must be at least 1).
pub(crate) fn below(source: &mut impl Source, n: u32) -> Result<u32> {
    debug_assert!(n > 0);
    // The largest multiple of `n` that fits in a u32. Draws at or above it would favour small results.
    let limit = (u32::MAX / n) * n;
    loop {
        let draw = source.next_u32()?;
        if draw < limit {
            return Ok(draw % n);
        }
    }
}

fn pick<'a, T>(source: &mut impl Source, items: &'a [T]) -> Result<&'a T> {
    let n = u32::try_from(items.len()).map_err(|_| Error::Generator("too many choices"))?;
    Ok(&items[below(source, n)? as usize])
}

/// How to build a random password.
// Each flag is one checkbox in the generator's settings; grouping them would only add indirection.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordSpec {
    /// Number of characters, 8 to 128.
    pub length: usize,
    /// Include `a-z`.
    pub lowercase: bool,
    /// Include `A-Z`.
    pub uppercase: bool,
    /// Include `0-9`.
    pub digits: bool,
    /// Include symbols.
    pub symbols: bool,
    /// Leave out look-alike characters (`0 O 1 l I |`).
    pub exclude_ambiguous: bool,
    /// Make sure every chosen class appears at least once.
    pub require_each: bool,
    /// Symbols to use instead of [`DEFAULT_SYMBOLS`]. ASCII, printable, no spaces.
    pub custom_symbols: Option<String>,
}

impl Default for PasswordSpec {
    fn default() -> Self {
        Self {
            length: 20,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
            exclude_ambiguous: false,
            require_each: true,
            custom_symbols: None,
        }
    }
}

impl PasswordSpec {
    /// The character classes this spec uses, each as a list of distinct characters.
    fn classes(&self) -> Result<Vec<Vec<char>>> {
        if !(MIN_LENGTH..=MAX_LENGTH).contains(&self.length) {
            return Err(Error::Generator("length must be between 8 and 128"));
        }
        let symbols = self.custom_symbols.as_deref().unwrap_or(DEFAULT_SYMBOLS);
        if self.symbols && !symbols.chars().all(|c| c.is_ascii_graphic()) {
            return Err(Error::Generator(
                "symbols must be printable ASCII without spaces",
            ));
        }
        let mut classes = Vec::new();
        for (enabled, set) in [
            (self.lowercase, LOWER),
            (self.uppercase, UPPER),
            (self.digits, DIGITS),
            (self.symbols, symbols),
        ] {
            if !enabled {
                continue;
            }
            let mut chars: Vec<char> = Vec::new();
            for c in set.chars() {
                if (self.exclude_ambiguous && AMBIGUOUS.contains(c)) || chars.contains(&c) {
                    continue;
                }
                chars.push(c);
            }
            if chars.is_empty() {
                return Err(Error::Generator("a chosen character class is empty"));
            }
            classes.push(chars);
        }
        if classes.is_empty() {
            return Err(Error::Generator("choose at least one kind of character"));
        }
        if self.require_each && classes.len() > self.length {
            return Err(Error::Generator(
                "the length is too short to include every kind",
            ));
        }
        Ok(classes)
    }

    /// Approximate strength in bits: `length * log2(alphabet size)`. Requiring every class lowers the true
    /// figure by a fraction of a bit, which this ignores.
    ///
    /// # Errors
    /// [`Error::Generator`] if the settings are invalid.
    pub fn entropy_bits(&self) -> Result<f64> {
        let classes = self.classes()?;
        let mut alphabet: Vec<char> = classes.into_iter().flatten().collect();
        alphabet.sort_unstable();
        alphabet.dedup();
        #[allow(clippy::cast_precision_loss)]
        Ok(self.length as f64 * (alphabet.len() as f64).log2())
    }
}

/// Generates a random password.
///
/// # Errors
/// [`Error::Generator`] for invalid settings, [`Error::Rng`] if the system generator fails.
pub fn generate_password(spec: &PasswordSpec) -> Result<Secret> {
    generate_password_with(&mut OsSource::new(), spec)
}

pub(crate) fn generate_password_with(
    source: &mut impl Source,
    spec: &PasswordSpec,
) -> Result<Secret> {
    let classes = spec.classes()?;
    let alphabet: Vec<char> = {
        let mut all: Vec<char> = classes.iter().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    for _ in 0..MAX_ATTEMPTS {
        let mut candidate = Zeroizing::new(String::with_capacity(spec.length));
        for _ in 0..spec.length {
            candidate.push(*pick(source, &alphabet)?);
        }
        if !spec.require_each
            || classes
                .iter()
                .all(|class| candidate.chars().any(|c| class.contains(&c)))
        {
            return Ok(Secret::new(candidate.as_str()));
        }
    }
    Err(Error::Generator(
        "could not satisfy the requirements; relax them or lengthen the password",
    ))
}

/// How to build a random passphrase from the EFF wordlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassphraseSpec {
    /// Number of words, 3 to 20.
    pub words: usize,
    /// Text placed between words (up to 8 characters).
    pub separator: String,
    /// Capitalise the first letter of each word.
    pub capitalize: bool,
    /// Add one random digit to the end of one random word (for sites that insist on a number).
    pub append_number: bool,
}

impl Default for PassphraseSpec {
    fn default() -> Self {
        Self {
            words: 6,
            separator: "-".to_owned(),
            capitalize: false,
            append_number: false,
        }
    }
}

impl PassphraseSpec {
    fn validate(&self) -> Result<()> {
        if !(MIN_WORDS..=MAX_WORDS).contains(&self.words) {
            return Err(Error::Generator(
                "the number of words must be between 3 and 20",
            ));
        }
        if self.separator.chars().count() > MAX_SEPARATOR_LEN {
            return Err(Error::Generator("the separator is too long"));
        }
        Ok(())
    }

    /// Approximate strength in bits: each word adds `log2(7776)` (about 12.9 bits); the optional number
    /// adds the choice of word and digit. The separator and capitalisation are fixed, so add nothing.
    ///
    /// # Errors
    /// [`Error::Generator`] if the settings are invalid.
    #[allow(clippy::cast_precision_loss)] // at most 20 words and 7,776 list entries: exact in an f64
    pub fn entropy_bits(&self) -> Result<f64> {
        self.validate()?;
        let words = self.words as f64;
        let mut bits = words * (wordlist().len() as f64).log2();
        if self.append_number {
            bits += words.log2() + 10f64.log2();
        }
        Ok(bits)
    }
}

/// Generates a random passphrase.
///
/// # Errors
/// [`Error::Generator`] for invalid settings, [`Error::Rng`] if the system generator fails.
pub fn generate_passphrase(spec: &PassphraseSpec) -> Result<Secret> {
    generate_passphrase_with(&mut OsSource::new(), spec)
}

pub(crate) fn generate_passphrase_with(
    source: &mut impl Source,
    spec: &PassphraseSpec,
) -> Result<Secret> {
    spec.validate()?;
    let list = wordlist();
    let number_at = if spec.append_number {
        let words = u32::try_from(spec.words).map_err(|_| Error::Generator("too many words"))?;
        Some(below(source, words)? as usize)
    } else {
        None
    };
    let mut out = Zeroizing::new(String::new());
    for index in 0..spec.words {
        if index > 0 {
            out.push_str(&spec.separator);
        }
        let word = *pick(source, list)?;
        if spec.capitalize {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        } else {
            out.push_str(word);
        }
        if number_at == Some(index) {
            out.push(char::from(
                b'0' + u8::try_from(below(source, 10)?).unwrap_or(0),
            ));
        }
    }
    Ok(Secret::new(out.as_str()))
}

/// A coarse label for a strength in bits, for a meter in the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    /// Under 40 bits: falls quickly to a determined attacker.
    VeryWeak,
    /// 40 to 59 bits.
    Weak,
    /// 60 to 79 bits.
    Fair,
    /// 80 to 99 bits.
    Strong,
    /// 100 bits or more.
    VeryStrong,
}

/// Maps a strength in bits to a [`Rating`]. Only meaningful for random passwords and passphrases made by
/// this module, where the bits are exact; it says nothing about human-chosen passwords.
#[must_use]
pub fn rate(bits: f64) -> Rating {
    match bits {
        b if b < 40.0 => Rating::VeryWeak,
        b if b < 60.0 => Rating::Weak,
        b if b < 80.0 => Rating::Fair,
        b if b < 100.0 => Rating::Strong,
        _ => Rating::VeryStrong,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    /// Plays back a fixed list of numbers, then errors.
    struct Script(std::collections::VecDeque<u32>);

    impl Script {
        fn new(values: &[u32]) -> Self {
            Self(values.iter().copied().collect())
        }
    }

    impl Source for Script {
        fn next_u32(&mut self) -> Result<u32> {
            self.0.pop_front().ok_or(Error::Rng)
        }
    }

    #[test]
    fn below_rejects_the_biased_tail() {
        // For n = 10 the usable range is 0..4_294_967_290; anything above would favour 0..=5.
        let mut source = Script::new(&[u32::MAX, u32::MAX - 4, 4_294_967_289]);
        assert_eq!(
            below(&mut source, 10).unwrap(),
            9,
            "the first two draws are rejected"
        );
        // Boundary: exactly `limit` is rejected, `limit - 1` is accepted.
        assert_eq!(below(&mut Script::new(&[4_294_967_290, 7]), 10).unwrap(), 7);
        assert_eq!(below(&mut Script::new(&[0]), 1).unwrap(), 0);
    }

    #[test]
    fn below_is_uniform() {
        let mut source = OsSource::new();
        let mut counts = [0u32; 6];
        for _ in 0..120_000 {
            counts[below(&mut source, 6).unwrap() as usize] += 1;
        }
        // Expected 20 000 each, standard deviation about 129; 800 is more than six deviations.
        for (face, count) in counts.iter().enumerate() {
            assert!(
                count.abs_diff(20_000) < 800,
                "face {face} came up {count} times"
            );
        }
    }

    #[test]
    fn default_password_meets_its_requirements() {
        let spec = PasswordSpec::default();
        for _ in 0..200 {
            let pw = generate_password(&spec).unwrap();
            let s = pw.expose();
            assert_eq!(s.chars().count(), 20);
            assert!(s.chars().any(|c| c.is_ascii_lowercase()));
            assert!(s.chars().any(|c| c.is_ascii_uppercase()));
            assert!(s.chars().any(|c| c.is_ascii_digit()));
            assert!(s.chars().any(|c| DEFAULT_SYMBOLS.contains(c)));
        }
    }

    #[test]
    fn character_choices_are_respected() {
        let digits_only = PasswordSpec {
            lowercase: false,
            uppercase: false,
            symbols: false,
            require_each: false,
            length: 40,
            ..PasswordSpec::default()
        };
        assert!(
            generate_password(&digits_only)
                .unwrap()
                .expose()
                .chars()
                .all(|c| c.is_ascii_digit())
        );

        let no_ambiguous = PasswordSpec {
            exclude_ambiguous: true,
            length: 128,
            ..PasswordSpec::default()
        };
        for _ in 0..50 {
            let pw = generate_password(&no_ambiguous).unwrap();
            assert!(!pw.expose().chars().any(|c| AMBIGUOUS.contains(c)));
        }

        let custom = PasswordSpec {
            lowercase: false,
            uppercase: false,
            digits: false,
            custom_symbols: Some("#@".to_owned()),
            length: 30,
            ..PasswordSpec::default()
        };
        assert!(
            generate_password(&custom)
                .unwrap()
                .expose()
                .chars()
                .all(|c| c == '#' || c == '@')
        );
    }

    #[test]
    fn invalid_settings_are_refused() {
        let bad = |change: fn(&mut PasswordSpec)| {
            let mut spec = PasswordSpec::default();
            change(&mut spec);
            assert!(
                matches!(generate_password(&spec), Err(Error::Generator(_))),
                "{spec:?}"
            );
        };
        bad(|s| s.length = 7);
        bad(|s| s.length = 129);
        bad(|s| {
            s.lowercase = false;
            s.uppercase = false;
            s.digits = false;
            s.symbols = false;
        });
        bad(|s| s.custom_symbols = Some("a b".to_owned()));
        bad(|s| s.custom_symbols = Some("é".to_owned()));
        bad(|s| s.custom_symbols = Some(String::new()));
    }

    #[test]
    fn require_each_is_uniform_over_valid_passwords() {
        // Lowercase + digits, length 8, both required. The valid strings are the 36^8 possibilities minus
        // those with no digit (26^8) or no lowercase letter (10^8). Counting the valid strings whose first
        // character is a digit gives an exact expectation:
        //     10 * (36^7 - 10^7) / (36^8 - 26^8 - 10^8) = 0.29996
        // The common shortcut (force one character per class at random positions, fill the rest) would
        // give 1/8 + 6/8 * 10/36 = 0.33333 instead, so this test tells the two apart.
        let spec = PasswordSpec {
            uppercase: false,
            symbols: false,
            length: 8,
            ..PasswordSpec::default()
        };
        let trials = 60_000;
        let mut digit_first = 0u32;
        for _ in 0..trials {
            if generate_password(&spec)
                .unwrap()
                .expose()
                .starts_with(|c: char| c.is_ascii_digit())
            {
                digit_first += 1;
            }
        }
        let share = f64::from(digit_first) / f64::from(trials);
        // Standard deviation is about 0.0019, so 0.008 is over four deviations from the exact value and
        // the shortcut's 0.3333 is seventeen deviations away.
        assert!(
            (share - 0.299_957).abs() < 0.008,
            "share of digits in position 0 was {share}"
        );
    }

    #[test]
    fn unsatisfiable_requirements_fail_instead_of_looping() {
        // One-symbol class with a length that makes "has a symbol" nearly impossible is still fine,
        // but zero attempts succeeding must return an error. A scripted source that only ever yields
        // the first lowercase letter never satisfies four classes.
        let mut always_zero = Script::new(&vec![0; 10_000 * 20]);
        let err = generate_password_with(&mut always_zero, &PasswordSpec::default()).unwrap_err();
        assert!(matches!(err, Error::Generator(_)));
    }

    #[test]
    fn entropy_matches_the_alphabet() {
        let all = PasswordSpec {
            length: 20,
            ..PasswordSpec::default()
        };
        let bits = all.entropy_bits().unwrap();
        // 26 + 26 + 10 + 26 symbols = 88 characters.
        assert!((bits - 20.0 * 88f64.log2()).abs() < 1e-9);
        let digits = PasswordSpec {
            lowercase: false,
            uppercase: false,
            symbols: false,
            length: 10,
            ..PasswordSpec::default()
        };
        assert!((digits.entropy_bits().unwrap() - 10.0 * 10f64.log2()).abs() < 1e-9);
    }

    #[test]
    fn wordlist_is_the_eff_large_list() {
        let list = wordlist();
        assert_eq!(list.len(), 7776);
        assert_eq!(list.iter().copied().collect::<HashSet<_>>().len(), 7776);
        assert_eq!((list[0], list[7775]), ("abacus", "zoom"));
        assert!(list.iter().all(|w| (3..=9).contains(&w.len())
            && w.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')));
    }

    #[test]
    fn passphrases_have_the_requested_shape() {
        let list: HashSet<&str> = wordlist().iter().copied().collect();
        let plain = generate_passphrase(&PassphraseSpec {
            separator: " ".into(),
            ..PassphraseSpec::default()
        })
        .unwrap();
        let words: Vec<&str> = plain.expose().split(' ').collect();
        assert_eq!(words.len(), 6);
        assert!(words.iter().all(|w| list.contains(w)));

        let fancy = generate_passphrase(&PassphraseSpec {
            words: 4,
            separator: "_".into(),
            capitalize: true,
            append_number: true,
        })
        .unwrap();
        let parts: Vec<&str> = fancy.expose().split('_').collect();
        assert_eq!(parts.len(), 4);
        assert!(
            parts
                .iter()
                .all(|p| p.chars().next().unwrap().is_uppercase())
        );
        let with_digit = parts
            .iter()
            .filter(|p| p.ends_with(|c: char| c.is_ascii_digit()))
            .count();
        assert_eq!(with_digit, 1, "exactly one word carries the number");
    }

    #[test]
    fn passphrase_words_are_uniform() {
        // Draw single words and check the first and last list entries each show up about equally often
        // (a smoke test for the sampling path; `below` is tested separately).
        let mut source = OsSource::new();
        let mut counts: HashMap<&str, u32> = HashMap::new();
        for _ in 0..77_760 {
            *counts
                .entry(pick(&mut source, wordlist()).unwrap())
                .or_default() += 1;
        }
        // Expected 10 per word; no word should be wildly over-represented.
        assert!(
            counts.values().all(|&c| c < 40),
            "a word appeared suspiciously often"
        );
        assert!(
            counts.len() > 7_500,
            "only {} distinct words appeared",
            counts.len()
        );
    }

    #[test]
    fn passphrase_entropy_and_validation() {
        let spec = PassphraseSpec::default();
        assert!((spec.entropy_bits().unwrap() - 6.0 * 7776f64.log2()).abs() < 1e-9);
        let with_number = PassphraseSpec {
            append_number: true,
            ..PassphraseSpec::default()
        };
        assert!(with_number.entropy_bits().unwrap() > spec.entropy_bits().unwrap());
        for bad in [
            PassphraseSpec {
                words: 2,
                ..PassphraseSpec::default()
            },
            PassphraseSpec {
                words: 21,
                ..PassphraseSpec::default()
            },
            PassphraseSpec {
                separator: "123456789".into(),
                ..PassphraseSpec::default()
            },
        ] {
            assert!(matches!(
                generate_passphrase(&bad),
                Err(Error::Generator(_))
            ));
        }
    }

    #[test]
    fn ratings_have_sensible_thresholds() {
        assert_eq!(rate(10.0), Rating::VeryWeak);
        assert_eq!(rate(45.0), Rating::Weak);
        assert_eq!(rate(77.5), Rating::Fair); // six words
        assert_eq!(rate(90.0), Rating::Strong);
        assert_eq!(rate(131.0), Rating::VeryStrong);
        assert!(Rating::Weak < Rating::Strong);
    }
}
