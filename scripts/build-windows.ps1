# Run with PowerShell 7.4+ and the Windows SDK, MSVC C++ tools, .NET 10 and a stable Rust toolchain.
param([switch]$PortableLLVM, [switch]$NativeAot = !$PortableLLVM,
    [ValidateSet('Debug','Release')][string]$Configuration = 'Release')
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location "$PSScriptRoot/.."
try {
    if ($PortableLLVM) { . ./scripts/rust-env.ps1 }
    cargo test --workspace --locked --all-targets
    $optionalFlags = if($PortableLLVM){@('--','-Ctarget-feature=+crt-static')}else{@()}
    $profile = if ($Configuration -eq 'Debug') { 'dev' } else { 'release' }
    cargo rustc --locked -p sanukite --profile $profile --lib @optionalFlags
    foreach ($name in 'sanukite','sanukite-plugin','sanukite-server') {
        $package = if($name -eq 'sanukite-server'){'sanukite-server'}else{'sanukite'}
        # MSVC otherwise writes the CLI symbols over the DLL's sanukite.pdb.
        $flags = if ($name -eq 'sanukite' -and $profile -eq 'dev' -and !$PortableLLVM) {
            @('--',"-Clink-arg=/PDB:$PWD\target\debug\sanukite_cli.pdb")
        } else { $optionalFlags }
        cargo rustc --locked -p $package --profile $profile --bin $name @flags
    }
    ./scripts/publish-windows.ps1 -Configuration $Configuration -NativeAot:$NativeAot
}
finally {
    Pop-Location
}
