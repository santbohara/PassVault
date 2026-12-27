# Releasing PassVault

A release is a **git tag**. Pushing a tag named `vX.Y.Z` (or `vX.Y.Z-rc.N`) starts
`.github/workflows/release.yml`, which verifies, builds, checksums, attests and publishes everything.
Nobody uploads files by hand.

## Cutting a release

1. Put the version change (steps 2 and 3) in the pull request that holds the last change going into the
   release, so that everything is tested in one run. If that one is already merged, open one for it.
2. Set the new version in the root `Cargo.toml` (`[workspace.package] version`) and run
   `cargo check` so `Cargo.lock` follows.
3. Move the items under `## [Unreleased]` in `CHANGELOG.md` to a new `## [X.Y.Z] - YYYY-MM-DD` section.
   The release notes are taken from that section, and the workflow fails if it is missing.
4. `main` only takes changes through a pull request. Commit on a branch, push it, open a pull request
   and merge it once its checks have passed. Nothing runs again on `main`. If another pull request was
   merged after those checks ran, run **CI** on `main` by hand first (Actions, CI, Run workflow).
5. Update your copy (`git switch main && git pull`), then tag and push:

   ```bash
   git tag -s vX.Y.Z -m "PassVault X.Y.Z"   # or -a if you do not sign tags
   git push origin vX.Y.Z
   ```

6. Watch the **Release** workflow. When it finishes, the GitHub Release exists with all files attached.

Tags containing a hyphen (`v0.5.0-rc.1`, `v0.2.0-beta.1`) are published as **pre-releases**.

## What the workflow does

| Stage | What happens | Fails the release if... |
|---|---|---|
| **verify** | Checks the tag equals the version in `Cargo.toml`; runs fmt, clippy, tests, `cargo deny`, `cargo audit`; extracts notes from `CHANGELOG.md`. | the tag and version differ, a check fails, or the notes are missing |
| **build** | `cargo build --release --locked` of the desktop app (`passvault`) and the command line tool (`pvault`) for Windows x64, Linux x64, Linux arm64 and macOS arm64; prints the binary sizes; packages each (`.zip` and an Inno Setup installer on Windows, `.tar.gz` plus `.deb`, `.rpm` and `.AppImage` on Linux, `.tar.gz` holding `PassVault.app` on macOS); runs `selftest` on the freshly built `pvault`. | a build fails or the smoke test fails |
| **publish** | Writes `SHA256SUMS`, creates build-provenance attestations (only when the repository is public, see below), creates the GitHub Release with the files and notes. | any earlier stage failed (nothing is published) |

Only first-party GitHub actions (`actions/*`) are used, each pinned to a commit SHA. The release is
created with the `gh` CLI that is preinstalled on GitHub's runners; there is no third-party release
action in the chain.

## What is in each archive

| Archive | Contents |
|---|---|
| `passvault-vX.Y.Z-windows-x64.zip` | `passvault.exe` (the app), `pvault.exe` (command line), `LICENSE`, `README.md` |
| `passvault-vX.Y.Z-linux-x64.tar.gz`, `…-linux-arm64.tar.gz` | `passvault`, `pvault`, `LICENSE`, `README.md`, plus `passvault.desktop` and the `icons` folder for the desktop menu and taskbar |
| `passvault-vX.Y.Z-windows-x64-setup.exe` | The Windows installer (built from `packaging/windows/passvault.iss`): per-user by default, Start menu entry, uninstaller in Apps, optional "start when I sign in". It never deletes vaults or settings. Unsigned, so Windows SmartScreen warns like it does for the `.zip`. |
| `passvault_X.Y.Z_amd64.deb`, `…_arm64.deb` | Debian-family package (`packaging/linux/build-deb.sh`): programs in `/usr/bin`, menu entry and icons in every size. |
| `passvault-X.Y.Z-1.x86_64.rpm`, `….aarch64.rpm` | Fedora/openSUSE-family package (`packaging/linux/passvault.spec`). |
| `PassVault-X.Y.Z-x86_64.AppImage`, `…-aarch64.AppImage` | One file that runs without installing (`packaging/linux/build-appimage.sh`). Built with `appimagetool` 1.9.1, which the workflow downloads and checks against a pinned SHA-256 (`packaging/linux/fetch-appimagetool.sh`) before use. To upgrade it, change the version and both checksums together. |
| `passvault-vX.Y.Z-macos-arm64.tar.gz` | `PassVault.app` (the app, with its icon; built by `packaging/macos/make-app.sh` and signed ad hoc), `pvault`, `LICENSE`, `README.md` |

