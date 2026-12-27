# Changelog

All notable changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/). The release workflow publishes the section that matches the
tag as the GitHub Release notes.

## [Unreleased]

## [0.5.1] - 2026-12-27

One logo everywhere, sized for each system, and kept when the window comes back from the tray.

### Changed
- **On macOS the app is now `PassVault.app`**, so Finder and the Dock show its icon. `pvault` stays beside
  it. A `portable.flag` goes beside the app. If **Start PassVault when I sign in** was on, switch it off
  and on once so that it starts the app from its new place.

### Fixed
- **The title bar and taskbar keep PassVault's icon** after the window comes back from the tray (on
  Wayland it turned into a generic one).
- **Icons are no longer larger than their neighbours** in the taskbar, menus, tray and menu bar, each
  sized the way its system sizes icons.
- **One icon everywhere.** The unlock, welcome and About screens showed a different drawing in the accent
  colour; they now show the same logo as the window, taskbar, tray and menus, whatever the palette.
- **Sharp icons at every size.** Linux packages install all sizes instead of only 256 px, Windows gets the
  sizes for 125% and 150% screens, the tray picture fits the screen scale on Windows, and the Windows title
  bar and taskbar use the sizes built into the program.

## [0.5.0] - 2026-12-24

Colour palettes, a simpler and calmer interface, and no more ways to lose what you typed.

### Added
- **Colour palettes.** Settings > Appearance shows fifteen palettes as small preview cards, like a terminal
  does: PassVault, Soft, Midnight, High contrast, GNOME, Nord, Campbell, Dracula, Gruvbox, Horizon, Linux,
  Solarized, Tango, VS Code and XTerm. Each has a light and a dark side, so *System* keeps working, and
  brings its own accent colour, which you can still change. They replace the separate light and dark styles;
  the style you had is carried over to the nearest palette. Every one is measured for readable contrast.
- **Groups can be renamed, nested and deleted**: right-click a group in the sidebar, or use its ⋯ button.
- **The list can be sorted from its own menu** (title, username, dates, expiry), not only in the table.
- **Actions for several selected entries in the list view** as well: move, delete, restore.
- **Ctrl+A, Home and End** select everything, the first and the last entry. Enter in the search box goes to
  the results, and the list scrolls to follow the arrow keys.
- **Encryption strength can be changed later**, together with the master password.
- **Vaults can be removed from the recent list** on the unlock screen.
- **Search everywhere**: a search that finds nothing in one group offers to look in all entries.
- **Try again** at the bottom of the window when a save failed.
- Buttons that show only an icon say what they do when the mouse rests on them.

### Changed
- Every screen was redrawn to be simpler: a shorter unlock screen, a create form that keeps encryption
  strength and key file under one line until you want them, entry details on one card, softer letter tiles,
  slimmer scroll bars, and fewer words.
- Dialogs, messages and the "working" curtain fade in and out instead of blinking.
- The size of the vault window, and whether it was maximised, are remembered for the next start.
- The file of a new vault is named after the vault until you choose a place for it.

### Fixed
- **Closing the window or quitting could throw away work**: an entry being edited, or changes that could not
  be written to the file. PassVault now asks first, and Cancel or Esc in the editor asks too.
- **Changes that could not be saved were lost when the vault locked by itself.** They are now kept in an
  encrypted copy beside the vault, and the unlock screen says where.
- **New entry and Edit did not put the cursor in the Title box**, so the first words typed were lost;
  and Ctrl+Enter did not save while the cursor was in a one-line box.
- **Un-maximising after unlocking** gave the wrong size and could leave the window off-centre.
- On Wayland, Esc and unlocking again moved the window a little further each time.
- A vault called "J. Smith" was saved without the `.pvault` ending, so the file picker did not list it.
- Taking a password back from the clipboard could clear a picture or files copied since.
- Setting the computer's clock back could keep a vault open long after the idle time.
- Pressing Enter twice on the unlock screen could start unlocking twice.
- A custom field with a value but no name was dropped without a word.
- Duplicated and restored entries showed no password strength.
- Changing any setting could reset a recycle-bin time that is not among the choices.
- After a dialog closed, the keyboard did not go back to where it was.
- A one-time code could be cut short in a narrow window, and right-clicking one of several selected entries
  dropped the selection.

## [0.4.0] - 2026-12-21

Escape locks and minimizes; on Windows the program now has its icon everywhere and no longer jumps about.

