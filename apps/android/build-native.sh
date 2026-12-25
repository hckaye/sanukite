#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
case "$(uname)" in Darwin) ext=dylib ;; *) ext=so ;; esac
cargo build --locked -p sanukite --lib
cargo run --locked -p sanukite --features bindgen --bin uniffi-bindgen -- generate --library "${CARGO_TARGET_DIR:-target}/debug/libsanukite.$ext" --language kotlin --out-dir apps/android/generated/kotlin --no-format
build() {
    dir="$1"
    shift
    cargo ndk -t arm64-v8a -t x86_64 --platform 28 -o "apps/android/generated/$dir" build --locked --lib -p sanukite "$@"
}
build jniLibs --release
if [ "${1:-}" = --with-debug ]; then build debugJniLibs; fi
