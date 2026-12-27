# PassVault — Plan (draft v0.1)

> A small, fast, offline-only password manager in Rust. Spiritual successor to KeePass 2.x: same
> trusted model (one encrypted file, you own it), but a modern UI, a modern crypto stack, and
> **zero networking code**.

Status: **planning**. Nothing is built yet. Early decisions are locked (see §2); remaining open items are in §11.

- **Dummy UI** (clickable, fake data): https://claude.ai/artifact/FDyG3x1KQR6o3ppV3efpyo — 9 screens: create vault,
  unlock, main window (card list, light), main window (**table view**, dark), edit entry, password generator (really
  generates), settings (incl. table + tray options), vault health, system tray.
  Sources are kept in `design/canvas/` (`*.dc.html` + `canvas.json`) so the design lives with the code.
- **Dev tooling**: 15 Rust skills from `actionbook/rust-skills` are installed at project scope in `.claude/skills/`
  (coding-guidelines, unsafe-checker, ownership, error-handling, concurrency, performance, …).

---

## 1. Goals and non-goals

**Goals**
1. **Safe by construction** — modern KDF + AEAD, secrets zeroized, minimal memory exposure, no network.
2. **Fast** — cold start to unlock screen < 200 ms; search-as-you-type on 10k entries < 16 ms.
3. **Small** — single static-ish binary (≤ 15 MB), no runtime, no installer required (portable by default).
4. **Simple and modern** — three-pane UI, dark/light, keyboard-first, no clutter.
5. **Cross-platform** — Windows 10/11, Linux, macOS, with the same UI.
6. **Zero-touch releases** — push a `vX.Y.Z` tag → GitHub Actions builds, tests, signs/attests, publishes.

