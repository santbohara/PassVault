//! CSV import: what each program's export looks like, the quirks of the format, and the refusals.
//! Every name, address and password here is invented.

// A failing test should fail loudly, helpers included.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Long tests that walk one file through many checks read better as one piece.
#![allow(clippy::too_many_lines)]

use vault_core::{Entry, Vault};
use vault_import::{CsvField, CsvImported, CsvTable, Error, MAX_CSV_LEN};

const NOW: i64 = 1_800_000_000;

use CsvField::{Custom, Group, Notes, Password, Skip, Title, Totp, Url, Username};

fn table(text: &str) -> CsvTable {
    CsvTable::parse(text.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
}

/// Imports with the mapping the table guesses for itself.
fn import(text: &str) -> CsvImported {
    let t = table(text);
    t.import(&t.guess_mapping(), NOW)
        .unwrap_or_else(|e| panic!("{e}"))
}

fn entry<'a>(vault: &'a Vault, title: &str) -> &'a Entry {
    let matches: Vec<_> = vault
        .entries()
        .iter()
        .filter(|e| e.fields.title == title)
        .collect();
    assert_eq!(matches.len(), 1, "expected one entry titled {title:?}");
    matches[0]
}

fn group_of(vault: &Vault, entry: &Entry) -> String {
    vault.group_path(entry.group).join("/")
}

#[test]
fn a_browser_export_is_recognised_and_imported() {
    // The layout Chrome and Edge write.
    let text = "name,url,username,password,note\r\n\
                Example,https://example.com/login,ann,pw-one,first note\r\n\
                Mail,https://mail.test,ann@mail.test,pw-two,\r\n";
    let t = table(text);
    assert_eq!(t.columns(), 5);
    assert_eq!(t.rows(), 2);
    assert_eq!(
        t.guess_mapping(),
        [Title, Url, Username, Password, Notes],
        "a known heading is understood without being told"
    );

    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    assert_eq!(done.report.entries, 2);
    assert_eq!(done.report.groups, 0);
    let example = entry(&done.vault, "Example");
    assert_eq!(example.fields.url, "https://example.com/login");
    assert_eq!(example.fields.username, "ann");
    assert_eq!(example.fields.password.expose(), "pw-one");
    assert_eq!(example.fields.notes, "first note");
    assert_eq!(example.created_at, NOW);
    assert_eq!(entry(&done.vault, "Mail").fields.notes, "");
}

#[test]
fn a_firefox_export_without_titles_names_entries_after_their_site() {
    let text = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\
                \"https://www.example.org/signin?next=1\",\"bob\",\"pw\",,\"https://www.example.org\",\"{1234}\",1,2,3\n\
                \"\",\"carol\",\"pw2\",,,\"{5678}\",1,2,3\n";
    let t = table(text);
    let mapping = t.guess_mapping();
    assert_eq!(&mapping[..3], [Url, Username, Password]);
    assert!(
        mapping[3..].iter().all(|f| *f == Skip),
        "the program's own bookkeeping is not imported: {mapping:?}"
    );

    let done = t.import(&mapping, NOW).unwrap();
    assert_eq!(done.report.titles_filled, 2);
    assert_eq!(entry(&done.vault, "www.example.org").fields.username, "bob");
    // No address either: the user name is all there is.
    assert_eq!(entry(&done.vault, "carol").fields.password.expose(), "pw2");
    assert!(done.report.skipped_columns.contains(&"guid".to_owned()));
}

#[test]
fn a_bitwarden_export_keeps_folders_and_one_time_codes() {
    let text = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
                Work/Cloud,1,login,Console,\"two\nlines\",,0,https://console.test,dev,pw-cloud,JBSWY3DPEHPK3PXP\n\
                Work,,login,Wiki,,,0,https://wiki.test,dev,pw-wiki,\n\
                ,,login,Loose,,,0,,me,pw-loose,\n";
    let t = table(text);
    assert_eq!(
        t.guess_mapping(),
        [
            Group, Skip, Skip, Title, Notes, Skip, Skip, Url, Username, Password, Totp
        ],
        "an empty unknown column is skipped, not kept"
    );
    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    assert_eq!(done.report.entries, 3);
    assert_eq!(done.report.groups, 2);
    assert_eq!(done.report.totp, 1);

    let console = entry(&done.vault, "Console");
    assert_eq!(group_of(&done.vault, console), "Work/Cloud");
    assert_eq!(console.fields.notes, "two\nlines");
    assert!(
        console.fields.totp.is_some(),
        "a plain base32 secret becomes a working generator"
    );
    assert_eq!(group_of(&done.vault, entry(&done.vault, "Wiki")), "Work");
    assert_eq!(group_of(&done.vault, entry(&done.vault, "Loose")), "");
}

