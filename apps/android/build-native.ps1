$ErrorActionPreference = "Stop"
Push-Location "$PSScriptRoot/../.."
try {
    cargo build -p sanukite --lib
    if ($LASTEXITCODE) { throw "Host build failed" }
    cargo run -p sanukite --features bindgen --bin uniffi-bindgen -- generate --library target/debug/sanukite.dll --language kotlin --out-dir apps/android/generated/kotlin --no-format
    if ($LASTEXITCODE) { throw "UniFFI generation failed" }
    cargo ndk -t arm64-v8a -t x86_64 --platform 28 -o apps/android/generated/jniLibs build --release --lib -p sanukite
    if ($LASTEXITCODE) { throw "Android build failed" }
} finally { Pop-Location }
