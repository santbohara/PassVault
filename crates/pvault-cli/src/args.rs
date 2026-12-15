//! A small, strict argument parser. No dependencies; it rejects anything it does not recognise.

use std::{collections::HashMap, str::FromStr};

/// The command line is wrong (an unknown option, a missing value, the wrong number of arguments).
#[derive(Debug)]
pub(crate) struct UsageError(pub(crate) String);

/// A flag a command accepts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Flag {
    pub(crate) name: &'static str,
    pub(crate) takes_value: bool,
}

/// A flag with no value, like `--reveal`.
pub(crate) const fn switch(name: &'static str) -> Flag {
    Flag {
        name,
        takes_value: false,
    }
}

/// A flag followed by a value, like `--length 24` or `--length=24`.
pub(crate) const fn option(name: &'static str) -> Flag {
    Flag {
        name,
        takes_value: true,
    }
}

/// Arguments after parsing.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    positional: Vec<String>,
    given: HashMap<&'static str, Option<String>>,
}

pub(crate) fn parse(args: &[String], spec: &[Flag]) -> Result<Parsed, UsageError> {
    let mut parsed = Parsed::default();
    let mut iter = args.iter();
    let mut flags_ended = false;
    while let Some(arg) = iter.next() {
        if flags_ended || !arg.starts_with("--") {
            parsed.positional.push(arg.clone());
            continue;
        }
        if arg == "--" {
            flags_ended = true;
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let flag = spec
            .iter()
            .find(|f| format!("--{}", f.name) == name)
            .ok_or_else(|| UsageError(format!("unknown option {name}")))?;
        let value = match (flag.takes_value, inline) {
            (true, Some(value)) => Some(value),
            (true, None) => Some(
                iter.next()
                    .ok_or_else(|| UsageError(format!("{name} needs a value")))?
                    .clone(),
            ),
            (false, None) => None,
            (false, Some(_)) => return Err(UsageError(format!("{name} does not take a value"))),
        };
        if parsed.given.insert(flag.name, value).is_some() {
            return Err(UsageError(format!("{name} was given more than once")));
        }
    }
    Ok(parsed)
}

impl Parsed {
    pub(crate) fn has(&self, name: &str) -> bool {
        self.given.contains_key(name)
    }

    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.given.get(name).and_then(|v| v.as_deref())
    }

    pub(crate) fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>, UsageError> {
        self.value(name)
            .map(|text| {
                text.trim()
                    .parse()
                    .map_err(|_| UsageError(format!("--{name} needs a whole number, not {text:?}")))
            })
            .transpose()
    }

    /// Exactly `names.len()` positional arguments.
    pub(crate) fn exactly(&self, names: &[&str]) -> Result<&[String], UsageError> {
        if self.positional.len() == names.len() {
            return Ok(&self.positional);
        }
        let expected: Vec<String> = names.iter().map(|n| format!("<{n}>")).collect();
        Err(UsageError(format!(
            "expected {}, got {} argument(s)",
            if expected.is_empty() {
                "no arguments".to_owned()
            } else {
                expected.join(" ")
            },
            self.positional.len()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &[Flag] = &[switch("reveal"), option("length"), option("separator")];

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_flags_values_and_positionals_in_any_order() {
        let p = parse(
            &args(&[
                "a.pvault",
                "--length",
                "24",
                "--reveal",
                "title",
                "--separator=-",
            ]),
            SPEC,
        )
        .unwrap();
        assert_eq!(
            p.exactly(&["file", "title"]).unwrap(),
            ["a.pvault", "title"]
        );
        assert!(p.has("reveal"));
        assert_eq!(p.number::<usize>("length").unwrap(), Some(24));
        assert_eq!(p.value("separator"), Some("-"));
        assert!(!parse(&args(&[]), SPEC).unwrap().has("reveal"));
    }

    #[test]
    fn a_value_may_look_like_a_flag_or_be_a_dash() {
        let p = parse(&args(&["--separator", "-", "--length", "-5"]), SPEC).unwrap();
        assert_eq!(p.value("separator"), Some("-"));
        assert_eq!(p.value("length"), Some("-5"));
        assert!(p.number::<usize>("length").is_err());
        let p = parse(&args(&["--", "--reveal", "-x"]), SPEC).unwrap();
        assert_eq!(
            p.exactly(&["a", "b"]).unwrap(),
            ["--reveal", "-x"],
            "after -- everything is positional"
        );
        assert!(!p.has("reveal"));
    }

    #[test]
    fn rejects_mistakes_instead_of_guessing() {
        assert!(
            parse(&args(&["--lenght", "3"]), SPEC)
                .unwrap_err()
                .0
                .contains("unknown option --lenght")
        );
        assert!(
            parse(&args(&["--length"]), SPEC)
                .unwrap_err()
                .0
                .contains("needs a value")
        );
        assert!(
            parse(&args(&["--reveal=yes"]), SPEC)
                .unwrap_err()
                .0
                .contains("does not take a value")
        );
        assert!(
            parse(&args(&["--length", "1", "--length", "2"]), SPEC)
                .unwrap_err()
                .0
                .contains("more than once")
        );
        let p = parse(&args(&["--length", "many"]), SPEC).unwrap();
        assert!(
            p.number::<usize>("length")
                .unwrap_err()
                .0
                .contains("whole number")
        );
        let p = parse(&args(&["one"]), SPEC).unwrap();
        assert!(
            p.exactly(&["file", "title"])
                .unwrap_err()
                .0
                .contains("<file> <title>")
        );
        assert!(p.exactly(&[]).unwrap_err().0.contains("no arguments"));
    }
}
