# Requires matching Rust binaries built by build-windows.ps1 or desktop CI.
param([switch]$NativeAot = $true, [switch]$SideBySide,
    [ValidateSet('Debug','Release')][string]$Configuration = 'Release')
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location "$PSScriptRoot/.."
try {
    $debugBuild = $Configuration -eq 'Debug'
    $suffix = if ($debugBuild) {'-debug'} elseif (!$SideBySide) {''} elseif ($NativeAot) {'-aot'} else {'-r2r'}
    $variant = "windows-x64$suffix"
    # Package from an empty staging directory. A previous untrimmed distribution
    # may contain unused runtimes or a locally installed providers.json.
    $root = (Get-Location).Path
    $staging = [IO.Directory]::CreateDirectory((Join-Path $root ('.tools/publish-' + [guid]::NewGuid()))).FullName
    $dist = [IO.Directory]::CreateDirectory((Join-Path $staging $variant)).FullName
    $native = "target/$($Configuration.ToLowerInvariant())"
    foreach ($program in 'sanukite','sanukite-server','sanukite-plugin') {
        Copy-Item -LiteralPath "$native/$program.exe" -Destination $dist
    }
    [string[]] $publish = if ($debugBuild) {
        @('-p:DebugType=portable',"-p:PathMap=$root=.")
    } elseif ($NativeAot) {
        @('-p:PublishAot=true','-p:OptimizationPreference=Speed')
    } else {
        @('-p:PublishReadyToRun=true','-p:PublishReadyToRunComposite=true')
    }
    dotnet publish apps/windows -c $Configuration -r win-x64 --self-contained true -p:WindowsAppSDKSelfContained=true @publish -o "$dist/desktop"
    if ($debugBuild -and (Test-Path -LiteralPath "$native/sanukite_cli.pdb")) {
        Copy-Item -LiteralPath "$native/sanukite_cli.pdb","$native/sanukite_server.pdb","$native/sanukite_plugin.pdb" -Destination $dist
        Copy-Item -LiteralPath "$native/sanukite.pdb","$native/sanukite_plugin.pdb" -Destination "$dist/desktop"
    }
    ./apps/windows/Smoke.ps1 -Desktop "$dist/desktop"
    # Release the fixture's DLL before moving the package or testing a second configuration.
    & "$PSHOME/pwsh.exe" -NoProfile -File ./scripts/test-ai.ps1 -Lib "$dist/desktop/sanukite.dll"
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
    $exclude = if ($debugBuild) { @() } else { @('--exclude','*.pdb') }
    tar.exe -a -c -f $zip @exclude -C dist $variant
    Get-FileHash -Algorithm SHA256 -LiteralPath $zip
}
finally {
    Pop-Location
}
