# Next working session: finishing M2 (v0.1.0)

Where things stand at commit `44771ab` on `main`.

## Set up on a new PC

```bash
git clone git@github.com:santbohara/PassVault.git && cd PassVault
rustup show            # installs the toolchain from rust-toolchain.toml
cargo test --workspace # about 3 min the first time (Argon2 and Slint build at full speed)
```

Linux needs a window system to run the app: either X11 with `libxkbcommon-x11`
installed, or Wayland. The tests do not need one (they draw into memory).

Then `claude` in the folder. Plan and decisions: `PLAN.md` (section 2 is locked).
Commit identity used so far: the GitHub noreply address.

## Done

- M0 foundations, M1 headless core (vault-core, vault-store, vault-import, pvault-cli).
- M2 code: `vault-ui` (Slint screens, fonts, icons, tray) and `vault-app`
  (controller, settings, clipboard, picker, import flow). 96 app tests drive the
  real interface callbacks. fmt and clippy `-D warnings` are clean.

## To do, in this order

1. **Open the real window.** On the previous machine the app panicked
   (`libxkbcommon-x11.so` missing) and the Wayland attempt still reported
   "Failed to open connection to X server" although Wayland was compiled in
   (features `backend-winit-wayland` and `-x11` are set in both crates). On a
   machine with a display: `cargo run -p vault-app`. Check create, unlock, add,
   copy, lock, table view, and the tray. Fix what breaks.
2. **Binary size.** Release build was 28 MB; the budget is 15 MB. Find out why
   (`cargo bloat`, check the renderer features: femtovg plus software both on,
   fonts, icons) and trim.
3. **Policy checks.** Add `[graph] targets` to `deny.toml` so wasm-only crates are
   not flagged, then run `cargo deny check` and `cargo audit` with the Slint tree.
   Check the fuzz crate still builds.
4. **CI and release.** Build the `passvault` GUI binary in the release matrix
   (ci.yml, release.yml, RELEASING.md). Optional: xvfb run plus a check that no
   internet socket is opened. Do not push a tag without asking.
5. **Docs.** README, CHANGELOG (M2 under Unreleased), PLAN.md status,
   THREAT_MODEL.md (D-Bus on Linux, secrets typed into the UI stay in memory,
   clipboard), THIRD_PARTY_NOTICES.md (Inter and JetBrains Mono under OFL, Lucide
   icons under ISC), settings and portable mode (`portable.flag` next to the exe),
   dates shown in UTC.
6. **Final gate.** fmt, clippy, tests, doc, deny, audit, release build, size, a
   10,000-entry timing run (the vault saves synchronously after every change).
   Then tag v0.1.0 only after asking.

## Known gaps, left for M3

Health report and weak-password filter, bulk tags, attachments in the UI, command
palette, group rename and delete, lock on OS sleep or session lock, opening URLs in
a browser (currently copies the address), accessibility, macOS tray (a click opens
the menu rather than the window).

## Ground rules

- No network code of any kind. Do not claim protections that are not built yet
  (for example blocking sockets in the kernel is M4).
- Commit and push only when asked.
- Third-party skills in `.claude/skills` come from `actionbook/rust-skills`;
  check their licence before the repo goes public.
