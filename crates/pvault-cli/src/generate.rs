//! `pvault gen`: random passwords and passphrases.

use vault_core::generator::{self, PassphraseSpec, PasswordSpec, Rating};

use crate::{
    args::{self, Flag, option, switch},
    error::{CliError, CliResult},
    out::{note, say},
};

pub(crate) const FLAGS: &[Flag] = &[
    option("length"),
    switch("no-lower"),
    switch("no-upper"),
    switch("no-digits"),
    switch("no-symbols"),
    switch("exclude-ambiguous"),
    option("symbols"),
    switch("passphrase"),
    option("words"),
    option("separator"),
    switch("capitalize"),
    switch("number"),
    option("count"),
];

const MAX_COUNT: usize = 100;

pub(crate) fn run(arguments: &[String]) -> CliResult {
    let parsed = args::parse(arguments, FLAGS)?;
    parsed.exactly(&[])?;
    let count = parsed.number::<usize>("count")?.unwrap_or(1);
    if !(1..=MAX_COUNT).contains(&count) {
        return Err(CliError::Usage(format!(
            "--count must be between 1 and {MAX_COUNT}"
        )));
    }

    let passphrase = parsed.has("passphrase");
    let password_only = [
        "length",
        "no-lower",
        "no-upper",
        "no-digits",
        "no-symbols",
        "exclude-ambiguous",
        "symbols",
    ];
    let phrase_only = ["words", "separator", "capitalize", "number"];
    let wrong_kind = if passphrase {
        &password_only[..]
    } else {
        &phrase_only[..]
    };
    if let Some(flag) = wrong_kind.iter().find(|f| parsed.has(f)) {
        return Err(CliError::Usage(if passphrase {
            format!("--{flag} applies to passwords, not passphrases")
        } else {
            format!("--{flag} applies to passphrases; add --passphrase")
        }));
    }

    let (bits, mut lines) = if passphrase {
        let defaults = PassphraseSpec::default();
        let spec = PassphraseSpec {
            words: parsed.number("words")?.unwrap_or(defaults.words),
            separator: parsed
                .value("separator")
                .map_or(defaults.separator, str::to_owned),
            capitalize: parsed.has("capitalize"),
            append_number: parsed.has("number"),
        };
        let bits = spec.entropy_bits().map_err(|e| e.to_string())?;
        let lines = (0..count)
            .map(|_| generator::generate_passphrase(&spec).map(|s| s.expose().to_owned()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        (bits, lines)
    } else {
        let defaults = PasswordSpec::default();
        let spec = PasswordSpec {
            length: parsed.number("length")?.unwrap_or(defaults.length),
            lowercase: !parsed.has("no-lower"),
            uppercase: !parsed.has("no-upper"),
            digits: !parsed.has("no-digits"),
            symbols: !parsed.has("no-symbols"),
            exclude_ambiguous: parsed.has("exclude-ambiguous"),
            custom_symbols: parsed.value("symbols").map(str::to_owned),
            ..defaults
        };
        let bits = spec.entropy_bits().map_err(|e| e.to_string())?;
        let lines = (0..count)
            .map(|_| generator::generate_password(&spec).map(|s| s.expose().to_owned()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        (bits, lines)
    };

    let mut text = lines.join("\n");
    text.push('\n');
    say(&text)?;
    // The generated text must not outlive this function in memory more than it has to.
    for line in &mut lines {
        line.clear();
    }
    note(&format!(
        "about {bits:.0} bits of strength ({})\n",
        rating_name(generator::rate(bits))
    ));
    Ok(())
}

fn rating_name(rating: Rating) -> &'static str {
    match rating {
        Rating::VeryWeak => "very weak",
        Rating::Weak => "weak",
        Rating::Fair => "fair",
        Rating::Strong => "strong",
        Rating::VeryStrong => "very strong",
    }
}
