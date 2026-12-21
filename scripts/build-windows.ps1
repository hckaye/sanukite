# Run with PowerShell 7.4+ and the Windows SDK, MSVC C++ tools, .NET 10 and a stable Rust toolchain.
param([switch]$PortableLLVM, [switch]$NativeAot = !$PortableLLVM)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location "$PSScriptRoot/.."
try {
    if ($PortableLLVM) { . ./scripts/rust-env.ps1 }
    cargo test --workspace --locked --all-targets
    $optionalFlags = if($PortableLLVM){@('--','-Ctarget-feature=+crt-static')}else{@()}
    cargo rustc --locked -p sanukite --release --lib @optionalFlags
    foreach ($name in 'sanukite','sanukite-plugin','sanukite-server') {
        $package = if($name -eq 'sanukite-server'){'sanukite-server'}else{'sanukite'}
        cargo rustc --locked -p $package --release --bin $name @optionalFlags
    }
    ./scripts/publish-windows.ps1 -NativeAot:$NativeAot
}
finally {
    Pop-Location
}