#[test]
fn a_keepassxc_export_drops_the_root_group_it_puts_in_front() {
    let text = "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\
                \"Root\",\"Top\",\"u\",\"p\",\"\",\"\",\"\",\"0\",\"2020-01-01 00:00:00\",\"2020-01-01 00:00:00\"\n\
                \"Root/Banking\",\"Bank\",\"u\",\"p\",\"\",\"\",\"otpauth://totp/Bank:u?secret=JBSWY3DPEHPK3PXP&issuer=Bank\",\"0\",\"\",\"\"\n";
    let done = import(text);
    assert!(done.report.root_left_out);
    assert_eq!(done.report.groups, 1);
    assert_eq!(group_of(&done.vault, entry(&done.vault, "Top")), "");
    assert_eq!(group_of(&done.vault, entry(&done.vault, "Bank")), "Banking");
    let totp = entry(&done.vault, "Bank").fields.totp.as_ref().unwrap();
    assert_eq!(totp.issuer, "Bank");
}

#[test]
fn a_group_really_named_root_is_kept_when_others_exist() {
    let text = "Group,Title,Password\nRoot,A,1\nWork,B,2\n";
    let done = import(text);
    assert!(!done.report.root_left_out);
    assert_eq!(done.report.groups, 2);
    assert_eq!(group_of(&done.vault, entry(&done.vault, "A")), "Root");
}

#[test]
fn quotes_commas_and_line_breaks_inside_a_value_survive() {
    let text = "title,password,notes\r\n\
                \"Smith, Anna\",\"pa\"\"ss,word\",\"line one\r\nline two\"\r\n\
                plain,\"\",\"say \"\"hi\"\"\"\r\n";
    let done = import(text);
    let anna = entry(&done.vault, "Smith, Anna");
    assert_eq!(anna.fields.password.expose(), "pa\"ss,word");
    assert_eq!(anna.fields.notes, "line one\r\nline two");
    assert_eq!(entry(&done.vault, "plain").fields.notes, "say \"hi\"");
}

#[test]
fn other_separators_and_a_byte_order_mark_are_understood() {
    let with_semicolons = "\u{feff}title;username;password\nA;x;1\nB;y;2\n";
    let t = CsvTable::parse(with_semicolons.as_bytes()).unwrap();
    assert_eq!(t.columns(), 3);
    assert_eq!(t.headers(), ["title", "username", "password"]);

    let with_tabs = "title\tusername\tpassword\nA\tx\t1\n";
    assert_eq!(table(with_tabs).columns(), 3);

    // A comma inside quotes does not make a semicolon file a comma file.
    let tricky = "title;note;password\n\"a,b,c\";\"d,e\";1\n";
    assert_eq!(table(tricky).columns(), 3);

    // The mark is not part of the first heading.
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(b"name,password\nA,1\n");
    assert_eq!(CsvTable::parse(&with_bom).unwrap().headers()[0], "name");
}

#[test]
fn rows_that_are_too_short_or_too_long_are_handled() {
    let text = "title,username,password\n\
                short\n\
                \n\
                full,u,p\n\
                long,u,p,extra,more\n\
                ,,\n";
    let t = table(text);
    // The empty line is not a row; the row of three empty cells is.
    assert_eq!(t.rows(), 4);
    assert_eq!(t.ragged_rows(), 1);
    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    assert_eq!(done.report.entries, 3);
    assert_eq!(done.report.blank_rows, 1);
    assert_eq!(done.report.ragged_rows, 1);
    assert_eq!(entry(&done.vault, "short").fields.password.expose(), "");
    assert_eq!(entry(&done.vault, "long").fields.password.expose(), "p");
}

#[test]
fn unknown_columns_are_kept_as_custom_fields_and_empty_ones_are_not() {
    let text = "name,password,Security Question,Empty One,Security Question\n\
                Site,pw,first pet?,,second pet?\n";
    let t = table(text);
    assert_eq!(t.guess_mapping(), [Title, Password, Custom, Skip, Custom]);
    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    let site = entry(&done.vault, "Site");
    let names: Vec<_> = site.fields.custom.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Security Question", "Security Question (2)"]);
    assert_eq!(site.fields.custom[0].value.expose(), "first pet?");
    assert_eq!(done.report.custom_columns.len(), 2);
    assert_eq!(done.report.skipped_columns, ["Empty One"]);
}

