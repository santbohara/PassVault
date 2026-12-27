# Next working session: finishing M2 (v0.1.0)

Where things stand at the latest commit on `main`.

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

1. **Open the real window.** Done on a machine with Wayland and X11 (`cargo run -p vault-app`
   works; the earlier panic was a missing `libxkbcommon-x11` on the old PC). Hand-testing found
   and fixed: buttons and switches needed two clicks (a `FocusScope` sat over the `TouchArea`),
   cramped selection pills, the show/hide and Generate controls not centred in the password field,
   a tall notes box, and a start-up window that was too big (now 1040x680). Still to check by hand:
   tray menu actions, table view, and the taskbar icon (see the next item).
   - **Taskbar icon.** The window now sets app id `passvault` and `packaging/linux/` holds
     `passvault.desktop` and `passvault.png`. Not yet confirmed to show on KDE Wayland (restart the
     app; the desktop may cache icons). The release packaging must install both files.
2. **Binary size.** In progress. 28.5 MB -> 20.5 MB with `opt-level = "z"` in `[profile.release]`
   (argon2, blake2, chacha20, poly1305, sha2 and hmac stay at `opt-level = 3`). Budget is 15 MB, not
   met. Tried and not worth it: `-C force-unwind-tables=no` (no change); dropping `renderer-femtovg`
   (-0.7 MB, loses GPU rendering). Left: fonts ~1 MB (a Latin subset saves ~0.8 MB), zxcvbn
   dictionaries ~0.8 MB, Slint unicode tables and its forced-on SVG and image decoders, `vault_ui`
   generated code ~2 MB, zbus ~0.5 MB. Decide: cut more, or relax the budget to about 20 MB.
   Still to do: re-time unlock with the size-optimised build (not done yet).
3. **Policy checks.** Done: `deny.toml` now has `[graph] targets` for the four shipped platforms, so the
   wasm-only `tokio` is no longer flagged, and `cargo deny check bans licenses sources` passes. Licences
   added for the Slint tree: BSL-1.0 and Unlicense (allowed), MPL-2.0 for `option-ext` only (an exception).
   Still to do: run `cargo audit` locally (CI's advisory check passed) and check the fuzz crate still builds.
   Add these licences to THIRD_PARTY_NOTICES.md (item 5).
4. **CI and release.** Update: `.deb`, `.rpm` and a Windows Inno Setup installer are now built in
   `release.yml` and (as a check) in `ci.yml`; start-at-sign-in is a Settings switch (`autostart.rs`).
   None of the package or installer scripts has run on a real runner yet: watch the first CI run and
   the first tag. AppImage is built too with `appimagetool` 1.9.1 pinned by SHA-256
   (`packaging/linux/fetch-appimagetool.sh`); the tool was downloaded and hashed here but never run
   here, only CI runs it. The Windows icon is
   `packaging/windows/passvault.ico` (from `tools/gen_app_icon.py`), built into the exe by
   `crates/vault-app/build.rs`; the taskbar icon is set from it when the window is created. Slint creates
   the real window only once the event loop runs, so anything that needs it must wait for the first window
   event (see `run.rs`); an earlier version called it too early and silently did nothing. Original item: Written, not yet run on GitHub. `release.yml` now builds `passvault` and `pvault`
   in every archive (Linux archives also carry the desktop file and icon), and `packages.yml` has a `gui-build`
   job that builds both on Windows, Linux and macOS for pull requests that change the packaging and for "Run workflow", keeping them as
   `passvault-ci-<system>` artifacts for 7 days (see `RELEASING.md`). To do: push, watch the first run and
   fix what it shows. Left over: the app is never started on a runner
   (macOS ships `PassVault.app` since v0.5.1). Optional: xvfb run plus a check that no internet
   socket is opened. Do not push a tag without asking.
5. **Docs.** README, CHANGELOG (M2 under Unreleased), PLAN.md status,
   THREAT_MODEL.md (D-Bus on Linux, secrets typed into the UI stay in memory,
   clipboard), THIRD_PARTY_NOTICES.md (Inter and JetBrains Mono under OFL, Lucide
   icons under ISC), settings and portable mode (`portable.flag` next to the exe),
   dates shown in UTC.
6. **Final gate.** fmt, clippy, tests, doc, deny, audit, release build, size, a
   10,000-entry timing run (the vault saves synchronously after every change).
   Then tag v0.1.0 only after asking.

## Requested during hand-testing

- **Keyboard shortcuts page** in Settings: done (page 4 of 5, lists every shortcut that exists in the
  interface). Keep it in step when shortcuts change.
- **Colour palettes** in Appearance: done. Fifteen palettes, each with a light and a dark side, chosen from
  preview cards like GNOME Terminal's. `tools/gen_palettes.py` holds their few source colours, works out
  the rest so that all text is readable, and writes `palettes.slint`; `tests/palettes.rs` measures the
  result. Stored by name as `palette` (`PALETTES` in `settings.rs`, same order) next to `accent`, where 0
  is "the palette's own". The older `light_style` and `dark_style` are still read and turned into the
  nearest palette. To add one: a line in the script, its name in `PALETTES`, run the script.
  Screenshots: run the tests with `PASSVAULT_SCREENSHOTS=<dir>` (`palette-*.png`, `appearance-*.png`).
- **Table columns** are now chosen by the user (Columns button above the table): username, password,
  address, group, tags, 2FA, strength, expires, modified, created, notes, files, favourite. Stored as
  `table_columns` in the settings file; the catalogue is `TABLE_COLUMNS` in `settings.rs`. Sorting
  works on the date and text columns. Columns share the width by stretch weight (see `table.slint`);
  the table pane needs `max-width` in `vault.slint` or it stops at its minimum width. Popups (columns
  picker, row menu, vault list) close when the window is resized, because Slint popups do not follow.
  Not hand-checked in the real window yet; the sidebar looked squeezed in one screenshot and could not
  be reproduced headlessly, so keep an eye on it.
- **Lock when minimised** cannot work on Wayland (winit's `is_minimized()` is always `None`). Settings
  now shows a hint there. Possible later: a "lock when the window loses focus" option.

## Known gaps, left for M3

Attachments in the UI (they are imported and kept, but cannot be saved to a file or
added), health report and weak-password filter, seeing and restoring earlier versions
of an entry (the core can, the UI only counts them), restoring from the rolling
backups, lock on OS sleep or session lock, bulk tags, command palette, opening URLs in
a browser (currently copies the address), accessibility, macOS tray (a click opens the
menu rather than the window).

## Ground rules

- No network code of any kind. Do not claim protections that are not built yet
  (for example blocking sockets in the kernel is M4).
- Commit and push only when asked.
- Third-party skills in `.claude/skills` come from `actionbook/rust-skills`;
  check their licence before the repo goes public.
