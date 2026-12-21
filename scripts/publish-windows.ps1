# Requires the Release Rust binaries built by build-windows.ps1 or desktop CI.
param([switch]$NativeAot = $true, [switch]$SideBySide)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location "$PSScriptRoot/.."
try {
    $suffix = if (!$SideBySide) {''} elseif ($NativeAot) {'-aot'} else {'-r2r'}
    $variant = "windows-x64$suffix"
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
    $zip = "dist/Sanukite-Windows-x64$suffix.zip"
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
    tar.exe -a -c -f $zip --exclude "*.pdb" -C dist $variant
    Get-FileHash -Algorithm SHA256 -LiteralPath $zip
}
finally {
    Pop-Location
}