#[test]
fn two_columns_for_one_field_keep_the_second_as_a_custom_field() {
    let text = "name,title,password\nfirst,second,pw\n";
    let t = table(text);
    assert_eq!(t.guess_mapping(), [Title, Custom, Password]);
    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    let e = entry(&done.vault, "first");
    assert_eq!(e.fields.custom[0].name, "title");
    assert_eq!(e.fields.custom[0].value.expose(), "second");

    // The same when the person picks it.
    let done = t.import(&[Title, Title, Password], NOW).unwrap();
    assert_eq!(done.report.custom_columns, ["title"]);
}

#[test]
fn the_person_can_choose_the_columns_themselves() {
    let text = "a,b,c\nSite,me,secret\n";
    let t = table(text);
    // Nothing is recognised, so everything is kept as a custom field until told otherwise.
    assert_eq!(t.guess_mapping(), [Custom, Custom, Custom]);
    let done = t.import(&[Title, Username, Password], NOW).unwrap();
    let e = entry(&done.vault, "Site");
    assert_eq!(e.fields.username, "me");
    assert_eq!(e.fields.password.expose(), "secret");
    assert!(e.fields.custom.is_empty());
}

#[test]
fn values_are_trimmed_except_passwords_and_notes() {
    let text = "title,username,url,password,notes,tags\n\
                \"  Spaced  \",\"  me \",\" https://x.test \",\" pw \",\" note \",\" a , b;c ,, A \"\n";
    let done = import(text);
    let e = entry(&done.vault, "Spaced");
    assert_eq!(e.fields.username, "me");
    assert_eq!(e.fields.url, "https://x.test");
    assert_eq!(
        e.fields.password.expose(),
        " pw ",
        "a password is kept exactly"
    );
    assert_eq!(e.fields.notes, " note ");
    // "A" repeats "a" apart from case: PassVault keeps one.
    assert_eq!(e.fields.tags, ["a", "b", "c"]);
    assert_eq!(done.report.tags_adjusted, 1);
}

#[test]
fn a_one_time_password_that_cannot_be_used_is_kept_as_text() {
    let text = "title,password,totp\nGood,1,JBSWY3DPEHPK3PXP\nBad,2,not base32 at all!\n";
    let done = import(text);
    assert_eq!(done.report.totp, 1);
    assert_eq!(done.report.totp_kept_as_text, 1);
    let bad = entry(&done.vault, "Bad");
    assert!(bad.fields.totp.is_none());
    assert_eq!(bad.fields.custom[0].name, "One-time password");
    assert_eq!(bad.fields.custom[0].value.expose(), "not base32 at all!");
}

#[test]
fn groups_are_shared_between_entries_whatever_the_case() {
    let text = "group,title,password\nWork\\Cloud,A,1\nwork/cloud,B,2\nWork,C,3\n";
    let done = import(text);
    assert_eq!(done.report.groups, 2, "Work and Work/Cloud");
    assert_eq!(
        group_of(&done.vault, entry(&done.vault, "B")),
        "Work/Cloud",
        "the first spelling names the group"
    );
}

#[test]
fn an_entry_that_does_not_fit_is_reported_and_the_rest_still_import() {
    let huge = "x".repeat(70_000);
    let long_title = "t".repeat(3_000);
    let text = format!("title,password\nOk,1\nBig,{huge}\n{long_title},2\n");
    let done = import(&text);
    assert_eq!(done.report.entries, 2);
    assert_eq!(done.report.skipped.len(), 1);
    assert!(done.report.skipped[0].what.starts_with("row 3 (\"Big\""));
    let shown = done.report.to_string();
    assert!(shown.contains("could not be imported"), "{shown}");
    assert!(
        !shown.contains(&huge),
        "the report never repeats a password"
    );
    // A long title is shortened, not refused.
    assert!(
        done.vault
            .entries()
            .iter()
            .any(|e| e.fields.title.len() == 1024)
    );
}

#[test]
fn the_report_says_what_happened() {
    let text = "folder,name,password,Extra Thing,guid\nA/B,One,1,x,g1\n,,,,\n";
    let done = import(text);
    let shown = done.report.to_string();
    assert!(shown.starts_with("CSV file\n"), "{shown}");
    assert!(shown.contains("1 entry and 2 groups"), "{shown}");
    assert!(shown.contains("1 empty row left out"), "{shown}");
    assert!(
        shown.contains("kept as custom fields: Extra Thing"),
        "{shown}"
    );
    assert!(shown.contains("not imported: guid"), "{shown}");
}

