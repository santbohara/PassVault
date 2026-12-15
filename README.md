# PassVault

A simple, fast, modern password manager that **never touches the network**.

One encrypted file on your disk. No accounts, no sync, no cloud, no telemetry, no auto-update.
Written in Rust for Windows, Linux and macOS. A modern take on the idea behind KeePass.

> **Status: early development (milestone M0, foundations).** There is no GUI yet. What exists is the
> encrypted file format and its core library, tested and fuzzed. See [`PLAN.md`](PLAN.md) for the full
> feature list, decisions and roadmap, and the clickable design mock-up linked at its top.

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

## What works today (M0)

| | |
|---|---|
| `crates/vault-core` | File format, key derivation, encryption and decryption. No I/O. |
| `crates/pvault-cli` | `pvault selftest` and `pvault inspect <file>`; used by CI smoke tests. |
| `fuzz/` | `cargo-fuzz` targets for the parser and the decryptor. |
| CI / releases | Linux, Windows and macOS builds; tag-triggered, checksummed, attested releases. |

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
