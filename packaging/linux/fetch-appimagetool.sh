#!/usr/bin/env bash
# Downloads appimagetool, checks it against a pinned SHA-256 and prints the path of the checked file.
#
#   packaging/linux/fetch-appimagetool.sh <x86_64|aarch64> <folder to put it in>
#
# The release pipeline runs this tool while building, so it is pinned to one release and one checksum:
# if the download differs by a single byte, the build stops. To upgrade, pick a new tag from
# https://github.com/AppImage/appimagetool/releases (never the moving "continuous" one), download the
# files, compare the checksums with the ones GitHub lists for the release assets, and change the three
# values below together.
set -euo pipefail

arch="${1:?x86_64 or aarch64}"; dest="${2:?folder}"
version="1.9.1"
case "$arch" in
  x86_64)  sha256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0" ;;
  aarch64) sha256="f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158" ;;
  *) echo "unknown architecture: $arch" >&2; exit 1 ;;
esac

mkdir -p "$dest"
file="$dest/appimagetool-${arch}.AppImage"
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
  --output "$file" \
  "https://github.com/AppImage/appimagetool/releases/download/${version}/appimagetool-${arch}.AppImage"
echo "${sha256}  ${file}" | sha256sum --check --status || {
  echo "::error::appimagetool ${version} (${arch}) does not match its pinned checksum" >&2
  rm -f "$file"
  exit 1
}
chmod +x "$file"
echo "$file"