#[test]
fn files_that_are_not_csv_are_refused_with_a_reason() {
    // Not UTF-8 (a spreadsheet's "CSV (ANSI)" is often like this).
    assert!(matches!(
        CsvTable::parse(b"name,password\nCaf\xe9,1\n"),
        Err(Error::NotText)
    ));
    // A quote that never closes would swallow the rest of the file into one value.
    assert!(matches!(
        CsvTable::parse(b"name,password\n\"Open,1\nB,2\n"),
        Err(Error::NotCsv(_))
    ));
    assert!(matches!(CsvTable::parse(b""), Err(Error::EmptyCsv)));
    assert!(matches!(CsvTable::parse(b"\n\n"), Err(Error::EmptyCsv)));
    assert!(matches!(
        CsvTable::parse(b"name,password\n"),
        Err(Error::EmptyCsv)
    ));
    assert!(matches!(
        CsvTable::parse(&vec![b'a'; MAX_CSV_LEN + 1]),
        Err(Error::TooLarge)
    ));

    let columns = (0..300)
        .map(|i| format!("c{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let rows = format!("{columns}\n{columns}\n");
    // Beyond 256 columns the rest are not read; the heading itself is cut there.
    assert_eq!(table(&rows).columns(), 256);
}

#[test]
fn the_choices_must_make_sense() {
    let t = table("name,password\nA,1\n");
    assert!(matches!(t.import(&[Title], NOW), Err(Error::NotCsv(_)),));
    assert!(matches!(
        t.import(&[Skip, Skip], NOW),
        Err(Error::NothingChosen)
    ));
    // Everything chosen is empty in every row.
    let t = table("name,password\n,\n,\n");
    assert!(matches!(
        t.import(&[Title, Password], NOW),
        Err(Error::EmptyCsv)
    ));
}

#[test]
fn a_sample_shows_the_first_value_but_the_table_never_prints_its_contents() {
    let t = table("name,password\n,\nSite,hunter2-secret\n");
    assert_eq!(t.sample(0), "Site", "empty cells are passed over");
    assert_eq!(
        t.sample(1),
        "hunter2-secret",
        "the caller decides what to show"
    );
    assert_eq!(t.sample(5), "");
    let debug = format!("{t:?}");
    assert!(!debug.contains("hunter2"), "{debug}");
    assert!(debug.contains("columns"), "{debug}");
}

#[test]
fn a_large_export_imports_in_a_moment() {
    use std::fmt::Write as _;
    let mut text = String::from("folder,name,url,username,password,note\n");
    for i in 0..30_000 {
        writeln!(
            text,
            "Group {}/Sub {},Site {i},https://site{i}.test,user{i},\"pw {i}, with a comma\",note {i}",
            i % 200,
            i % 7
        )
        .unwrap();
    }
    let started = std::time::Instant::now();
    let t = table(&text);
    let done = t.import(&t.guess_mapping(), NOW).unwrap();
    assert_eq!(done.report.entries, 30_000);
    assert_eq!(done.report.groups, 200 + 200 * 7);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?} for 30,000 rows",
        started.elapsed()
    );
}

#[test]
fn damaged_input_never_panics() {
    // A small deterministic generator: the same inputs every run.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let pieces: [&[u8]; 12] = [
        b"name",
        b",",
        b";",
        b"\t",
        b"\"",
        b"\"\"",
        b"\r\n",
        b"\n",
        b"\r",
        b" ",
        b"\xef\xbb\xbf",
        b"x",
    ];
    for _ in 0..3000 {
        let mut bytes = Vec::new();
        for _ in 0..(next() % 60) {
            bytes.extend_from_slice(pieces[(next() % 12) as usize]);
        }
        if let Ok(t) = CsvTable::parse(&bytes) {
            let mapping = t.guess_mapping();
            let _ = t.import(&mapping, NOW);
            let _ = t.headers();
            let _ = t.sample(0);
            let _ = t.ragged_rows();
        }
        // Raw bytes too, which are mostly not UTF-8.
        let raw: Vec<u8> = (0..(next() % 40))
            .map(|_| u8::try_from(next() % 256).unwrap())
            .collect();
        let _ = CsvTable::parse(&raw);
    }
}
