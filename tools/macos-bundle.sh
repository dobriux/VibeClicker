#!/usr/bin/env bash
# Build VibeClicker.app for macOS (Apple Silicon + Intel in one app) and
# package it. Run on a Mac from the repository root:
#
#   tools/macos-bundle.sh 0.2.5
#
# Writes to dist/:
#   VibeClicker-macOS.dmg          what people download (drag to Applications)
#   VibeClicker-macOS.zip          what the app's updater downloads
#   *.sha256                       checksums for both
#
# The app is signed ad hoc (no Apple Developer ID), so the first time it is
# opened macOS asks the user to confirm; see the README.
set -euo pipefail

version="${1:?usage: tools/macos-bundle.sh VERSION}"
export MACOSX_DEPLOYMENT_TARGET=11.0

for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --target "$target"
done

work="target/macos-bundle"
app="$work/VibeClicker.app"
rm -rf "$work" dist/VibeClicker-macOS.*
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist

# One binary for both kinds of Mac.
lipo -create -output "$app/Contents/MacOS/VibeClicker" \
  target/aarch64-apple-darwin/release/vibeclicker \
  target/x86_64-apple-darwin/release/vibeclicker

# App icon from the 256 px PNG.
iconset="$work/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 64 128 256; do
  sips -z "$size" "$size" assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
done
cp "$iconset/icon_32x32.png" "$iconset/icon_16x16@2x.png"
cp "$iconset/icon_64x64.png" "$iconset/icon_32x32@2x.png"
cp "$iconset/icon_256x256.png" "$iconset/icon_128x128@2x.png"
rm "$iconset/icon_64x64.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>VibeClicker</string>
    <key>CFBundleDisplayName</key>
    <string>VibeClicker</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.dobriux.vibeclicker</string>
    <key>CFBundleExecutable</key>
    <string>VibeClicker</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

# For the updater: a zip that keeps the bundle intact.
ditto -c -k --keepParent "$app" dist/VibeClicker-macOS.zip

# For people: a disk image with the app and a shortcut to Applications.
dmg_root="$work/dmg"
mkdir -p "$dmg_root"
cp -R "$app" "$dmg_root/"
ln -s /Applications "$dmg_root/Applications"
hdiutil create -volname "VibeClicker" -srcfolder "$dmg_root" -ov -format UDZO \
  dist/VibeClicker-macOS.dmg >/dev/null

for f in dist/VibeClicker-macOS.zip dist/VibeClicker-macOS.dmg; do
  shasum -a 256 "$f" | cut -d' ' -f1 | tr -d '\n' > "$f.sha256"
done
ls -l dist/
