//! `pvault`: a tiny headless helper for PassVault.
//!
//! * `pvault selftest`: runs a full create / unlock / tamper-detect cycle in memory. It touches no
//!   files and no network, which is exactly what the CI "no network" test relies on.
//! * `pvault inspect <file>`: prints the non-secret header of a vault file. It never asks for a
//!   password and never decrypts anything.

use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    process::ExitCode,
};

use vault_core::{
    Error,
    format::{self, HEADER_LEN, MAX_PAYLOAD_LEN},
    kdf::KdfParams,
};

const USAGE: &str = "\
pvault: headless PassVault helper

USAGE:
    pvault selftest          Run an in-memory encrypt/decrypt self-test
    pvault inspect <FILE>    Show the (non-secret) header of a vault file
    pvault --version         Print the version
    pvault --help            Print this help
";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let result = match (args.next().as_deref(), args.next(), args.next()) {
        (Some("selftest"), None, None) => selftest(),
        (Some("inspect"), Some(path), None) => inspect(&path),
        (Some("--version" | "-V"), None, None) => {
            say(&format!("pvault {}\n", env!("CARGO_PKG_VERSION")))
        }
        (Some("--help" | "-h"), None, None) => say(USAGE),
        _ => {
            let _ = io::stderr().write_all(USAGE.as_bytes());
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "pvault: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn say(text: &str) -> Result<(), String> {
    io::stdout()
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())
}

fn selftest() -> Result<(), String> {
    fn fail(what: &str, e: impl std::fmt::Display) -> String {
        format!("selftest failed: {what}: {e}")
    }

    let params = KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1)
        .map_err(|e| fail("parameters", e))?;
    let payload = b"pvault selftest payload";

    let (master, file) = format::create(b"selftest password", None, params, payload)
        .map_err(|e| fail("create", e))?;

    let unlocked =
        format::unlock(b"selftest password", None, &file).map_err(|e| fail("unlock", e))?;
    if unlocked.plaintext[..] != payload[..] {
        return Err("selftest failed: decrypted payload differs".into());
    }

    let resaved = format::seal(
        &master,
        &unlocked.header.kdf,
        &unlocked.header.kdf_salt,
        payload,
    )
    .map_err(|e| fail("re-seal", e))?;
    if resaved == file {
        return Err("selftest failed: two saves produced identical bytes (nonce reuse?)".into());
    }

    if !matches!(
        format::unlock(b"wrong password", None, &file),
        Err(Error::Authentication)
    ) {
        return Err("selftest failed: a wrong password was not rejected".into());
    }

    let mut tampered = file;
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    if format::open(&master, &tampered).is_ok() {
        return Err("selftest failed: a modified file was accepted".into());
    }

    say("selftest ok\n")
}

fn inspect(path: &str) -> Result<(), String> {
    let limit = HEADER_LEN as u64 + MAX_PAYLOAD_LEN;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read {path}: {e}"))?;

    let (header, _ciphertext) = format::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
    say(&format!(
        "format version : {}\n\
         key derivation : Argon2id v1.3\n\
         memory         : {} MiB\n\
         passes         : {}\n\
         lanes          : {}\n\
         cipher         : XChaCha20-Poly1305\n\
         payload        : {} bytes (incl. 16-byte tag)\n",
        format::FORMAT_VERSION,
        header.kdf.mem_kib() / 1024,
        header.kdf.iterations(),
        header.kdf.lanes(),
        header.payload_len,
    ))
}
