#!/usr/bin/env bash
# Builds passvault_<version>_<arch>.deb from already-built programs.
#
#   packaging/linux/build-deb.sh <version> <amd64|arm64> <folder with passvault and pvault> <output folder>
#
# A .deb is an `ar` archive of three files, so this needs only ar, tar and gzip, not dpkg. CI checks the
# result with `dpkg-deb --info` and `--contents`. A pre-release version like 0.5.0-rc.1 becomes 0.5.0~rc.1
# so that it sorts before 0.5.0.
set -euo pipefail

version="${1:?version}"; arch="${2:?architecture (amd64 or arm64)}"; bindir="${3:?folder with the programs}"; out="${4:?output folder}"
mkdir -p "$out"; out="$(cd "$out" && pwd)"; bindir="$(cd "$bindir" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"
case "$arch" in amd64|arm64) ;; *) echo "unknown architecture: $arch" >&2; exit 1 ;; esac
debver="${version//-/\~}"

work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
data="$work/data"
install -Dm755 "$bindir/passvault" "$data/usr/bin/passvault"
install -Dm755 "$bindir/pvault" "$data/usr/bin/pvault"
install -Dm644 "$here/passvault.desktop" "$data/usr/share/applications/passvault.desktop"
# Every icon size the desktop may ask for (made by tools/gen_app_icon.py).
for icon in "$here"/icons/hicolor/*/apps/passvault.*; do
  install -Dm644 "$icon" "$data/usr/share/icons/${icon#"$here"/icons/}"
done
install -Dm644 "$root/README.md" "$data/usr/share/doc/passvault/README.md"
install -Dm644 "$root/LICENSE" "$data/usr/share/doc/passvault/copyright"

size_kib="$(du -sk "$data" | cut -f1)"
mkdir -p "$work/control"
cat > "$work/control/control" <<CONTROL
Package: passvault
Version: ${debver}
Architecture: ${arch}
Maintainer: Sant Bohara <santbohara@users.noreply.github.com>
Installed-Size: ${size_kib}
Depends: libc6 (>= 2.35)
Recommends: libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libgl1
Section: utils
Priority: optional
Homepage: https://github.com/santbohara/PassVault
Description: Offline password manager
 PassVault keeps your passwords in one encrypted file on your computer.
 It never connects to the internet: no accounts, no sync, no telemetry.
 This package installs the desktop app (passvault) and the command line
 tool (pvault).
CONTROL
# md5sums let `dpkg --verify` and debsums notice damaged files.
(cd "$data" && find . -type f -printf '%P\0' | sort -z | xargs -0 md5sum) > "$work/control/md5sums"

tar_opts=(--owner=0 --group=0 --numeric-owner --sort=name --mtime='UTC 2020-01-01')
tar "${tar_opts[@]}" -C "$work/control" -czf "$work/control.tar.gz" .
tar "${tar_opts[@]}" -C "$data" -czf "$work/data.tar.gz" .
printf '2.0\n' > "$work/debian-binary"

mkdir -p "$out"
deb="$out/passvault_${debver}_${arch}.deb"
rm -f "$deb"
# The order matters: debian-binary first, then control, then data.
(cd "$work" && ar rc "$deb" debian-binary control.tar.gz data.tar.gz)
echo "$deb"
