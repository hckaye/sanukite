#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
case "$(uname)" in Darwin) ext=dylib ;; *) ext=so ;; esac
cargo build -p sanukite --lib
cargo run -p sanukite --features bindgen --bin uniffi-bindgen -- generate --library "target/debug/libsanukite.$ext" --language kotlin --out-dir apps/android/generated/kotlin --no-format
cargo ndk -t arm64-v8a -t x86_64 --platform 28 -o apps/android/generated/jniLibs build --release --lib -p sanukite
