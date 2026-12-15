# PassVault

A simple, fast, modern password manager that **never touches the network**.

One encrypted file on your disk. No accounts, no sync, no cloud, no telemetry, no auto-update.
Written in Rust for Windows, Linux and macOS. A modern take on the idea behind KeePass.

> **Status: early development (milestone M1, headless core).** There is no GUI yet. What exists is the
> encrypted file format, the vault model, a password generator, one-time codes, search, KeePass import
> and a command-line tool, all tested and fuzzed. See [`PLAN.md`](PLAN.md) for the full feature list,
> decisions and roadmap, and the clickable design mock-up linked at its top.

## Principles

- **Isolated by construction.** No networking code in the program, enforced three ways: a dependency
  denylist, a CI test that traces system calls, and (on Linux) a kernel filter. See
  [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md).
- **Boring, reviewed cryptography.** Argon2id, XChaCha20-Poly1305, HKDF-SHA256 from the RustCrypto
  project. One cipher, no settings to get wrong. The file format is documented byte by byte in
  [`docs/FORMAT.md`](docs/FORMAT.md) and cross-checked by an independent implementation.
- **Small and fast.** A single native binary; the UI toolkit (Slint) has no web engine.
- **Safe code.** `vault-core` forbids `unsafe`; the few platform calls that need it will live in one
  separate, reviewed crate.

## What works today (M1)

| | |
|---|---|
| `crates/vault-core` | File format, key derivation, encryption; the vault model (groups, entries, history, attachments, recycle bin); password and passphrase generator; one-time codes (TOTP); search. No file or network access. |
| `crates/vault-store` | Reading and writing vault files safely: atomic saves, single-writer lock, detection of outside changes, rolling backups. |
| `crates/vault-import` | Imports KeePass 2 databases (KDBX 3 and 4), including key files, history, attachments and the recycle bin. |
| `crates/pvault-cli` | The `pvault` command: `gen`, `new`, `verify`, `list`, `show`, `totp`, `add`, `import-kdbx`, `inspect`, `selftest`. |
| `fuzz/` | `cargo-fuzz` targets for the parsers, the decryptor, the payload decoder and the KeePass importer. |
| CI / releases | Linux, Windows and macOS builds; tag-triggered, checksummed, attested releases. |

### Try it

```bash
cargo build --release --locked -p pvault-cli
target/release/pvault gen --length 24
target/release/pvault new my.pvault
target/release/pvault import-kdbx old.kdbx imported.pvault   # your KeePass file is only read
target/release/pvault list imported.pvault
target/release/pvault totp imported.pvault GitHub
```

Passwords are typed at a hidden prompt (or piped in with `--password-stdin`). They are never accepted as
command-line arguments or environment variables, which other users of the machine can see.

## Building

You need [Rust](https://rustup.rs). The exact toolchain is pinned in `rust-toolchain.toml`, so `rustup`
installs it for you.

```bash
cargo test --workspace --locked
cargo run --release --locked -p pvault-cli -- selftest
```

## Documentation

| | |
|---|---|
| [`PLAN.md`](PLAN.md) | Goals, decisions, features, architecture, roadmap |
| [`docs/FORMAT.md`](docs/FORMAT.md) | The vault file format, byte for byte |
| [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) | What PassVault does and does not protect against |
| [`docs/RELEASING.md`](docs/RELEASING.md) | How releases are made and verified |
| [`SECURITY.md`](SECURITY.md) | Reporting a vulnerability |

## License

[GPL-3.0-only](LICENSE).
