#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(awk -F'"' '/^version =/{print $2; exit}' "$ROOT_DIR/Cargo.toml")"
ARCH="$(uname -m)"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/QuteBee.app"
ZIP_PATH="$DIST_DIR/QuteBee-${VERSION}-macos-${ARCH}.zip"

cd "$ROOT_DIR"
cargo build --release -p qutebee-gui

rm -rf "$APP_BUNDLE" "$ZIP_PATH"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$ROOT_DIR/target/release/qutebee" "$APP_BUNDLE/Contents/MacOS/qutebee"
chmod +x "$APP_BUNDLE/Contents/MacOS/qutebee"
cp "$ROOT_DIR/assets/qutebee.icns" "$APP_BUNDLE/Contents/Resources/qutebee.icns"
cp -R "$ROOT_DIR/qb-bios" "$APP_BUNDLE/Contents/Resources/qb-bios"

cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>qutebee</string>
  <key>CFBundleIconFile</key>
  <string>qutebee.icns</string>
  <key>CFBundleIdentifier</key>
  <string>org.qutebee.emulator</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>QuteBee</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

# Ad-hoc signature so macOS launches the local bundle cleanly
if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_BUNDLE"
fi

mkdir -p "$DIST_DIR/stage-macos"
rm -rf "$DIST_DIR/stage-macos"/*
cp -R "$APP_BUNDLE" "$DIST_DIR/stage-macos/"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE" "$ROOT_DIR/THIRD_PARTY_LICENSES.md" "$DIST_DIR/stage-macos/"

(cd "$DIST_DIR/stage-macos" && zip -r -y "$ZIP_PATH" .)
rm -rf "$DIST_DIR/stage-macos"

echo "Built macOS bundle: $APP_BUNDLE"
echo "Built archive:      $ZIP_PATH"