#requires -Version 7.4
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
$files = Get-ChildItem -LiteralPath $Directory -File -Filter 'Sanukite-*' |
    Where-Object { $_.Name -match '\.(zip|tar\.gz|deb|apk|ipa)$' } | Sort-Object Name
if (!$files) { throw "No packages in $Directory" }
$lines = foreach ($file in $files) {
    $sha = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$sha  $($file.Name)"
}
$path = Join-Path (Resolve-Path -LiteralPath $Directory).Path SHA256SUMS
[IO.File]::WriteAllText($path, ($lines -join "`n") + "`n", [Text.Encoding]::ASCII)
$lines
