# PassVault

A simple, fast, modern password manager that **never touches the network**.

One encrypted file on your disk. No accounts, no sync, no cloud, no telemetry, no auto-update.
Written in Rust for Windows, Linux and macOS. A modern take on the idea behind KeePass.

> **Status: version 0.5.1 (0.1.0 was the first release with a desktop application).** It is early software: read the
> known limits in [`CHANGELOG.md`](CHANGELOG.md) before trusting it with passwords you cannot lose, and keep
> a copy of your vault file. See [`PLAN.md`](PLAN.md) for the full feature list, decisions and roadmap, and
> the clickable design mock-up linked at its top.

![PassVault with a vault open: the entries on the left and the details of the selected entry on the right, shown half in the light theme and half in the dark theme](docs/images/vault-light-dark.png)

*The same screen in the light and the dark theme. Every entry shown is made-up sample data.*

## Principles

- **Isolated by construction.** No networking code in the program, checked two ways today: a dependency
  denylist and a CI test that traces system calls. A kernel-level block on Linux is planned for a later
  version. See [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md).
- **Boring, reviewed cryptography.** Argon2id, XChaCha20-Poly1305, HKDF-SHA256 from the RustCrypto
  project. One cipher, no settings to get wrong. The file format is documented byte by byte in
  [`docs/FORMAT.md`](docs/FORMAT.md) and cross-checked by an independent implementation.
- **Small and fast.** A single native binary; the UI toolkit (Slint) has no web engine.
- **Safe code.** `vault-core` forbids `unsafe`; the few platform calls that need it will live in one
  separate, reviewed crate.

## Getting it

Download the file for your system from the [Releases](../../releases) page:

| System | File | How |
|---|---|---|
| Windows | `…-windows-x64-setup.exe` | Run the installer. It adds a Start menu entry and an uninstaller (Settings > Apps), and can start PassVault when you sign in. |
| Windows | `…-windows-x64.zip` | No installer: unpack and run `passvault.exe`. |
| Debian, Ubuntu, Mint | `passvault_…_amd64.deb` or `_arm64.deb` | `sudo apt install ./passvault_….deb` (remove with `sudo apt remove passvault`). |
| Fedora, openSUSE, RHEL | `passvault-….x86_64.rpm` or `.aarch64.rpm` | `sudo dnf install ./passvault-….rpm` (remove with `sudo dnf remove passvault`). |
| Any Linux | `PassVault-….AppImage` (x86_64 or aarch64) | No install: `chmod +x PassVault-*.AppImage`, then run it. |
| Any Linux | `…-linux-x64.tar.gz` or `-arm64` | Unpack and run `passvault`; the folder also holds a desktop entry and icons. |
| macOS | `…-macos-arm64.tar.gz` | Unpack, then open `PassVault.app`. |

Each release lists checksums (`SHA256SUMS`), and releases made from a public repository also carry build
attestations; how to check them, and why Windows and macOS warn about unsigned programs, is in
[`docs/RELEASING.md`](docs/RELEASING.md). To keep the settings next to the program instead of in your user
folder, put an empty file called `portable.flag` beside it (on macOS, beside `PassVault.app`).

On Linux the taskbar and application menu take PassVault's icon from the desktop entry. The `.deb` and
`.rpm` install it for you; with the AppImage or the `.tar.gz` you see a generic icon until the entry and
icons are in your user folder (see [`docs/RELEASING.md`](docs/RELEASING.md)).

To open PassVault each time you sign in, turn on **Start PassVault when I sign in** in Settings > Window
and tray (and **Start minimised** there to keep it in the tray, locked). It works however you installed
PassVault and only touches your own startup list. Uninstalling a package or the Windows installer never
deletes your vaults or your settings.

On Linux the window needs X11 (with `libxkbcommon-x11`) or Wayland.

On Windows PassVault draws on the processor, so it does not depend on your graphics driver (a missing or
broken one otherwise ends in "LoadLibrary failed with error 126"). To draw with the graphics card instead,
set the environment variable `SLINT_BACKEND=femtovg` before starting it.

## What is in it

| | |
|---|---|
| `crates/vault-app` and `crates/vault-ui` | The desktop application `passvault`: create, open and import vaults, a list or table of entries with sortable, resizable columns, search, one-time codes, the generator, locking, the tray icon, colour palettes and the settings. The screens are written in [Slint](https://slint.dev); the program's decisions live in `vault-app`. |
| `crates/vault-core` | File format, key derivation, encryption; the vault model (groups, entries, history, attachments, recycle bin); password and passphrase generator; one-time codes (TOTP); search. No file or network access. |
| `crates/vault-store` | Reading and writing vault files safely: atomic saves, single-writer lock, detection of outside changes, rolling backups. |
| `crates/vault-import` | Imports KeePass 2 databases (KDBX 3 and 4), including key files, history, attachments and the recycle bin, and CSV files (the exports of Chrome, Edge, Firefox, Bitwarden, LastPass, 1Password, KeePass and KeePassXC, or any CSV once you say what the columns are). |
| `crates/pvault-cli` | The `pvault` command: `gen`, `new`, `verify`, `list`, `show`, `totp`, `add`, `import-kdbx`, `inspect`, `selftest`. |
| `fuzz/` | `cargo-fuzz` targets for the parsers, the decryptor, the payload decoder and the KeePass and CSV importers. |
| CI / releases | Linux, Windows and macOS builds; tag-triggered, checksummed, attested releases. |

### Try the command-line tool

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
cargo run --release --locked -p vault-app          # the desktop application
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
