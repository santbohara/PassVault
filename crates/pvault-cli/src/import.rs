//! `pvault import-kdbx`: converts a KeePass database into a new PassVault vault.

use std::{fs::File, io::Read, path::Path};

use vault_core::Session;
use vault_import::{KdbxKey, import_kdbx};
use vault_store::{Options, VaultFile};

use crate::{
    args::{self, Flag, option, switch},
    error::CliResult,
    input::{self, Passwords, read_keyfile},
    out::say,
    vault_cmds::{KDF_FLAGS, kdf_params, now},
};

/// The biggest KeePass file that will be read.
const MAX_KDBX_LEN: u64 = 256 * 1024 * 1024;

pub(crate) fn run(arguments: &[String]) -> CliResult {
    let flags: Vec<Flag> = [
        switch("password-stdin"),
        option("kdbx-keyfile"),
        switch("no-kdbx-password"),
        option("keyfile"),
    ]
    .into_iter()
    .chain(KDF_FLAGS)
    .collect();
    let parsed = args::parse(arguments, &flags)?;
    let [source, target] = parsed.exactly(&["keepass-file", "new-vault"])? else {
        unreachable!("checked by exactly")
    };
    let params = kdf_params(&parsed)?;

    // Stop before the slow part if the result could not be written.
    if Path::new(target).exists() {
        return Err(format!("{target} already exists; an import never overwrites a file").into());
    }

    let mut bytes = Vec::new();
    File::open(source)
        .and_then(|f| f.take(MAX_KDBX_LEN + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read {source}: {e}"))?;
    if bytes.len() as u64 > MAX_KDBX_LEN {
        return Err(format!("{source} is too large to import").into());
    }

    let passwords = Passwords::new(parsed.has("password-stdin"));
    let kdbx_password = if parsed.has("no-kdbx-password") {
        None
    } else {
        Some(passwords.ask("KeePass database password: ")?)
    };
    let kdbx_keyfile = parsed.value("kdbx-keyfile").map(read_keyfile).transpose()?;
    let key = KdbxKey {
        password: kdbx_password.as_ref().map(vault_core::Secret::expose),
        keyfile: kdbx_keyfile.as_ref().map(vault_core::SecretBytes::expose),
    };
    let imported = import_kdbx(&bytes, &key, now()).map_err(|e| format!("{source}: {e}"))?;
    say(&imported.report.to_string())?;

    let keyfile = parsed.value("keyfile").map(read_keyfile).transpose()?;
    let new_password = passwords.ask_new("New PassVault master password: ")?;
    let credentials = input::credentials(&new_password, keyfile.as_ref());
    let entries = imported.vault.entries().len();
    let mut session =
        Session::create(imported.vault, &credentials, params).map_err(|e| e.to_string())?;
    VaultFile::create_session(Path::new(target), &mut session, Options::default())
        .map_err(|e| format!("{target}: {e}"))?;
    say(&format!("created {target} with {entries} entries\n"))?;
    Ok(())
}
