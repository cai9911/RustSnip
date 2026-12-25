#!/usr/bin/env bash
# Build and package RustSnip.app (+ .dmg & .zip) on macOS.
# Usage:
#   ./scripts/build-macos.sh              # Build for current Mac architecture
#   ./scripts/build-macos.sh universal    # Build Universal binary (Apple Silicon + Intel)

set -euo pipefail

MODE="${1:-native}"
APP_NAME="RustSnip"
BUNDLE_ID="com.rustsnip.app"
VERSION="$(awk -F'"' '/^version *=/{print $2; exit}' Cargo.toml)"
DIST_DIR="dist/macos"
APP_BUNDLE="${DIST_DIR}/${APP_NAME}.app"

mkdir -p "${DIST_DIR}"

if [[ "${MODE}" == "universal" ]]; then
    echo "==> Building Universal binary (aarch64-apple-darwin + x86_64-apple-darwin)..."
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    BIN_PATH="${DIST_DIR}/rustsnip-universal"
    lipo -create \
        target/aarch64-apple-darwin/release/rustsnip \
        target/x86_64-apple-darwin/release/rustsnip \
        -output "${BIN_PATH}"
    ARCH_TAG="universal"
else
    echo "==> Building native macOS release binary..."
    cargo build --release
    BIN_PATH="target/release/rustsnip"
    ARCH_TAG="$(uname -m)"
fi

echo "==> Assembling ${APP_BUNDLE}..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"
cp "${BIN_PATH}" "${APP_BUNDLE}/Contents/MacOS/rustsnip"
chmod +x "${APP_BUNDLE}/Contents/MacOS/rustsnip"

cat > "${APP_BUNDLE}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleExecutable</key>
    <string>rustsnip</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>LSUIElement</key>
    <true/>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSScreenCaptureUsageDescription</key>
    <string>RustSnip 需要录屏权限以捕获屏幕画面、识别桌面窗口并进行贴图。</string>
</dict>
</plist>
EOF

echo "==> Ad-hoc code signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "${APP_BUNDLE}"

ZIP_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}-macos-${ARCH_TAG}.zip"
DMG_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}-macos-${ARCH_TAG}.dmg"
rm -f "${ZIP_PATH}" "${DMG_PATH}"

echo "==> Creating ZIP archive: ${ZIP_PATH}"
ditto -c -k --sequesterRsrc --keepParent "${APP_BUNDLE}" "${ZIP_PATH}"

echo "==> Creating DMG image: ${DMG_PATH}"
DMG_STAGE="${DIST_DIR}/dmg-stage"
rm -rf "${DMG_STAGE}"
mkdir -p "${DMG_STAGE}"
cp -R "${APP_BUNDLE}" "${DMG_STAGE}/"
ln -s /Applications "${DMG_STAGE}/Applications"
hdiutil create \
    -volname "${APP_NAME}" \
    -srcfolder "${DMG_STAGE}" \
    -ov \
    -format UDZO \
    "${DMG_PATH}"
rm -rf "${DMG_STAGE}"

echo "==> Done!"
echo "    App: ${APP_BUNDLE}"
echo "    DMG: ${DMG_PATH}"
echo "    ZIP: ${ZIP_PATH}"
