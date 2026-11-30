#!/bin/bash
# OpenMetalCrush for Apple silicon macOS: a release build, OpenMetalCrush.app, signed, optionally notarised, zipped
# into dist/OpenMetalCrush-<version>-macos-arm64.zip.
#
# Signing:
#   OMC_SIGN_ID          a "Developer ID Application: ..." identity: signed with the hardened runtime.
#                        Unset: ad-hoc signed (runs on this Mac; Gatekeeper rejects it elsewhere).
#   OMC_NOTARY_PROFILE   a notarytool keychain profile (xcrun notarytool store-credentials): the zip is notarised and
#                        the app stapled. Needs OMC_SIGN_ID.
#   OMC_ICON_PNG         the icon art (default ../OpenMTM2/icons/icon-512.png, OpenMTM2's own app icon). Read only.
#
# Entitlements: none. The app is not sandboxed, so outgoing connections (online rooms, DirectPlay, CP3 UDP) need no
# network entitlement; sound output, gamepads and Metal need none either, and nothing is JIT compiled.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

TARGET=aarch64-apple-darwin
ARCH=arm64
NAME=OpenMetalCrush
BUNDLE_ID=io.github.juanputrerasm.openmetalcrush
# wgpu's Metal backend runs on macOS 10.15 and later; Apple silicon starts at macOS 11, which is also Rust's minimum
# for this target.
MIN_MACOS=11.0

PY="$(command -v python3 || command -v python)"
VERSION="$(cargo metadata --no-deps --format-version 1 | "$PY" -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="openmetalcrush"))')"
DIST="$ROOT/dist"
WORK="$ROOT/target/release-package/macos"
APP="$WORK/$NAME.app"
ZIP="$DIST/$NAME-$VERSION-macos-$ARCH.zip"

echo "== $NAME $VERSION for macOS $ARCH"
MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS" cargo build --release --locked --target "$TARGET" -p openmetalcrush
BIN="$ROOT/target/$TARGET/release/openmetalcrush"

rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$DIST"
cp "$BIN" "$APP/Contents/MacOS/openmetalcrush"
cp LICENSE NOTICE "$APP/Contents/Resources/"

# The icon, from OpenMTM2's app icon art (read in place, never changed).
ICON_PNG="${OMC_ICON_PNG:-$ROOT/../OpenMTM2/icons/icon-512.png}"
ICON_KEY=""
if [ -f "$ICON_PNG" ]; then
  SET="$WORK/$NAME.iconset"
  mkdir -p "$SET"
  for s in 16 32 128 256 512; do
    sips -z $s $s "$ICON_PNG" --out "$SET/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    if [ $d -le 512 ]; then
      sips -z $d $d "$ICON_PNG" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
    fi
  done
  # 512@2x would be 1024 pixels, an upscale of the 512-pixel art: left out.
  iconutil -c icns "$SET" -o "$APP/Contents/Resources/$NAME.icns"
  rm -rf "$SET"
  ICON_KEY="  <key>CFBundleIconFile</key>
  <string>$NAME</string>"
else
  echo "-- no icon art at $ICON_PNG: the app has the default icon"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>$NAME</string>
  <key>CFBundleExecutable</key>
  <string>openmetalcrush</string>
$ICON_KEY
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>$NAME</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$VERSION</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.racing-games</string>
  <key>LSMinimumSystemVersion</key>
  <string>$MIN_MACOS</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# Signing.
if [ -n "${OMC_SIGN_ID:-}" ]; then
  echo "== signing with $OMC_SIGN_ID (hardened runtime)"
  codesign --force --timestamp --options runtime --sign "$OMC_SIGN_ID" "$APP"
else
  echo "== ad-hoc signing (OMC_SIGN_ID not set)"
  codesign --force --sign - "$APP"
fi
codesign --verify --deep --strict --verbose=2 "$APP"

# Without extended attributes: the build machine's own (com.apple.provenance) would be shipped as ._ files.
rm -f "$ZIP"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$APP" "$ZIP"

# Notarisation.
if [ -n "${OMC_NOTARY_PROFILE:-}" ]; then
  if [ -z "${OMC_SIGN_ID:-}" ]; then
    echo "OMC_NOTARY_PROFILE needs OMC_SIGN_ID: an ad-hoc signed app cannot be notarised" >&2
    exit 1
  fi
  echo "== notarising with profile $OMC_NOTARY_PROFILE"
  xcrun notarytool submit "$ZIP" --keychain-profile "$OMC_NOTARY_PROFILE" --wait
  xcrun stapler staple "$APP"
  xcrun stapler validate "$APP"
  # The zip again, now holding the stapled ticket.
  rm -f "$ZIP"
  ditto -c -k --norsrc --noextattr --noqtn --keepParent "$APP" "$ZIP"
else
  echo "-- notarisation skipped (OMC_NOTARY_PROFILE not set)"
fi

echo "== Gatekeeper's assessment"
spctl --assess --type execute --verbose=2 "$APP" || echo "-- rejected by Gatekeeper (expected without a Developer ID and notarisation)"

echo "== $ZIP ($(du -h "$ZIP" | cut -f1))"
