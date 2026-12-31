#!/bin/bash
# Run after build-native.sh with the same configuration, before any test fixtures are staged.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  Debug|Release) config="$1" ;;
  *) echo "Expected Debug or Release" >&2; exit 2 ;;
esac
mkdir -p tmp dist/apple
work="$(mktemp -d "$PWD/tmp/apple.XXXXXXXX")"
trap 'rm -rf -- "$work"' EXIT
out="$PWD/dist/apple"
export SANUKITE_STAGE="$work"
pwsh -NoProfile -Command '
  $ErrorActionPreference = "Stop"
  ./scripts/notices.ps1 -Destination "$env:SANUKITE_STAGE/mac" -ClientTargets aarch64-apple-darwin,x86_64-apple-darwin
  ./scripts/notices.ps1 -Destination "$env:SANUKITE_STAGE/ios" -ClientTargets aarch64-apple-ios,aarch64-apple-ios-sim,x86_64-apple-ios
'

build() {
  local scheme="$1" destination="$2" archs="$3" products="$4"
  xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme "Sanukite-$scheme" \
    -configuration "$config" -destination "generic/platform=$destination" \
    -derivedDataPath "$work/DerivedData" CONFIGURATION_BUILD_DIR="$products" \
    CODE_SIGNING_ALLOWED=NO ONLY_ACTIVE_ARCH=NO ARCHS="$archs" ENABLE_DEBUG_DYLIB=NO \
    DEBUG_INFORMATION_FORMAT=dwarf-with-dsym DWARF_DSYM_FOLDER_PATH="$products" build
  if [[ "$config" == Debug ]]; then
    mkdir -p "$work/Symbols/$destination"
    ditto "$products/Sanukite.app.dSYM" "$work/Symbols/$destination/Sanukite.app.dSYM"
  fi
}

sign() {
  local target="$1"
  shift
  codesign --force --sign - --timestamp=none "$@" "$target"
  codesign --verify --strict --verbose "$target"
}

archive() {
  ditto -c -k --norsrc --keepParent "$1" "$out/$2"
  unzip -tq "$out/$2"
  shasum -a 256 "$out/$2"
}

build Mac macOS 'arm64 x86_64' "$work/desktop"
mac="$work/desktop/Sanukite.app"
ditto "$work/mac" "$mac/Contents/Resources"
for program in Sanukite sanukite-plugin; do
  lipo "$mac/Contents/MacOS/$program" -verify_arch arm64 x86_64
done
sign "$mac/Contents/MacOS/sanukite-plugin"
sign "$mac" --entitlements apps/apple/macOS/Sanukite.entitlements
archive "$mac" "Sanukite-macOS-universal-$config.zip"

build iOS iOS arm64 "$work/device"
mkdir "$work/Payload"
ditto "$work/device/Sanukite.app" "$work/Payload/Sanukite.app"
app="$work/Payload/Sanukite.app"
lipo "$app/Sanukite" -verify_arch arm64
ditto "$work/ios" "$app"
test ! -e "$app/embedded.mobileprovision"
archive "$work/Payload" "Sanukite-iOS-arm64-$config-unsigned.ipa"

build iOS 'iOS Simulator' 'arm64 x86_64' "$work/simulator"
sim="$work/simulator/Sanukite.app"
lipo "$sim/Sanukite" -verify_arch arm64 x86_64
ditto "$work/ios" "$sim"
for extension in SanukiteShare SanukiteWidget; do
  sign "$sim/PlugIns/$extension.appex"
done
sign "$sim"
archive "$sim" "Sanukite-iOS-Simulator-universal-$config.zip"
if [[ "$config" == Debug ]]; then
  archive "$work/Symbols" Sanukite-Apple-Debug-dSYM.zip
fi
