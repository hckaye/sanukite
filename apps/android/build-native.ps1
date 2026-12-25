param([switch]$WithDebug)
$ErrorActionPreference = "Stop"
Push-Location "$PSScriptRoot/../.."
try {
    cargo build --locked -p sanukite --lib
    if ($LASTEXITCODE) { throw "Host build failed" }
    $target = $env:CARGO_TARGET_DIR ?? 'target'
    cargo run --locked -p sanukite --features bindgen --bin uniffi-bindgen -- generate --library "$target/debug/sanukite.dll" --language kotlin --out-dir apps/android/generated/kotlin --no-format
    if ($LASTEXITCODE) { throw "UniFFI generation failed" }
    $ndk = @('ndk','-t','arm64-v8a','-t','x86_64','--platform','28')
    cargo @ndk -o apps/android/generated/jniLibs build --locked --release --lib -p sanukite
    if ($LASTEXITCODE) { throw "Android release build failed" }
    if ($WithDebug) {
        cargo @ndk -o apps/android/generated/debugJniLibs build --locked --lib -p sanukite
        if ($LASTEXITCODE) { throw "Android debug build failed" }
    }
} finally { Pop-Location }