**Non-goals (deliberately excluded)**
- Any sync: cloud, WebDAV, Dropbox, "sync to file", merge. Copying the vault file is the user's job.
- Browser extension / native messaging, mobile apps, sharing/teams, web UI.
- Network of any kind: no auto-update, telemetry, crash upload, favicon fetch, breach (HIBP) check.
- Plugins / scripting (KeePass's biggest attack surface).
- Being a KeePass fork: we keep what people love, drop the long tail.

---

## 2. Decisions and assumptions

**Locked on 2026-12-15** (all the recommendations in this plan were accepted):

| # | Decision |
|---|----------|
| D1 | Native **`.pvault`** format + **KeePass KDBX 3/4 import** (KDBX/CSV export in v1). Not KDBX as the only format. |
| D2 | UI toolkit: **Slint**. |
| D3 | Signing: **unsigned for v0.x**, with checksums + build-provenance attestations. Apply for free OSS Windows signing (SignPath / Azure Trusted Signing) before v1.0; macOS notarisation only if an Apple developer account is arranged. |
| D4 | **Auto-type is Later** (post-v1.0), not in the MVP. |
| D5 | **Quick unlock** (Windows Hello / Touch ID): later, opt-in, default off. |
| D6 | Licence: **GPLv3** (a `LICENSE` file is added in M0). |
| D7 | macOS is a supported target ("max" = macOS). |
| D8 | Name stays **PassVault**. |
| D9 | System tray + table view are **MVP** features (§3.4, §3.7). |

Earlier working assumptions (still valid):

| # | Assumption | Why |
|---|------------|-----|
| A1 | "max" in your message = **macOS** | Fits "Windows, Linux, mac". macOS is cheap to add via CI; if you don't need it, we drop that matrix leg. |
| A2 | Working name **PassVault** | Taken from the folder name. |
| A3 | **One vault open at a time** (recent-files list on the unlock screen) | Simpler, safer, cleaner UI than KeePass's tabbed multi-DB. |
| A4 | **Native format** `.pvault` + **KeePass (KDBX 3/4) import** | You have a working KeePass DB today, so migration must be one click. See §4.3. |
| A5 | **Slint** as UI toolkit | Native Rust, declarative, GPU or software render, tiny, no WebView. See §6. |

---

## 3. Feature list

Legend: **MVP** = v0.1 (can replace KeePass daily) · **v1** = v1.0 · **Later** = after v1.0 · **No** = out.

### 3.1 Vault and data

| Feature | Tier |
|---|---|
| Create / open / save / save-as one `.pvault` file; recent files (can be turned off) | MVP |
| Groups (nested tree), entries, drag-and-drop between groups, multi-select + bulk move/tag/delete | MVP |
| Entry fields: title, username, password, URL, notes, tags, custom fields (plain or protected), expiry, colour/monogram, favourite | MVP |
| **TOTP** (RFC 6238): store secret, live 6-digit code with countdown ring, copy | MVP |
| Recycle bin (soft delete, restore, auto-purge after N days) | MVP |
| Entry history: automatic versions on every change, view / restore / diff | v1 |
| Attachments (stored encrypted inside the vault; size-capped, default 10 MB each) | v1 |
| Tags + saved smart filters (Favourites, Expiring soon, Weak, Reused, Old) | MVP (tags, favourites) / v1 (rest) |
| Atomic, crash-safe saves + rolling local encrypted backups (default last 5) | MVP |
| External-change detection (file modified by something else → warn: reload / overwrite / save as) | MVP |
| Single-instance lock on the vault file (no two writers) | MVP |
| Multiple open vaults (tabs) | No (A3) |
| Sync / merge | **No** |

### 3.2 Unlock and keys

| Feature | Tier |
|---|---|
| Master password | MVP |
| Optional **key file** (any file or generated 32-byte random file) as second factor | MVP |
| Create-vault wizard with strength meter, KDF preset (Balanced / Strong / Paranoid), "no recovery" warning | MVP |
| KDF tuner: benchmark this machine, target unlock time (default ≈ 1 s) | v1 |
| Change master password / key file (re-encrypts with fresh salt + keys) | MVP |
| Hardware key (YubiKey HMAC-SHA1 challenge-response) as additional factor | Later |
| Quick unlock via Windows Hello / Touch ID (opt-in, OS keystore) | Later |

### 3.3 Generator, search, health

| Feature | Tier |
|---|---|
| Password generator: length 8–128, character classes, exclude ambiguous, require each class; OS CSPRNG with unbiased sampling | MVP |
| Passphrase generator (embedded wordlist, separator/capitalise/number options) | MVP |
| Live entropy + strength meter (bits, and "time to crack" estimate) | MVP |
| Pattern generator (KeePass-style `Lllddd`) | Later |
| Instant search across title/user/URL/tags/notes (protected fields never searched) | MVP |
| Command palette (`Ctrl/Cmd+K`): jump to entry, run any action | v1 |
| **Vault health** (all offline): weak, reused, old (> N days), expired / expiring, empty password | v1 |

### 3.4 Clipboard, lock, privacy

| Feature | Tier |
|---|---|
| Copy username / password / TOTP with toast; **auto-clear after 12 s** (configurable) only if clipboard still holds our value | MVP |
| Clipboard hygiene flags: exclude from Windows clipboard history + cloud clipboard, macOS "concealed" type, KDE password hint | MVP |
| Auto-lock: idle timer (default 5 min), on minimise, on OS sleep / session lock, panic hotkey | MVP |
| Locking wipes keys + decrypted data from memory and clears clipboard | MVP |
| Mask passwords by default; reveal on click / hold; large-type view | MVP |
| Block screen capture of the window (Windows `WDA_EXCLUDEFROMCAPTURE`, macOS `sharingType = none`; best-effort on Linux) | v1 |
| Portable mode (`portable.flag` next to the exe → config lives beside it, nothing written elsewhere) | MVP |
| **Auto-type** into other windows (Windows SendInput, X11 XTest, macOS CGEvent; Wayland via portal where available) | Later |
| Open URL in default browser (off by default; just launches the browser, the app stays offline) | v1 |

### 3.5 Import / export

| Feature | Tier |
|---|---|
| Import **KeePass KDBX 3.1 / 4.x** (password and/or key file) incl. groups, history, attachments, TOTP | MVP |
| Import generic CSV with column mapping; browser CSV (Chrome, Edge, Firefox) | v1 (import done: the reader guesses columns from known headings, the person can correct them) |
| Export encrypted copy (backup) | MVP |
| Export CSV / KDBX 4 (re-auth required + big warning, file permissions 0600) | v1 |
| Bitwarden / 1Password importers | Later |

### 3.6 UI / UX

| Feature | Tier |
|---|---|
| Three-pane layout: sidebar (groups, tags, smart filters) · entry list · detail panel | MVP |
| Dark / light / follow-system; accent colour; density (compact / comfortable); UI scale | MVP (theme) / v1 (rest) |
| Keyboard-first: `Ctrl+F` search, `Ctrl+N` new, `Ctrl+B` copy user, `Ctrl+C` copy password, `Ctrl+T` copy TOTP, `Ctrl+L` lock, `Ctrl+G` generator, `Ctrl+,` settings | MVP |
| Monogram avatars + colour per entry (**no favicon fetching** — it would need network) | MVP |
| Click-to-copy on every field; toast feedback; "copied, clears in 12 s" | MVP |
| **System tray**: *minimise to tray*; **a single click on the tray icon restores the window** (double-click is an option); right-click menu: Open · Lock now · Generate password · Quit; icon shows locked / unlocked; start minimised and close-to-tray are optional; "lock when sending to tray" is optional | **MVP** |
| Table view with sortable columns, double-click-to-copy, multi-select, row menu — see §3.7 | **MVP** |
| Screen-reader / keyboard accessibility (AccessKit via Slint), high-contrast theme | v1 |
| Localisation (strings externalised from day one; English only at MVP) | v1 |

### 3.7 Table view (all items)

A second way to see the same entries, switched from a List | Table toggle in the toolbar (the choice is remembered).
The table fills the whole area; a slim strip under it shows the selected entry with quick actions.

| Feature | Tier |
|---|---|
| Columns: ☐ · Title (monogram + 2FA badge) · Username · Password (masked, strength dot) · Address · Group · Expires · Modified · row menu | MVP |
| **Double-click any cell copies that cell's content** (a password cell copies the real password, then the normal 12 s clear applies); the cell flashes and a toast confirms | MVP |
| Single click selects the row; `Enter` edits; `Space` reveals the password; `Ctrl+C` / `Ctrl+B` / `Ctrl+U` / `Ctrl+T` copy password / username / address / one-time code | MVP |
| Click a header to sort (↑ / ↓); the same sort also applies to the card list | MVP |
| Row menu (⋯, and right-click in the real app): copy username / password / code / address · edit · duplicate · move to Recycle bin | MVP |
| Multi-select with checkboxes, `Ctrl`/`Shift`+click; bulk bar: move to group, add tag, move to Recycle bin | MVP |
| Shows the entries of whichever group, tag or smart filter is selected in the sidebar ("All entries" = every item) | MVP |
| Show / hide, reorder and resize columns; column choice remembered | v1 |
| Reveal password cells on hover (off by default), zebra rows, compact density | v1 |
| Drag rows onto a sidebar group to move them | v1 |
| Virtualised rows so 10k+ entries scroll smoothly | MVP (needed for the performance budget) |

Notes: copying by double-click is mouse-only, so every action also has a keyboard shortcut and a menu item
(accessibility). The clipboard rules from §3.4 apply to every copy path.

---

## 4. Security design

### 4.1 Threat model (stated honestly)

| Protected against | Not protected against |
|---|---|
| Stolen / copied vault file (offline brute force) | Malware running as you (keyloggers, memory scrapers, screen readers with your privileges) |
| Other local users and processes without your privileges | A compromised OS / kernel / firmware |
| Shoulder-surfing, screen sharing, screenshots (best effort) | A weak master password (Argon2id slows guessing; it can't fix `hunter2`) |
| Clipboard leaks (history, cloud clipboard, stale contents) | Loss of the file *and* its backups, or forgetting the master key — there is **no recovery** by design |
| Accidental network exfiltration (no network code at all) | Physical attacker with a cold-boot / DMA attack on an unlocked machine |
| Tampered / corrupted vault file (authenticated encryption) | |

### 4.2 Cryptography (only well-reviewed primitives, RustCrypto crates)

- **KDF:** Argon2id, defaults m = 256 MiB, t = 3, p = 4 (≈ 1 s on a modern laptop); hard floor m ≥ 64 MiB, t ≥ 2 enforced when opening files, so a tampered file can't downgrade it.
- **Composite key:** `SHA-256("PVLT/v1/composite" ‖ u64le(len(password)) ‖ password ‖ flag [‖ SHA-256("PVLT/v1/keyfile" ‖ keyfile)])` → Argon2id with a random 32-byte salt. Domain-separated and length-prefixed so a (password, key file) pair is unambiguous; exact definition in `docs/FORMAT.md` §3.
- **Cipher:** XChaCha20-Poly1305 (192-bit random nonce → no nonce-reuse risk). One cipher, no "algorithm picker" menu.
- **Per-save keys:** HKDF-SHA256 from the master key with a **fresh random salt + fresh nonce on every save**.
- **Header authentication:** the whole header (magic, version, KDF params, salts) is AEAD associated data.
- **RNG:** OS CSPRNG (`getrandom`) only; rejection sampling for uniform character selection.
- **TOTP:** HMAC-SHA1/256/512 per RFC 6238 (the secret is a protected field like any other).
- Everything above is specified in `docs/FORMAT.md` **before** any code, with published test vectors.

### 4.3 File format

```
header (120 bytes, fixed): "PVLT" | version u16 | flags u16 | kdf_id u8 | cipher_id u8 | reserved u16
                           | mem_kib u32 | iterations u32 | lanes u32
                           | kdf_salt[32] | save_salt[32] | nonce[24] | payload_len u64
payload = XChaCha20-Poly1305( key=HKDF(master,save_salt), aad=header, plaintext=CBOR(vault) )
```

Byte-exact specification: `docs/FORMAT.md` (implemented in M0; the payload model arrives in M1).

- Versioned and self-describing (CBOR inside) so v2 can add fields without breaking v1 readers.
- Whole vault is one authenticated blob: no partial-leak metadata (entry count, titles, etc. are all inside).
- Max sizes enforced on parse (anti zip-bomb / OOM). Parser is fuzzed (`cargo-fuzz`) in CI.
- **Decision D1:** native format. The alternative was to use **KDBX 4 as the native format** (instant compatibility with KeePassXC/KeePass2Android, zero migration), at the cost of living with its design and the `keepass` crate's feature set. My recommendation stays native + KDBX import/export, because the format stays tiny and ours.

### 4.4 Memory and process hardening

- `#![forbid(unsafe_code)]` in `vault-core`; all `unsafe` lives in one small `vault-platform` crate, reviewed separately.
- Secret types wrap `zeroize` + `secrecy`; no `Debug`/`Display`/`Clone` leaks; secrets never in logs (there are no logs by default).
- **Secret fields stay encrypted in memory** under an ephemeral session key; decrypted only when revealed/copied, then wiped.
- Master key lives in `mlock`/`VirtualLock`-ed pages; swap and core dumps disabled (`PR_SET_DUMPABLE=0`, Windows WER exclusion, macOS `PT_DENY_ATTACH`).
- Linux extra: **seccomp filter that denies `socket(AF_INET/AF_INET6)`** after start-up and Landlock file-system scoping → the *kernel* enforces "no network".
- Flatpak/Snap packaging later with network permission **off**.

### 4.5 "Totally isolated" — how we prove it

1. No networking crates in the dependency tree. `cargo-deny` `bans` fails the build on `reqwest, hyper, ureq, curl, openssl, native-tls, rustls, tungstenite, quinn, hickory-*, socket2, …`.
2. Linux CI smoke test runs open → unlock → copy → lock under `strace -f -e trace=network` and asserts zero calls.
   *Caveat for the tray and file dialogs on Linux:* they talk to the desktop over D-Bus (`zbus`), which pulls `socket2`/`async-io`
   but only uses **Unix-domain** sockets. The `cargo-deny` ban on `socket2` therefore needs a scoped exception (`wrappers = ["zbus", …]`),
   while the seccomp filter still denies `AF_INET` / `AF_INET6`, so real network access stays impossible.
3. No auto-update: users download from the release page and verify (checksums + signed build provenance).
4. Settings screen shows a **Privacy panel** stating exactly this, plus the running build's attestation hash.

### 4.6 Supply chain

- Minimal dependency set, `Cargo.lock` committed, all CI builds use `--locked`.
- `cargo-deny` (advisories, licences, bans, sources) and `cargo-audit` on every PR + weekly.
- GitHub Actions **pinned by commit SHA**; least-privilege `permissions:` per job; no third-party release actions (use `gh` CLI).
- Release assets: `SHA256SUMS`, GitHub **build-provenance attestations** (`gh attestation verify`), optional minisign signature.
- Reproducible-as-possible builds (`SOURCE_DATE_EPOCH`, `--remap-path-prefix`, fixed toolchain via `rust-toolchain.toml`).

---

## 5. Architecture

```
PassVault/
├─ Cargo.toml                 # workspace; release profile: lto=fat, codegen-units=1, panic=abort, strip
├─ rust-toolchain.toml        # pinned stable
├─ deny.toml                  # advisories / bans (network crates) / licences
├─ docs/  FORMAT.md  THREAT_MODEL.md  RELEASING.md
├─ crates/
│  ├─ vault-core/             # no UI, no OS calls, #![forbid(unsafe_code)]
│  │   format · kdf · crypto · model · search · generator · totp · health · import(kdbx,csv) · export
│  ├─ vault-platform/         # the only crate with `unsafe`: clipboard hygiene, mlock, process hardening,
│  │                          #   idle/lock/sleep events, screen-capture block, (later) auto-type, seccomp
│  ├─ vault-app/              # Slint UI + view-models (no crypto logic here)
│  │   ui/*.slint  (tokens.slint, components/, screens/)
│  └─ pvault-cli/             # tiny headless tool: verify / convert / fuzz-harness / CI smoke tests
├─ fuzz/                      # cargo-fuzz targets: parse_header, decrypt_payload, kdbx_import, csv_import
└─ .github/workflows/  ci.yml  packages.yml  release.yml  scheduled.yml
```

Key crates (all pure Rust unless noted): `argon2`, `chacha20poly1305`, `hkdf`, `sha2`, `zeroize`, `secrecy`,
`getrandom`, `ciborium`, `serde`, `keepass` (KDBX read, import only), `slint`, `rfd` (portal file dialogs), `time`.

---

## 6. UI toolkit (decided: Slint)

| Option | Look | Weight | Security surface | Verdict |
|---|---|---|---|---|
| **Slint** | Fully custom, modern, themeable; declarative `.slint` maps 1:1 from the mockup | small; software / femtovg / skia renderers | Pure Rust, no JS, no WebView | **Recommended.** Licence: GPLv3 *or* royalty-free (with attribution) |
| iced | Good, Elm-style | small | Pure Rust | Strong alternative; weaker text input / IME / a11y today |
| egui | "Tooling" look, hard to make feel polished | small | Pure Rust | Fastest to build, wrong feel for this product |
| Tauri / Dioxus | Best web-style polish | larger | **WebView + JS tooling = large attack surface** | Rejected for a password manager |

---

## 7. Platforms and packaging

| Platform | Target | Artifacts |
|---|---|---|
| Windows 10/11 | `x86_64-pc-windows-msvc` (arm64 later) | `passvault-X.Y.Z-windows-x64.zip` (portable) + optional `.msi` |
| Linux | `x86_64-unknown-linux-gnu` built on an older glibc (ubuntu-22.04); `aarch64` on a native ARM runner | `.tar.gz`, `.AppImage`, `.deb` (Flatpak later) |
| macOS | `aarch64-apple-darwin` (+ `x86_64` optional) | `.dmg` / `.app.zip` |

System tray per platform (crates: `tray-icon`, or `ksni` on Linux): Windows uses a notification-area icon; macOS uses a
menu-bar item (the convention there is click → menu, so "single click opens the window" is a setting, default on);
Linux uses StatusNotifierItem: native on KDE / XFCE / Cinnamon, **GNOME needs the AppIndicator extension**, and on Wayland
raising a window from the tray needs an XDG activation token (works through the tray click). Slint has no tray API, so the
tray runs beside its event loop.

Signing: unsigned builds trigger SmartScreen / Gatekeeper warnings. Options: free for OSS via SignPath /
Azure Trusted Signing (Windows), Apple Developer account $99/yr (macOS). Decision D3 in §2.

---

## 8. GitHub CI/CD

**`ci.yml`** (every pull request, and by hand; `packages.yml` builds the installers when the packaging changes): `fmt` → `clippy -D warnings` → `test` on win/linux/mac → `cargo-deny` →
`cargo-audit` → 60 s fuzz smoke → Linux no-network `strace` test. Nightly job runs fuzzers for 30 min.

**`release.yml`** — fires on tag `v*.*.*`:
1. **verify** — tag matches `Cargo.toml` version; full test + deny + audit gate. Fail → nothing is published.
2. **build** (matrix: win-x64, linux-x64, linux-arm64, macos-arm64) — `cargo build --release --locked`, package, run a smoke test on the packaged binary.
3. **attest** — `SHA256SUMS` + build-provenance attestation for every artifact.
4. **publish** — `gh release create` with notes extracted from `CHANGELOG.md` (pre-release if tag has `-rc`/`-beta`).

Permissions: `contents: write`, `id-token: write`, `attestations: write` only on the jobs that need them.

Cutting a release = `cargo release 0.1.0` (bumps version, changelog, tags) → `git push --follow-tags` → done.

---

## 9. Performance budget

| Metric | Budget |
|---|---|
| Cold start → unlock screen visible | < 200 ms |
| Unlock (Argon2id default preset) | ≈ 1 s on mid laptop (user-tunable) |
| Open + decrypt + index 10k entries (after KDF) | < 150 ms |
| Search keystroke → filtered list | < 16 ms @ 10k entries |
| Idle RAM (5k entries, unlocked) | < 80 MB (Argon2 memory is freed right after the KDF) |
| Release binary | ≤ 15 MB, no runtime deps beyond system graphics/GL (software fallback) |
| Idle CPU | 0 % (single lock timer, no polling) |

---

## 10. Roadmap

| Milestone | Scope | Ships as |
|---|---|---|
| **M0 Foundations** ✅ | Workspace, CI, `docs/FORMAT.md`, crypto + format with test vectors, fuzz targets | — |
| **M1 Headless core** ✅ | Create/open/save, model, generator, TOTP, search, KDBX import, `pvault-cli` | — |
| **M2 UI MVP** | Unlock, create-vault, 3-pane main window, entry editor, generator, clipboard hygiene, auto-lock, settings basics, portable mode | **v0.1.0** (first tag → first CI release) |
| **M3 Polish** | Health report, history, attachments, command palette, CSV import/export, backups, themes/density, tray | v0.5.0 |
| **M4 Hardening** | Process hardening, screen-capture block, seccomp/Landlock, signing, attestations, a11y, third-party review | **v1.0.0** |
| Later | Auto-type, quick unlock, hardware key, i18n, Flatpak | v1.x |

---

## 11. Open items

The early questions are settled (see §2). Still open:

1. **UI feedback:** anything in the dummy UI to add, remove or restyle before we build?
2. **Next step:** start **M2 UI MVP** (Slint): unlock, create-vault, the three-pane main window with the table view, entry editor, generator, clipboard hygiene, auto-lock and the tray. M0 and M1 are complete; M2 ends with the first tag, `v0.1.0`.
