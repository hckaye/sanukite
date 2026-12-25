#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
case "${1:-Release}" in
  Debug) profile=debug; cargo_profile=dev ;;
  Release) profile=release; cargo_profile=release ;;
  *) echo "Expected Debug or Release" >&2; exit 2 ;;
esac
out="$PWD/apps/apple/generated"
mkdir -p "$out"/{iphoneos,iphonesimulator,macosx}
cargo build --locked --lib -p sanukite
cargo run --locked -p sanukite --features bindgen --bin uniffi-bindgen -- generate --library target/debug/libsanukite.dylib --language swift --out-dir "$out" --no-format
cp "$out/sanukiteFFI.modulemap" "$out/module.modulemap"
build() {
  local sdk="$1" target="$2" arch="$3"
  local artifacts=(--lib)
  if [[ "$sdk" == macosx ]]; then artifacts+=(--bin sanukite-plugin); fi
  local sysroot
  sysroot="$(xcrun --sdk "$sdk" --show-sdk-path)"
  env "BINDGEN_EXTRA_CLANG_ARGS_${target//-/_}=--target=$arch -isysroot $sysroot" \
      IPHONEOS_DEPLOYMENT_TARGET=17.0 MACOSX_DEPLOYMENT_TARGET=14.0 \
      cargo build --locked "${artifacts[@]}" -p sanukite --profile "$cargo_profile" --target "$target"
}
library() { printf 'target/%s/%s/libsanukite.a' "$1" "$profile"; }
build iphoneos aarch64-apple-ios arm64-apple-ios17.0
cp "$(library aarch64-apple-ios)" "$out/iphoneos/"
build iphonesimulator aarch64-apple-ios-sim arm64-apple-ios17.0-simulator
build iphonesimulator x86_64-apple-ios x86_64-apple-ios17.0-simulator
lipo -create "$(library aarch64-apple-ios-sim)" "$(library x86_64-apple-ios)" -output "$out/iphonesimulator/libsanukite.a"
build macosx aarch64-apple-darwin arm64-apple-macos14.0
build macosx x86_64-apple-darwin x86_64-apple-macos14.0
lipo -create "$(library aarch64-apple-darwin)" "$(library x86_64-apple-darwin)" -output "$out/macosx/libsanukite.a"
lipo -create target/{aarch64,x86_64}-apple-darwin/"$profile"/sanukite-plugin -output "$out/macosx/sanukite-plugin"
cd apps/apple
xcodegen generate