### Added
- **Esc locks and minimizes.** Press Escape and the vault locks and the window goes to the taskbar, or to
  the tray if *Minimize to tray* is on. An open dialog, menu or search is closed first.

### Fixed
- **Windows: the taskbar button, the Start menu and shortcuts had no icon.** The fix announced in 0.3.0
  did not work: it ran before the window existed. The icon is now set when the window is created, and it is
  also built into `passvault.exe` and the installer.
- **The window no longer jumps into place when it opens.** For the same reason it did not start in the
  middle of the screen; its place is now chosen before it is created.
- **Windows: a vault that locked while the window was minimized** (by default it does) left the program
  wrong about the window's size. A minimized window now comes back exactly as it was, showing the unlock
  screen; it takes the small size again the next time it locks while on screen.
- **Un-maximizing after unlocking** put the window off-center.
- **Esc in the search box** cleared the results but left the typed words in the box.
- **The password strength dot covered the mask** in a narrow table column. It now leads the cell.

## [0.3.0] - 2026-12-17

Adds a choice of row density, starts the sidebar closed, keeps the window in the middle of the screen,
and gives the Windows taskbar button its icon.

### Added
- **List density.** Choose how much room each entry takes, like the display density of a mail client:
  *Default* (the rows as they were), *Comfortable* (taller, more air) or *Compact* (tight rows, title and
  user name on one line in the card list). It applies to both the card list and the table. Pick it in the
  menu at the top of the list or table, or in Settings > Appearance; the choice is remembered.

### Changed
- **The sidebar starts closed** and the handle in the header slides it open and shut. It now works the same
  at every window size: it opens beside the list and pushes it aside. The overlay that floated over the
  list in narrow windows, with its dimming and drop shadow, is gone. PassVault remembers whether you left
  it open. In the smallest windows the entry's detail panel shows icon-only buttons so nothing is cut off.

### Fixed
- **Windows: the taskbar button had no icon** (the tray icon was fine). Windows draws the taskbar from a
  separate "big" window icon that PassVault never set; it does now.
- **The window opens in the middle of the screen.** Windows put a new window wherever it liked, and a
  window brought back from the tray or by starting a second copy came back where it was hidden. The window
  is now centred on its screen when PassVault starts, when it is shown again from the tray (or after being
  minimised), and when it changes size between the unlock screen and the vault. A window that is already
  on screen is not moved when it is only brought to the front. On Wayland the desktop decides where
  windows go, so nothing changes there.

## [0.2.1] - 2026-12-16

Fixes PassVault not starting on some Windows computers, stops it from starting a second copy, and lets
the Windows installer replace a copy that is running in the tray.

### Fixed
- **Only one PassVault runs.** Starting PassVault while it is already running used to start another copy,
  each with its own tray icon; with "Start minimised" the new copy showed nothing, so double-clicking
  again piled up more of them, and with "Close to tray" closing a window only hid it. Now a second start
  brings the running copy's window to the front and exits. It uses a lock file in the settings folder (a
  portable copy has its own), so it works without network access and a crash leaves nothing behind.
- **The Windows installer replaces a running PassVault.** A copy kept in the tray did not obey the
  installer's request to close, so an upgrade or uninstall could not replace `passvault.exe`. The installer
  and the uninstaller now stop it first.
- **Windows: "LoadLibrary failed with error 126: The specified module could not be found."** On some
  Windows computers (an incomplete or generic graphics driver, a remote desktop session, a virtual
  machine) PassVault showed this error and never opened its window. Windows raised it itself while
  PassVault asked the graphics card for OpenGL, so the program could not recover from it. On Windows
  PassVault now draws on the processor and never asks for OpenGL. The only visible difference is that
  the soft shadows under pop-ups and cards are not drawn. To use the graphics card again, set the
  environment variable `SLINT_BACKEND=femtovg` before starting PassVault. Linux and macOS are unchanged.

## [0.2.0] - 2026-12-16

Adds start at sign-in, installers and packages, more themes, a choice of table columns and a shortcuts
page, and fixes buttons that needed a second click.

### Added
- **Themes.** Settings > Appearance offers light styles (default, soft, high contrast), dark styles
  (default, dimmed, midnight, high contrast) and six accent colours.
- **Keyboard shortcuts** are listed in Settings > Keyboard shortcuts.
- **Table columns.** The table view can show up to 13 optional columns, chosen in the table and
  remembered; they fill a wide window.
