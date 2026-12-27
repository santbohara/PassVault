#!/usr/bin/env bash
# Looks inside a finished AppImage without starting it (the app needs a window system, which a build
# machine does not have): the launcher, the program, the desktop entry and the icon must be there.
#
#   packaging/linux/check-appimage.sh <file.AppImage>
set -euo pipefail

image="$(readlink -f "${1:?AppImage file}")"
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
chmod +x "$image"
(cd "$work" && "$image" --appimage-extract >/dev/null)
for f in AppRun usr/bin/passvault usr/bin/pvault passvault.desktop passvault.png .DirIcon \
         usr/share/applications/passvault.desktop usr/share/icons/hicolor/32x32/apps/passvault.png \
         usr/share/icons/hicolor/256x256/apps/passvault.png; do
  [ -e "$work/squashfs-root/$f" ] || { echo "::error::$f is missing from the AppImage"; exit 1; }
done
echo "AppImage looks complete: $(du -h "$image" | cut -f1)"
