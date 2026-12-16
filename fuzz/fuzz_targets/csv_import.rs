//! Reads arbitrary bytes as a CSV file and imports it, both with the columns the reader guesses and
//! with columns chosen from the input itself. Reading must never panic; an import that succeeds must
//! give a valid vault whose report adds up, and the same table must import the same way twice.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_import::{CsvField, CsvTable};

fuzz_target!(|data: &[u8]| {
    let Ok(table) = CsvTable::parse(data) else { return };

    // Whatever was read can be described and previewed.
    let headers = table.headers();
    assert_eq!(headers.len(), table.columns());
    for column in 0..table.columns() {
        let _ = table.sample(column);
    }
    let _ = table.ragged_rows();

    // The guess has one choice per column, and every guess can be imported or refused politely.
    let guessed = table.guess_mapping();
    assert_eq!(guessed.len(), table.columns());

    // A mapping taken from the input: the first bytes pick a field for each column.
    let chosen: Vec<CsvField> = (0..table.columns())
        .map(|i| CsvField::ALL[usize::from(data.get(i).copied().unwrap_or(0)) % CsvField::ALL.len()])
        .collect();

    for mapping in [&guessed, &chosen] {
        if let Ok(done) = table.import(mapping, 1_700_000_000) {
            let (vault, report) = (&done.vault, &done.report);
            vault.validate().expect("the result is valid");
            assert_eq!(report.entries, vault.entries().len());
            assert_eq!(report.groups + 1, vault.groups().len(), "every group but the root is counted");
            assert!(report.entries + report.blank_rows + report.skipped.len() <= table.rows());
            vault.to_payload().expect("the result can be stored");
            let again = table.import(mapping, 1_700_000_000).expect("the same input imports again");
            assert_eq!(again.report, done.report);
        }
    }
});
