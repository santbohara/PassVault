#!/usr/bin/env bash
# Builds PassVault.app from an already-built program.
#
#   packaging/macos/make-app.sh <version> <folder with passvault> <output folder>
#
# macOS shows a program's icon (in Finder, the Dock and the application switcher) only when it sits in such
# a bundle. The icon is made by tools/gen_app_icon.py. The bundle gets an ad-hoc signature, which needs no
# Apple account and does not remove the "unidentified developer" warning.
set -euo pipefail

version="${1:?version}"; bindir="${2:?folder with passvault}"; out="${3:?output folder}"
here="$(cd "$(dirname "$0")" && pwd)"
# macOS wants three numbers here, so a pre-release suffix such as -rc.1 is left off.
short="${version%%-*}"

app="$out/PassVault.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bindir/passvault" "$app/Contents/MacOS/passvault"
chmod 755 "$app/Contents/MacOS/passvault"
cp "$here/passvault.icns" "$app/Contents/Resources/passvault.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key><string>PassVault</string>
	<key>CFBundleDisplayName</key><string>PassVault</string>
	<key>CFBundleIdentifier</key><string>org.passvault.app</string>
	<key>CFBundleExecutable</key><string>passvault</string>
	<key>CFBundleIconFile</key><string>passvault</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>${short}</string>
	<key>CFBundleVersion</key><string>${short}</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
	<key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
if command -v codesign >/dev/null; then
  codesign --force --sign - "$app"
fi
echo "$app"