On Linux the desktop file expects `passvault` on the `PATH`. To install for one user: copy the program
to `~/.local/bin/`, `passvault.desktop` to `~/.local/share/applications/` and the contents of
`icons/hicolor` to `~/.local/share/icons/hicolor/`.

## The icon

Every icon file is drawn by `tools/gen_app_icon.py` from one design, and the results are committed: the
window icon and in-app logo, the tray images, the Linux icon sizes, the Windows `.ico` and the macOS
`.icns`. To change the icon, change the script, run `python3 tools/gen_app_icon.py`, and commit what it
writes.

A pre-release tag such as `v0.5.0-rc.1` becomes version `0.5.0~rc.1` in the `.deb` and release `0.rc.1` in
the `.rpm`, so the final release replaces it.

A pull request that changes the packaging runs the **Packages** workflow, which builds the `.deb`,
`.rpm`, AppImage, macOS app bundle and Windows installer, so a broken script is found before a tag.
A package cannot remove a user's own autostart entry; a leftover entry points at a program that is gone and
is ignored by the desktop. The Windows uninstaller removes it.

## Trying a build without a tag

The **Packages** workflow (`packages.yml`) builds the two programs and their installers on Windows,
Linux and macOS on demand: open the repository's **Actions** tab, choose **Packages**, press
**Run workflow**, and
download the `passvault-ci-<system>` file at the bottom of the finished run. These are test builds,
kept for 7 days: unsigned, no checksums, no attestation. Share only files from a real release.

## Verifying a download

```bash
# 1. Integrity: the checksum list matches the file you downloaded
sha256sum --check --ignore-missing SHA256SUMS

# 2. Provenance: the file was built by this repository's release workflow
gh attestation verify <downloaded-file> --repo santbohara/PassVault
```

Step 2 works only for releases that have an attestation. GitHub does not offer attestations for private
repositories owned by a user, so the workflow skips that step there and adds a line to the release notes
saying so. A release made while the repository is private has the checksums only; later releases made after
it becomes public have both.

## Unsigned binaries (v0.x)

Releases are **not code-signed** yet (decision D3), so:

- **Windows** SmartScreen shows "Windows protected your PC": choose *More info → Run anyway*.
- **macOS** Gatekeeper blocks the first launch: right-click the app, choose *Open*, or run
  `xattr -d com.apple.quarantine <app>`.
- **Linux** has no equivalent prompt.

The checksum and attestation above are the way to confirm you have the genuine file. Signing and
notarisation are planned for the v1.0.0 milestone.

## If something goes wrong

- A job that ends as *cancelled* with "The job was not acquired by Runner of type hosted" never started:
  GitHub had no machine free (seen with macOS). Nothing is wrong with the code; use **Re-run failed jobs**.
- A failed run before **publish** leaves no release: fix the problem on `main` (through a pull request), delete the tag
  (`git push --delete origin vX.Y.Z && git tag -d vX.Y.Z`), and tag again.
- Never move or reuse a tag that has a published release. Publish a new patch version instead; people
  may already have the old files and their checksums.
- A bad release can be marked as a pre-release or deleted on GitHub, and the next patch version
  announced in `CHANGELOG.md`.
