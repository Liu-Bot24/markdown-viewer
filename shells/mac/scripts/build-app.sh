#!/usr/bin/env bash
set -euo pipefail

MAC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
ROOT="$(cd "$MAC_DIR/../.." && pwd -P)"
cd "$ROOT"

VERSION="$(node -p "JSON.parse(require('fs').readFileSync('package.json','utf8')).version")"

echo "==> Building macOS renderer..."
node shells/mac/scripts/build-renderer.mjs

echo "==> Building Swift binary (release)..."
if [ "${UNIVERSAL:-0}" = "1" ]; then
  swift build -c release ${SWIFT_BUILD_FLAGS:-} --arch arm64 --arch x86_64 --package-path shells/mac
  BIN="shells/mac/.build/apple/Products/Release/mdview"
else
  swift build -c release ${SWIFT_BUILD_FLAGS:-} --package-path shells/mac
  BIN="shells/mac/.build/release/mdview"
fi

APP="dist/MD Viewer.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/renderer"

cp "$BIN" "$APP/Contents/MacOS/mdview"
chmod +x "$APP/Contents/MacOS/mdview"

cp shells/mac/Resources/Info.plist "$APP/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$VERSION" "$APP/Contents/Info.plist"

if [ -f shells/mac/Resources/AppIcon.icns ]; then
  cp shells/mac/Resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
fi

rsync -a --exclude='*.map' dist/renderer-mac/ "$APP/Contents/Resources/renderer/"

cp shells/mac/bin/mdview dist/mdview
chmod +x dist/mdview

echo "==> Ad-hoc signing $APP..."
codesign --force --sign - "$APP"

echo "==> Built: $APP ($(du -sh "$APP" | cut -f1))"
