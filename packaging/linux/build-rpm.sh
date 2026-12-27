#!/usr/bin/env bash
# Builds passvault-<version>-<release>.<arch>.rpm from already-built programs.
#
#   packaging/linux/build-rpm.sh <version> <x86_64|aarch64> <folder with passvault and pvault> <output folder>
#
# Needs `rpmbuild` (on Ubuntu: apt-get install rpm). A pre-release version like 0.5.0-rc.1 becomes
# Version 0.5.0 with Release 0.rc.1, which rpm sorts before the final 0.5.0 (Release 1).
set -euo pipefail

version="${1:?version}"; arch="${2:?architecture (x86_64 or aarch64)}"; bindir="${3:?folder with the programs}"; out="${4:?output folder}"
mkdir -p "$out"; out="$(cd "$out" && pwd)"; bindir="$(cd "$bindir" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"
case "$arch" in x86_64|aarch64) ;; *) echo "unknown architecture: $arch" >&2; exit 1 ;; esac

if [[ "$version" == *-* ]]; then
  rpmver="${version%%-*}"; rpmrel="0.${version#*-}"
else
  rpmver="$version"; rpmrel="1"
fi
rpmrel="${rpmrel//-/.}"

work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
stage="$work/stage"; mkdir -p "$stage"
cp "$bindir/passvault" "$bindir/pvault" "$stage/"
cp "$here/passvault.desktop" "$root/README.md" "$root/LICENSE" "$stage/"
cp -r "$here/icons" "$stage/"

rpmbuild -bb "$here/passvault.spec" \
  --target "${arch}-linux" \
  --define "_topdir $work/top" \
  --define "pv_version $rpmver" \
  --define "pv_release $rpmrel" \
  --define "pv_stage $stage"

mkdir -p "$out"
cp "$work"/top/RPMS/"$arch"/*.rpm "$out/"
ls "$out"/passvault-"$rpmver"-"$rpmrel"."$arch".rpm
