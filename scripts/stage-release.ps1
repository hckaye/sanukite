#requires -Version 7.4
# Collect only the named client packages. A local build tree can contain past versions and test data.
param([Parameter(Mandatory)][ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.]+)?$')][string]$Version,
    [switch]$WithoutAndroid)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$dist = (Resolve-Path "$PSScriptRoot/../dist").Path
$destination = Join-Path $dist "v$Version"
$deb = $Version.Replace('-','~')
$files = [ordered]@{
    'Sanukite-Linux-x64-Release.deb' = "sanukite_${deb}_amd64.deb"
    'Sanukite-Apple-Debug-dSYM.zip' = 'apple/Sanukite-Apple-Debug-dSYM.zip'
}
foreach ($config in 'Release','Debug') {
    $suffix = if ($config -eq 'Debug') { '-debug' } else { '' }
    $files["Sanukite-Windows-x64-$config.zip"] = "Sanukite-Windows-x64$suffix.zip"
    $files["Sanukite-Linux-x64-$config.tar.gz"] = "Sanukite-Linux-x64$suffix.tar.gz"
    if (!$WithoutAndroid) { $files["Sanukite-Android-$config.apk"] = "android/Sanukite-Android-$config.apk" }
    foreach ($name in "macOS-universal-$config.zip","iOS-arm64-$config-unsigned.ipa","iOS-Simulator-universal-$config.zip") {
        $files["Sanukite-$name"] = "apple/Sanukite-$name"
    }
}
foreach ($path in $files.Values) {
    $item = Get-Item -LiteralPath (Join-Path $dist $path)
    if ($item.LinkType -or !$item.Length) { throw "Expected a non-empty package at $path" }
    if ($item.Extension -in '.zip','.ipa','.apk') {
        $archive = [IO.Compression.ZipFile]::OpenRead($item.FullName)
        try {
            $private = $archive.Entries.FullName -match '(^|/)(providers\.json|official\.json|test-invite|.*\.(keystore|jks|p12|pfx|key|mobileprovision|local\.json))$'
            if ($private) { throw "Local configuration or signing material in $path ($private)" }
        } finally { $archive.Dispose() }
    }
}
if (Test-Path -LiteralPath $destination) { throw "Choose a new version or move the previous staging directory: $destination" }
[void][IO.Directory]::CreateDirectory($destination)
foreach ($entry in $files.GetEnumerator()) {
    Copy-Item -LiteralPath (Join-Path $dist $entry.Value) -Destination (Join-Path $destination $entry.Key)
}
& "$PSScriptRoot/write-checksums.ps1" -Directory $destination
