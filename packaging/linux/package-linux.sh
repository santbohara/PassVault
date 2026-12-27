#!/usr/bin/env bash
# Builds the .deb and .rpm for one architecture and checks them with the distributions' own tools.
#
#   packaging/linux/package-linux.sh <version> <amd64|arm64> <folder with passvault and pvault> <output folder>
#
# Used by the release workflow and by CI (so a broken package shows up before a tag, not during one).
# Needs: ar, tar, gzip, dpkg-deb, rpmbuild and rpm (on Ubuntu: apt-get install rpm).
set -euo pipefail

version="${1:?version}"; deb_arch="${2:?amd64 or arm64}"; bindir="${3:?folder with the programs}"; out="${4:?output folder}"
here="$(cd "$(dirname "$0")" && pwd)"
case "$deb_arch" in
  amd64) rpm_arch="x86_64" ;;
  arm64) rpm_arch="aarch64" ;;
  *) echo "unknown architecture: $deb_arch" >&2; exit 1 ;;
esac

deb="$("$here/build-deb.sh" "$version" "$deb_arch" "$bindir" "$out")"
rpm="$("$here/build-rpm.sh" "$version" "$rpm_arch" "$bindir" "$out" | tail -n 1)"

# Every icon in the source tree must end up in both packages.
mapfile -t icons < <(cd "$here/icons" && find hicolor -type f -name 'passvault.*' | sort)
[ "${#icons[@]}" -gt 0 ] || { echo "::error::no icons in $here/icons"; exit 1; }

echo "== checking $deb"
dpkg-deb --info "$deb"
contents="$(dpkg-deb --contents "$deb")"
echo "$contents"
for f in ./usr/bin/passvault ./usr/bin/pvault ./usr/share/applications/passvault.desktop \
         "${icons[@]/#/./usr/share/icons/}"; do
  grep -q " $f\$" <<<"$contents" || { echo "::error::$f is missing from the .deb"; exit 1; }
done

echo "== checking $rpm"
rpm -qp --info "$rpm"
listing="$(rpm -qpl "$rpm")"
echo "$listing"
for f in /usr/bin/passvault /usr/bin/pvault /usr/share/applications/passvault.desktop \
         "${icons[@]/#//usr/share/icons/}"; do
  grep -qx "$f" <<<"$listing" || { echo "::error::$f is missing from the .rpm"; exit 1; }
done
rpm -qp --requires "$rpm"