- A hint in Settings where the window system cannot report minimising (Wayland), so "lock when
  minimised" cannot work there.
- **Start when I sign in.** A new switch in Settings > Window and tray opens PassVault each time you log
  in to your computer (combine it with "Start minimised" to keep it in the tray, locked). It writes only
  to your own startup list: an autostart entry on Linux, a launch agent on macOS and a `Run` value for
  the current user on Windows. It is unavailable in portable mode.
- **Installers.** Releases now include a Windows installer (`…-setup.exe`, per user, with an uninstaller
  and an optional start-at-sign-in choice) and Linux `.deb`, `.rpm` and `.AppImage` files for x86-64 and arm64.
  The `.zip` and `.tar.gz` archives stay. Uninstalling never deletes vaults or settings.

### Fixed
- Buttons, switches and selection pills no longer need a second click; the pills have proper spacing.
- Password-field buttons are centred; the notes box of a new entry is shorter; the first window is
  smaller and a returning user is asked to unlock directly.
- Drop-down lists and menus close when the window is resized instead of staying in the old place.
- The taskbar icon and application id match the tray icon on Linux.
- A smaller release binary (size-optimised build).

## [0.1.1] - 2026-12-16

Adds import from CSV files, makes it possible to remove a key file again on the KeePass import form, and
fixes drop-down lists that stayed open.

### Added
- Import from a CSV file, next to the KeePass import. The import screen now starts with a choice between
  a KeePass database and a CSV file. For a CSV file PassVault reads the headings and guesses what each
  column holds (the exports of Chrome, Edge, Firefox, Bitwarden, LastPass, 1Password, KeePass and
  KeePassXC are recognised); you see every column with a sample value and can change it, or skip it,
  before anything is created. Titles, user names, passwords, addresses, notes, groups (also nested, as
  `Work/Cloud`), tags and one-time codes can be imported; any other column is kept as a custom field.
  Passwords are never shown in the preview. Separators other than a comma, a byte-order mark and quoted
  values with line breaks are understood. A file that is not UTF-8 text, or whose quotes are never
  closed, is refused with a reason instead of being half-read. A new fuzz target, `csv_import`, covers
  the reader.
- A key file chosen on the KeePass import form can now be removed again (the ✕ beside it), and a wrong
  password with a key file chosen now says that a database which opens with a password alone must not
  have one.

### Fixed
- The drop-down lists (the group in the entry editor, the new column choices) stayed open after a choice
  was made, and could run off the bottom of the window; they now close, and open upward when there is no
  room below.

## [0.1.0] - 2026-12-16

The first version with a desktop application. `passvault` runs on Windows, Linux and macOS, with no web
engine and no networking code. It is built on the headless core (vault model, file store, KeePass import)
and comes with the `pvault` command-line tool. The programs are not code-signed yet: see
`docs/RELEASING.md` for how to verify a download.

### Added

**The desktop application (`passvault`)**
- Create a vault, open one, or import a KeePass file (KDBX 3 and 4). A key file can be used as a second
  factor. Recently opened vaults are remembered.
- The unlock and welcome screens open in a small window; after unlocking, the window returns to the size
  it had before (and to maximised, if it was).
- A library with groups, tags, favourites, entries that are about to expire, and a recycle bin that can
  restore what was deleted. Entries have custom fields, notes, expiry dates and earlier versions.
- A list with a detail panel, or a table. In the table you choose the columns, sort by clicking a title,
  and drag the borders between column titles to set their widths (double-click a border to give the
  width back to the layout). Chosen columns and widths are remembered. Several rows can be ticked to move
  them to a group or to the recycle bin.
- Search as you type, over titles, user names, addresses, tags and notes (never passwords).
- One-time codes with a countdown, and a password and passphrase generator.
- Copying a password or a code clears the clipboard after a time you choose, and asks the system to keep it
  out of clipboard history where it supports that.
- Locks after a time without use, and when the window is minimised (not on Wayland, which does not report
  minimising; the settings say so there). A tray icon offers Lock, Generate and Quit.
- A sidebar that hides in a narrow window and opens over the list with a handle in the header.
- Light, dark and system colour modes with extra light and dark styles and six accent colours; the
  window's title bar follows the choice. A page in the settings lists every keyboard shortcut.
