#requires -Version 7.4
# Sign the preview release. Gradle signs the debuggable APK with the debug key of this computer.
# -DebugKeyStore signs it again with the key of the earlier previews, for a build made elsewhere.
param(
    [Parameter(Mandatory)][string]$KeyStore,
    [string]$DebugKeyStore,
    [string]$BuildTools = "$env:ANDROID_HOME/build-tools/36.0.0"
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$env:SANUKITE_PREVIEW_PASSWORD) { throw 'Set SANUKITE_PREVIEW_PASSWORD for the preview keystore.' }
$signer = Join-Path $BuildTools ($IsWindows ? 'apksigner.bat' : 'apksigner')
$aapt = Join-Path $BuildTools ($IsWindows ? 'aapt2.exe' : 'aapt2')
$root = (Resolve-Path "$PSScriptRoot/..").Path
$apk = "$root/apps/android/app/build/outputs/apk"
$out = [IO.Directory]::CreateDirectory("$root/dist/android").FullName
$packages = [ordered]@{
    Release = "$apk/release/app-release-unsigned.apk"
    Debug = "$apk/debug/app-debug.apk"
}
foreach ($config in $packages.Keys) {
    $source = $packages[$config]
    $debugBuild = $config -eq 'Debug'
    $id = if ($debugBuild) { 'app.sanukite.preview.debug' } else { 'app.sanukite.preview' }
    $info = & $aapt dump badging $source
    if (!$info[0].StartsWith("package: name='$id' ") -or ($info -contains 'application-debuggable') -ne $debugBuild) {
        throw "Expected the $config APK built with -PsanukitePreview=true"
    }
    $dest = "$out/Sanukite-Android-$config.apk"
    if ($debugBuild -and $DebugKeyStore) {
        # The names and the password that the Android tools give every debug key.
        & $signer sign --ks $DebugKeyStore --ks-key-alias androiddebugkey --ks-pass pass:android `
            --v4-signing-enabled false --out $dest $source
    } elseif ($debugBuild) {
        Copy-Item -LiteralPath $source -Destination $dest
    } else {
        & $signer sign --ks $KeyStore --ks-key-alias sanukite-preview --ks-pass env:SANUKITE_PREVIEW_PASSWORD `
            --v4-signing-enabled false --out $dest $source
    }
    & $signer verify --verbose --print-certs $dest
    Get-FileHash -LiteralPath $dest -Algorithm SHA256
}
