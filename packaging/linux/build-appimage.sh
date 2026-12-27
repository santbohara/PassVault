#!/usr/bin/env bash
# Builds PassVault-<version>-<arch>.AppImage from already-built programs.
#
#   APPIMAGETOOL=/path/to/appimagetool \
#     packaging/linux/build-appimage.sh <version> <x86_64|aarch64> <folder with passvault and pvault> <output folder>
#
# An AppImage is one file that runs without installing: chmod +x and start it. When it runs, the AppImage
# runtime sets APPIMAGE to the file's own path, which PassVault uses for "start when I sign in".
# The tool is passed in (not downloaded here) so the release pipeline can pin and verify it.
set -euo pipefail

version="${1:?version}"; arch="${2:?architecture (x86_64 or aarch64)}"; bindir="${3:?folder with the programs}"; out="${4:?output folder}"
tool="${APPIMAGETOOL:?set APPIMAGETOOL to the appimagetool program}"
mkdir -p "$out"; out="$(cd "$out" && pwd)"; bindir="$(cd "$bindir" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"
case "$arch" in x86_64|aarch64) ;; *) echo "unknown architecture: $arch" >&2; exit 1 ;; esac

work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
app="$work/PassVault.AppDir"
install -Dm755 "$bindir/passvault" "$app/usr/bin/passvault"
install -Dm755 "$bindir/pvault" "$app/usr/bin/pvault"
install -Dm644 "$here/passvault.desktop" "$app/passvault.desktop"
install -Dm644 "$here/icons/hicolor/256x256/apps/passvault.png" "$app/passvault.png"
for icon in "$here"/icons/hicolor/*/apps/passvault.*; do
  install -Dm644 "$icon" "$app/usr/share/icons/${icon#"$here"/icons/}"
done
install -Dm644 "$here/passvault.desktop" "$app/usr/share/applications/passvault.desktop"
ln -s passvault.png "$app/.DirIcon"
cat > "$app/AppRun" <<'APPRUN'
#!/bin/sh
here="$(dirname "$(readlink -f "$0")")"
exec "$here/usr/bin/passvault" "$@"
APPRUN
chmod 755 "$app/AppRun"

mkdir -p "$out"
file="$out/PassVault-${version}-${arch}.AppImage"
# --appimage-extract-and-run lets the tool itself run on machines without FUSE, such as CI runners.
ARCH="$arch" "$tool" --appimage-extract-and-run --no-appstream "$app" "$file"
echo "$file"