- Settings in one small file. Next to the program, a file called `portable.flag` keeps the settings there
  instead.

**The core and the command-line tool**
- Vault model in `vault-core`: nested groups, entries with custom fields, tags, expiry, history,
  attachments and a recycle bin that restores exactly what was deleted together. The payload is a strict
  CBOR document, specified in `docs/FORMAT.md` section 5.
- Password and passphrase generator (EFF large wordlist, uniform rejection sampling, strength estimate).
- One-time codes (TOTP, RFC 6238) with SHA-1/256/512, checked against the RFC test vectors, and
  `otpauth://` address parsing.
- Search over title, user name, address, tags and notes (never passwords), ranked, fast enough to run on
  every keystroke: 0.8 ms for 10,000 entries.
- `vault-store`: atomic saves, a single-writer lock, detection of changes made by other programs, and
  rolling backups.
- `vault-import`: KeePass 2 import (KDBX 3.1 and 4, AES / ChaCha20, AES-KDF / Argon2d / Argon2id, key
  files), including history, attachments, the recycle bin and one-time-password fields. Refuses
  unreasonable key-derivation costs before running them, and verifies the KDBX 3 header checksum that the
  underlying library does not.
- `pvault` commands: `gen`, `new`, `verify`, `list`, `show`, `totp`, `add`, `import-kdbx`.
- Fuzz targets for the payload decoder, one-time-code parsing and the KeePass importer.
- `THIRD_PARTY_NOTICES.md`: the word list, the fonts, the icons and the licences of the dependencies.

### Decided
- Typed passwords are normalised with Unicode NFKC before use, so one password works on every platform
  and keyboard (`docs/FORMAT.md` section 9). Passwords of KeePass files are deliberately not normalised.

### Known limits
- Not code-signed. Windows SmartScreen and macOS Gatekeeper warn on first start; check the download
  against `SHA256SUMS`. Releases made from a public repository also carry a build-provenance
  attestation.
- macOS ships as a plain program, not an `.app`, and the Windows program has no icon of its own.
- Not yet in the application: a password health report, renaming or deleting groups, attachments, locking
  when the computer sleeps, opening addresses in a browser (the address is copied instead), and screen
  reader support.
- The program contains no networking code, checked by a dependency denylist and by a test that traces
  system calls. A kernel-level block on Linux is planned for a later version, not part of this one.
- The desktop program is about 20 MB, above the 15 MB that was aimed for.

## [0.0.1] - 2026-12-15

First tagged build. Foundations only; there is no graphical application yet.

### Added
- `vault-core`: the PassVault file format (version 1), Argon2id key derivation with enforced minimum and
  maximum cost, XChaCha20-Poly1305 encryption with a fresh salt and nonce on every save, and strict,
  authenticated header parsing. Written without `unsafe` code.
- Byte-exact specification in `docs/FORMAT.md`, with known-answer test vectors generated by an
  independent Python implementation.
- `pvault` command-line helper with `selftest` and `inspect`.
- `cargo-fuzz` targets for header parsing, decryption and round-trips.
- Continuous integration (fmt, clippy, tests on Linux/Windows/macOS, dependency policy, advisory audit,
  a Linux system-call check that the program opens no internet sockets, fuzz smoke test).
- Tag-triggered release workflow: builds for Windows x64, Linux x64/arm64 and macOS arm64, with
  `SHA256SUMS` and build-provenance attestations.
- Project documents: plan, threat model, releasing guide, security policy, GPL-3.0-only license.

[Unreleased]: https://github.com/santbohara/PassVault/compare/v0.5.1...HEAD
[0.5.1]: https://github.com/santbohara/PassVault/releases/tag/v0.5.1
[0.5.0]: https://github.com/santbohara/PassVault/releases/tag/v0.5.0
[0.4.0]: https://github.com/santbohara/PassVault/releases/tag/v0.4.0
[0.3.0]: https://github.com/santbohara/PassVault/releases/tag/v0.3.0
[0.2.1]: https://github.com/santbohara/PassVault/releases/tag/v0.2.1
[0.2.0]: https://github.com/santbohara/PassVault/releases/tag/v0.2.0
[0.1.1]: https://github.com/santbohara/PassVault/releases/tag/v0.1.1
[0.1.0]: https://github.com/santbohara/PassVault/releases/tag/v0.1.0
[0.0.1]: https://github.com/santbohara/PassVault/releases/tag/v0.0.1
