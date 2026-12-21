#requires -Version 7.4
# Explicit file list and Unix permissions also work when cross packaging from Windows.
param(
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Dist,
    [Parameter(Mandatory)][string]$Prefix,
    [Parameter(Mandatory)][string[]]$Programs,
    [Parameter(Mandatory)][string[]]$Documents
)
$ErrorActionPreference = 'Stop'
$output = [IO.File]::Create($archive)
try {
    $gzip = [IO.Compression.GZipStream]::new($output,[IO.Compression.CompressionLevel]::Optimal)
    $tar = [System.Formats.Tar.TarWriter]::new($gzip)
    try {
        foreach ($file in $programs + $documents) {
            $entry = [System.Formats.Tar.UstarTarEntry]::new('RegularFile',"$prefix/$file")
            $entry.Mode = [IO.UnixFileMode]$(if ($file -in $programs) { 493 } else { 420 }) # 0755 / 0644
            $stream = [IO.File]::OpenRead((Join-Path $dist $file))
            try {
                $entry.DataStream = $stream
                $tar.WriteEntry($entry)
            } finally { $stream.Dispose() }
        }
    } finally { $tar.Dispose() }
} finally { $output.Dispose() }
Get-FileHash -LiteralPath $archive -Algorithm SHA256
