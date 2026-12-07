#!/bin/bash
# Build ordinate.app and install it.
#
#   tools/bundle.sh                build release, assemble target/bundle/ordinate.app, install
#   tools/bundle.sh --no-install   only build and assemble
#
# The icon is drawn by ordinate itself (`ordinate --icon`) and packed by iconutil. The app
# declares .opj and .opju as documents it views. Role Viewer although ordinate saves sheet
# edits (docs/saving.md): the close, quit and save panel paths with unsaved changes have not
# been checked in a live window yet; Editor once they have.
# Installing goes through the fleet's tools/install-app.sh from oss-kit (signs with this
# Mac's own certificate, so a rebuild stays the same app to macOS) into ~/Applications.
# Without oss-kit the bundle is signed with tools/sign-app.sh if there is one, else ad hoc,
# and moved into place.
set -euo pipefail
cd "$(dirname "$0")/.."

INSTALL=yes
[ "${1:-}" = "--no-install" ] && INSTALL=no
DEST_DIR=${ORDINATE_APP_DIR:-$HOME/Applications}
OSS_KIT=${OSS_KIT:-$HOME/sideprojects/oss-kit}
FLEET_INSTALL="$OSS_KIT/templates/shared/swift/tools/install-app.sh"

VERSION=$(sed -nE 's/^version = "([^"]+)"/\1/p' crates/app/Cargo.toml | head -1)
[ -n "$VERSION" ] || { echo "no version in crates/app/Cargo.toml" >&2; exit 1; }

echo "▸ building release"
tools/re/memcap.sh 8000 cargo build --release -p ordinate-app --quiet

BIN="${CARGO_TARGET_DIR:-target}/release/ordinate"
OUT=target/bundle
APP="$OUT/ordinate.app"
rm -rf "$APP" "$OUT/ordinate.iconset"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/ordinate"

echo "▸ drawing the icon"
"$BIN" --icon "$OUT/ordinate.iconset"
iconutil -c icns "$OUT/ordinate.iconset" -o "$APP/Contents/Resources/ordinate.icns"
rm -rf "$OUT/ordinate.iconset"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>ordinate</string>
  <key>CFBundleDisplayName</key><string>ordinate</string>
  <key>CFBundleExecutable</key><string>ordinate</string>
  <key>CFBundleIdentifier</key><string>dev.kaleve.ordinate</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleIconFile</key><string>ordinate</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSHumanReadableCopyright</key><string>MIT licence</string>
  <key>UTImportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>com.originlab.opj</string>
      <key>UTTypeDescription</key><string>Origin Project</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>opj</string><string>OPJ</string></array></dict>
    </dict>
    <dict>
      <key>UTTypeIdentifier</key><string>com.originlab.opju</string>
      <key>UTTypeDescription</key><string>Origin Project (Unicode)</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>opju</string><string>OPJU</string></array></dict>
    </dict>
  </array>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Origin Project</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Default</string>
      <key>LSItemContentTypes</key><array><string>com.originlab.opj</string></array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Origin Project (Unicode)</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Default</string>
      <key>LSItemContentTypes</key><array><string>com.originlab.opju</string></array>
    </dict>
  </array>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
echo "▸ assembled $APP ($VERSION)"

[ "$INSTALL" = yes ] || exit 0
if [ -x "$FLEET_INSTALL" ]; then
  "$FLEET_INSTALL" "$APP" "$DEST_DIR"
else
  echo "▸ $FLEET_INSTALL not found: signing here and moving into $DEST_DIR"
  if [ -x tools/sign-app.sh ]; then tools/sign-app.sh "$APP"; else codesign --force --sign - "$APP"; fi
  mkdir -p "$DEST_DIR"
  rm -rf "$DEST_DIR/ordinate.app"
  mv "$APP" "$DEST_DIR/ordinate.app"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST_DIR/ordinate.app"
  echo "▸ installed $DEST_DIR/ordinate.app"
fi
