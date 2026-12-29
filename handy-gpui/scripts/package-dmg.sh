#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
GPUI_DIR="$ROOT_DIR/handy-gpui"
VERSION="$(awk -F '"' '/^version = / { print $2; exit }' "$GPUI_DIR/Cargo.toml")"
APP_NAME="Handy"
BUNDLE_ID="com.pais.handy"
DIST_DIR="$GPUI_DIR/dist"
STAGE_DIR="$DIST_DIR/dmg-stage"
APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
DMG_NAME="Handy_${VERSION}_aarch64_GPUI.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"

echo "==> Building $APP_NAME GPUI v$VERSION (Apple Silicon arm64)..."
if [[ "$(uname -m)" == "arm64" ]]; then
  (
    cd "$GPUI_DIR"
    CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build --release
  )
  BIN_PATH="$GPUI_DIR/target/release/handy-gpui"
else
  (
    cd "$GPUI_DIR"
    CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build --release --target aarch64-apple-darwin
  )
  BIN_PATH="$GPUI_DIR/target/aarch64-apple-darwin/release/handy-gpui"
fi

if [[ ! -f "$BIN_PATH" ]]; then
  echo "ERROR: Release binary not found at $BIN_PATH" >&2
  exit 1
fi
ARCHS="$(lipo -archs "$BIN_PATH")"
if [[ "$ARCHS" != *"arm64"* ]]; then
  echo "ERROR: Expected arm64 binary, got: $ARCHS" >&2
  exit 1
fi

echo "==> Assembling ${APP_NAME}.app bundle..."
rm -rf "$APP_BUNDLE" "$STAGE_DIR" "$DMG_PATH"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources" "$STAGE_DIR"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
chmod +x "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
cp "$ROOT_DIR/src-tauri/icons/icon.icns" "$APP_BUNDLE/Contents/Resources/icon.icns"

cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>icon.icns</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>Handy needs access to your microphone for local offline voice dictation.</string>
    <key>NSAppleEventsUsageDescription</key>
    <string>Handy uses Accessibility/AppleEvents to paste transcribed text into active apps.</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF

echo "==> Ad-hoc code signing ${APP_NAME}.app..."
codesign --force --deep --sign - --entitlements "$ROOT_DIR/src-tauri/Entitlements.plist" "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "==> Creating DMG image ($DMG_NAME)..."
cp -R "$APP_BUNDLE" "$STAGE_DIR/${APP_NAME}.app"
ln -s /Applications "$STAGE_DIR/Applications"

hdiutil create \
  -volname "${APP_NAME} ${VERSION}" \
  -srcfolder "$STAGE_DIR" \
  -ov \
  -format UDZO \
  -imagekey zlib-level=9 \
  "$DMG_PATH"

rm -rf "$STAGE_DIR"
ls -lh "$DMG_PATH"
shasum -a 256 "$DMG_PATH"
