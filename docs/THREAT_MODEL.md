# PassVault threat model

PassVault is a **local-only** password manager: one encrypted file on your disk, no network, no sync,
no accounts. This document says what that does and does not protect against, so nobody has to guess.

## What PassVault defends against

| Threat | Defence |
|---|---|
| **Someone obtains the vault file** (stolen laptop, backup, cloud-synced folder, shared drive) | Argon2id (default 256 MiB, 3 passes) makes every password guess expensive; XChaCha20-Poly1305 encrypts the whole payload; nothing but the format version and KDF settings is readable. |
| **Someone edits the vault file** to corrupt it or downgrade its security | The entire header is authenticated; the KDF has hard minimums that are enforced on open; any modification fails decryption. |
| **A hostile or corrupt file opened by mistake** | Strict header validation before any expensive work; bounded sizes; fallible allocation; fuzzed parser. Worst case is wasted time and memory (see limits below), never code execution from file contents. |
| **Network exfiltration by PassVault itself** | The binary contains no networking code. Three independent checks: a dependency denylist (`deny.toml`), a CI syscall test that fails if the program opens an internet socket, and (Linux, later milestone) a seccomp filter. No updater, no telemetry, no favicon fetching. |
| **Secrets lingering in memory** | Key material, passwords and the encoded payload are wiped on drop, and the payload buffer is allocated at its final size so that growing it leaves no stale copies. This is best effort, not a guarantee: the CBOR library and `serde` build intermediate values while decoding, and the KeePass importer's parser holds unprotected fields as ordinary text, so transient copies of some secrets can remain in freed memory until it is reused. Encrypting secrets inside the running process, so that a memory dump of an unlocked vault reveals less, is planned for M4, together with process hardening (locked memory, no core dumps) in `vault-platform`. |
| **Clipboard sniffing / history** | Copied secrets are cleared after a short timeout and flagged to be excluded from clipboard history and cloud clipboards where the OS supports it. |
| **Compromised build or dependency** | `Cargo.lock` is committed and builds use `--locked`; dependencies are audited and license-checked in CI; GitHub Actions are pinned to commit SHAs; releases have checksums and build-provenance attestations. |
| **Shoulder surfing / unattended machine** | Auto-lock on idle, minimise and sleep; secrets masked by default. |

## What PassVault does *not* defend against

Be honest about these; no local password manager can fix them.

- **Malware running as you while the vault is unlocked.** It can read process memory, log keystrokes,
  read the screen and the clipboard. Keep your system clean; lock the vault when not in use.
- **A compromised operating system, firmware or hardware** (rootkits, hostile hypervisors, cold-boot
  and DMA attacks).
- **A weak master password.** The Argon2 cost slows guessing; it cannot rescue "password123". Use a
  long passphrase; a key file adds a second factor.
- **Coercion** ("rubber-hose" attacks).
- **Rollback.** Someone who can write to your disk can put an older copy of your vault in place.
  Local encrypted backups let you recover; the file format does not detect replacement.
- **Loss of the vault file or forgetting the password.** There is no recovery and no backdoor by
  design. Keep your own backups of the file (it is safe to store them anywhere).
- **Side channels** beyond what the RustCrypto implementations provide (constant-time primitives where
  the crates offer them).

## Known limits worth knowing

- **Start when I sign in** adds one entry to the current user's own startup list (an autostart file, a
  launch agent or a `Run` registry value). It holds only the path of the PassVault program, never a
  vault, password or setting. Anyone who can already write to your startup list can run programs as you,
  so the entry gives them nothing new; but if the program file itself is in a folder others can write to,
  they could replace it, so install PassVault in a folder only you (or administrators) can change.
- A hostile vault file can ask for up to 4 GiB of memory and 64 passes of Argon2 when you try to open
  it. That is a denial-of-service on *your* machine, not a confidentiality problem. The application
  will show the parameters and ask before running unusually expensive settings (planned for M2).
- **Importing a KeePass database** (`vault-import`) reads a format written by someone else with a
  third-party parser. PassVault checks the unencrypted header first and refuses key-derivation settings
  above 4 GiB of memory, 1 GiB x 256 passes of Argon2 work or 2^29 AES rounds, before any key is
  derived, and it caps the file at 256 MiB. Two things are outside its control: the `keepass` crate
  does not cap how far the decrypted database expands, and a very deeply nested one can exhaust the
  parser's stack. Both need the file to be validly encrypted, so the author must know its password:
  only import files you trust. A KDBX 3 file whose header was damaged and which carries no header
  checksum cannot be verified at all (the format has no other protection); the import reports this
  instead of implying that the passwords were double-checked.
- **Importing a CSV file** (`vault-import`) means a file that holds every password in plain text exists
  on your disk, made by you or another program before PassVault is involved. PassVault only reads it and
  tells you to delete it afterwards; it does not delete or overwrite it, because that cannot be done
  reliably on an SSD, a journaling file system or a synchronised or backed-up folder. The reader is its
  own small parser with fixed limits (64 MiB, 200,000 rows, 256 columns) and is fuzzed. The text of the
  file is wiped from memory when the import is done, on a best-effort basis like other secrets. The
  preview of the columns never shows a column that is guessed to be a password or a one-time code, but
  it does show the first value of the others, so do not share your screen while choosing the columns.
- `vault-core` does not lock memory pages; a swap file or hibernation image may contain secrets unless
  the OS encrypts them. Full-disk encryption is recommended.
- The file format is not key-committing (see `docs/FORMAT.md`, section 7); this is not exploitable for a
  local file.

## Cryptographic choices at a glance

| Purpose | Choice |
|---|---|
| Password hashing / KDF | Argon2id v1.3, RustCrypto `argon2` |
| Encryption + integrity | XChaCha20-Poly1305 (192-bit random nonce), RustCrypto `chacha20poly1305` |
| Per-save subkey | HKDF-SHA256 with a fresh random salt, RustCrypto `hkdf` + `sha2` |
| Randomness | OS CSPRNG via `getrandom` |
| Memory wiping | `zeroize` |

One cipher and one KDF: no algorithm negotiation, so no downgrade attacks. The header identifies the
algorithms only so that a future version can change them deliberately.

## Reporting a problem

See `SECURITY.md`.
