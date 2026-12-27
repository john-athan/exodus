#!/bin/bash
# Build Exodus.app and install it.
#
#   tools/bundle.sh                build release, assemble target/bundle/Exodus.app, install
#   tools/bundle.sh --no-install   only build and assemble
#
# The icon is prepared from the shared artwork by Exodus (`exodus --icon`) and packed by iconutil. The app
# keeps the Viewer role for .opj, .opju and the
# single-window files (.ogg, .oggu, .ogw, .ogwu, .ogm, .ogmu). Before declaring Editor, complete the manual
# system dialog checks in docs/testing.md, including final confirmation in NSSavePanel.
# Installing goes through the fleet's tools/install-app.sh from oss-kit (signs with this
# Mac's own certificate, so a rebuild stays the same app to macOS) into ~/Applications.
# Without oss-kit the bundle is signed with tools/sign-app.sh if there is one, else ad hoc,
# and moved into place.
set -euo pipefail
cd "$(dirname "$0")/.."

INSTALL=yes
[ "${1:-}" = "--no-install" ] && INSTALL=no
DEST_DIR=${EXODUS_APP_DIR:-$HOME/Applications}
OSS_KIT=${OSS_KIT:-$HOME/sideprojects/oss-kit}
FLEET_INSTALL="$OSS_KIT/templates/shared/swift/tools/install-app.sh"

VERSION=$(sed -nE 's/^version = "([^"]+)"/\1/p' crates/app/Cargo.toml | head -1)
[ -n "$VERSION" ] || { echo "no version in crates/app/Cargo.toml" >&2; exit 1; }

echo "▸ building release"
tools/re/memcap.sh 8000 cargo build --release -p exodus-app --quiet

BIN="${CARGO_TARGET_DIR:-target}/release/exodus"
OUT=target/bundle
APP="$OUT/Exodus.app"
rm -rf "$APP" "$OUT/exodus.iconset"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/exodus"

echo "▸ drawing the icon"
"$BIN" --icon "$OUT/exodus.iconset"
iconutil -c icns "$OUT/exodus.iconset" -o "$APP/Contents/Resources/exodus.icns"
rm -rf "$OUT/exodus.iconset"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Exodus</string>
  <key>CFBundleDisplayName</key><string>Exodus</string>
  <key>CFBundleExecutable</key><string>exodus</string>
  <key>CFBundleIdentifier</key><string>dev.kaleve.exodus</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleIconFile</key><string>exodus</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSHumanReadableCopyright</key><string>GPL-3.0-or-later</string>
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
    <dict>
      <key>UTTypeIdentifier</key><string>com.originlab.window</string>
      <key>UTTypeDescription</key><string>Origin Window</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>oggu</string><string>ogw</string><string>ogwu</string><string>ogmu</string></array></dict>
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
    <dict>
      <key>CFBundleTypeName</key><string>Origin Window</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Default</string>
      <key>LSItemContentTypes</key><array><string>com.originlab.window</string></array>
    </dict>
    <!-- .ogg and .ogm are also Ogg audio and video: offered in Open With, never the default. -->
    <dict>
      <key>CFBundleTypeName</key><string>Origin Graph or Matrix Window</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>CFBundleTypeExtensions</key><array><string>ogg</string><string>ogm</string></array>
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
  rm -rf "$DEST_DIR/Exodus.app"
  mv "$APP" "$DEST_DIR/Exodus.app"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST_DIR/Exodus.app"
  echo "▸ installed $DEST_DIR/Exodus.app"
fi
