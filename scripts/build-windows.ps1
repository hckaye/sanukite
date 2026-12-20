# Run with PowerShell 7.4+ and the Windows SDK, MSVC C++ tools, .NET 10 and a stable Rust toolchain.
param([switch]$PortableLLVM, [switch]$NativeAot)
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
    $variant = if ($NativeAot) {'windows-x64-aot'} else {'windows-x64'}
    # Package from an empty staging directory. A previous untrimmed distribution
    # may contain unused runtimes or a locally installed providers.json.
    $root = (Get-Location).Path
    $staging = [IO.Directory]::CreateDirectory((Join-Path $root ('.tools/publish-' + [guid]::NewGuid()))).FullName
    $dist = [IO.Directory]::CreateDirectory((Join-Path $staging $variant)).FullName
    Copy-Item -LiteralPath target/release/sanukite.exe,target/release/sanukite-server.exe,target/release/sanukite-plugin.exe -Destination $dist -Force
    [string[]] $publish = if ($NativeAot) {
        @('-p:PublishAot=true','-p:OptimizationPreference=Speed')
    } else {
        @('-p:PublishReadyToRun=true','-p:PublishReadyToRunComposite=true')
    }
    dotnet publish apps/windows -c Release -r win-x64 --self-contained true -p:WindowsAppSDKSelfContained=true @publish -o "$dist/desktop"
    ./apps/windows/Smoke.ps1 -Desktop "$dist/desktop"
    ./scripts/test-ai.ps1 -Lib "$dist/desktop/sanukite.dll"
    ./scripts/test-plugins.ps1 -Cli "$dist/sanukite.exe"
    ./scripts/notices.ps1 -Destination $dist
    Copy-Item -LiteralPath docs/START-HERE.txt,docs/windows.md,docs/server-run.md,docs/verification.md -Destination $dist -Force
    $zip = if ($NativeAot) {'dist/Sanukite-Windows-x64-AOT.zip'} else {'dist/Sanukite-Windows-x64.zip'}
    $output = [IO.Directory]::CreateDirectory((Join-Path $root 'dist')).FullName
    $live = Join-Path $output $variant
    if ((Get-Item -LiteralPath $output).LinkType -or (Get-Item -LiteralPath $staging).LinkType) {
        throw 'Output and staging must be regular workspace directories'
    }
    if (Test-Path -LiteralPath $live) {
        if ((Get-Item -LiteralPath $live).LinkType) { throw 'Existing output is a link' }
        $previous = Join-Path $staging 'previous'
        Move-Item -LiteralPath $live -Destination $previous
        Write-Host "Previous local build retained at $previous"
    }
    Move-Item -LiteralPath $dist -Destination $live
    tar.exe -a -c -f $zip -C dist $variant
    Get-FileHash -Algorithm SHA256 -LiteralPath $zip
}
finally {
    Pop-Location
}
