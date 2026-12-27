#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(awk -F'"' '/^version =/{print $2; exit}' "$ROOT_DIR/Cargo.toml")"
ARCH="$(uname -m)"
DIST_DIR="$ROOT_DIR/dist"
PKG_NAME="QuteBee-${VERSION}-linux-${ARCH}"
STAGE_DIR="$DIST_DIR/$PKG_NAME"
TAR_PATH="$DIST_DIR/${PKG_NAME}.tar.gz"

cd "$ROOT_DIR"
cargo build --release -p qutebee-gui

rm -rf "$STAGE_DIR" "$TAR_PATH"
mkdir -p "$STAGE_DIR/share/applications" "$STAGE_DIR/share/icons/hicolor/scalable/apps"

cp "$ROOT_DIR/target/release/qutebee" "$STAGE_DIR/qutebee"
chmod +x "$STAGE_DIR/qutebee"
cp "$ROOT_DIR/README.md" "$ROOT_DIR/LICENSE" "$ROOT_DIR/THIRD_PARTY_LICENSES.md" "$STAGE_DIR/"
cp -R "$ROOT_DIR/qb-bios" "$STAGE_DIR/qb-bios"
cp "$ROOT_DIR/packaging/linux/qutebee.desktop" "$STAGE_DIR/share/applications/qutebee.desktop"
cp "$ROOT_DIR/assets/icon.svg" "$STAGE_DIR/share/icons/hicolor/scalable/apps/qutebee.svg"

tar -C "$DIST_DIR" -czf "$TAR_PATH" "$PKG_NAME"
echo "Built archive: $TAR_PATH"