//! Feeds arbitrary bytes to the vault payload decoder. It must never panic or run away, and anything it
//! accepts must be a valid vault that re-encodes to a stable form.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_core::{Vault, search::{Filter, SearchIndex}};

fuzz_target!(|data: &[u8]| {
    let Ok(vault) = Vault::from_payload(data) else { return };
    vault.validate().expect("from_payload only returns valid vaults");

    // Encoding what was decoded works, and decoding that gives the same bytes again.
    let first = vault.to_payload().expect("a decoded vault can be encoded");
    let again = Vault::from_payload(&first).expect("an encoded vault can be decoded");
    let second = again.to_payload().expect("and encoded again");
    assert_eq!(&first[..], &second[..], "encoding must be stable");

    // Searching whatever came out must not panic either.
    let index = SearchIndex::build(&vault);
    let _ = index.query(&Filter { text: "a b".to_owned(), ..Filter::default() });
});
