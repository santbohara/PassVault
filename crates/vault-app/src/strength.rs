//! How strong a human-chosen password is.
//!
//! The generator in `vault-core` knows exactly how strong its own output is, but a password someone typed
//! can only be estimated. We use zxcvbn, which looks for common words, keyboard patterns, dates and
//! repeats rather than just counting character classes.

use zxcvbn::{Score, zxcvbn};

/// The meter's scale: -1 for nothing typed, then 0 (very weak) to 4 (very strong).
pub type Rating = i32;

/// zxcvbn is slow on very long input and gains nothing from it, so only this many characters are looked at.
const MAX_CHARS: usize = 100;

/// Rates a typed password. `context` is text that makes a password easy to guess (a vault name, a user
/// name) and is penalised if it appears in the password.
#[must_use]
pub fn rate(password: &str, context: &[&str]) -> Rating {
    if password.is_empty() {
        return -1;
    }
    let trimmed: String = password.chars().take(MAX_CHARS).collect();
    match zxcvbn(&trimmed, context).score() {
        Score::Zero => 0,
        Score::One => 1,
        Score::Two => 2,
        Score::Three => 3,
        _ => 4,
    }
}

/// The word under the meter.
#[must_use]
pub fn label(rating: Rating) -> &'static str {
    match rating {
        0 => "Very weak",
        1 => "Weak",
        2 => "Fair",
        3 => "Strong",
        4 => "Very strong",
        _ => "",
    }
}

/// A hint for what to do about a weak master password (shown on the create form).
#[must_use]
pub fn advice(rating: Rating) -> &'static str {
    match rating {
        -1 => "Use a long passphrase: four or more unrelated words.",
        0 | 1 => "Too easy to guess. Try four or more unrelated words.",
        2 => "Add another word to make it strong.",
        3 => "Good. One more word would make it very strong.",
        _ => "Excellent.",
    }
}

/// The wording for the generator's meter, from the exact number of bits.
#[must_use]
pub fn from_bits(bits: f64) -> (Rating, String) {
    use vault_core::generator::{Rating as R, rate};
    let rating = match rate(bits) {
        R::VeryWeak => 0,
        R::Weak => 1,
        R::Fair => 2,
        R::Strong => 3,
        R::VeryStrong => 4,
    };
    (rating, format!("{} · {bits:.0} bits", label(rating)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_no_rating() {
        assert_eq!(rate("", &[]), -1);
        assert_eq!(label(-1), "");
    }

    #[test]
    fn common_passwords_are_very_weak() {
        assert_eq!(rate("password", &[]), 0);
        assert_eq!(rate("123456", &[]), 0);
        assert!(rate("qwertyuiop", &[]) <= 1);
    }

    #[test]
    fn long_random_looking_text_is_very_strong() {
        assert_eq!(rate("tr0ub4dor-pelican-quartz-lantern-mosaic", &[]), 4);
        assert_eq!(rate("Zt4$kN8@wQe1-Vb6yH", &[]), 4);
    }

    #[test]
    fn context_words_are_penalised() {
        let plain = rate("MyVaultName2026", &[]);
        let aware = rate("MyVaultName2026", &["MyVaultName"]);
        assert!(aware <= plain);
    }

    #[test]
    fn very_long_input_is_fast_and_does_not_panic() {
        let long = "a".repeat(100_000);
        let start = std::time::Instant::now();
        let _ = rate(&long, &[]);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn bits_map_to_labels() {
        assert_eq!(from_bits(30.0).0, 0);
        assert_eq!(from_bits(70.0).0, 2);
        let (r, text) = from_bits(128.0);
        assert_eq!(r, 4);
        assert_eq!(text, "Very strong · 128 bits");
    }

    #[test]
    fn every_rating_has_words() {
        for r in -1..=4 {
            assert!(!advice(r).is_empty());
        }
    }
}
