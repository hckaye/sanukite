#requires -Version 7.4
# Package a fresh native build, an existing native Release, or linux-cross.ps1 -Release.
[CmdletBinding(DefaultParameterSetName='Native')]
param(
    [Parameter(ParameterSetName='Native')][switch]$Build,
    [Parameter(ParameterSetName='Cross')][switch]$LinuxCross
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot/..").Path
$triple = if ($LinuxCross) { 'x86_64-unknown-linux-gnu' } else {
    (rustc -vV | Select-String '^host: ').Line -replace '^host: ',''
}
$cpu = switch -Wildcard ($triple) {
    'x86_64-*' { 'x64' }
    'aarch64-*' { 'arm64' }
    default { throw "Unsupported processor $triple" }
}
$platform = switch -Wildcard ($triple) {
    '*-windows-*' { 'Windows' }
    '*-linux-*' { 'Linux' }
    '*-apple-darwin' { 'macOS' }
    default { throw "Unsupported platform $triple" }
}
$program = if ($platform -eq 'Windows') { 'sanukite-server.exe' } else { 'sanukite-server' }
$source = if ($LinuxCross) { "$root/dist/linux-x64" } else { "$root/target/release" }
if ($Build) {
    $savedFlags = $env:RUSTFLAGS
    try {
        if ($platform -eq 'Windows') { $env:RUSTFLAGS = "$savedFlags -Ctarget-feature=+crt-static".Trim() }
        # Explicit --target keeps the runtime option off host build scripts and proc macros.
        cargo build --release --locked --manifest-path "$root/Cargo.toml" --target $triple -p sanukite-server --bin sanukite-server
        $source = "$root/target/$triple/release"
    } finally { $env:RUSTFLAGS = $savedFlags }
}
$binary = (Resolve-Path -LiteralPath (Join-Path $source $program)).Path
$prefix = "server-$($platform.ToLowerInvariant())-$cpu"
$dist = [IO.Directory]::CreateDirectory("$root/dist/$prefix").FullName
if ((Get-Item -LiteralPath $dist).LinkType) { throw 'Server output must be a regular directory' }
$documents = @('server-run.md','LICENSE','LICENSE-APACHE','THIRD-PARTY-NOTICES.txt')
foreach ($file in @($program) + $documents) {
    $previous = Get-Item -LiteralPath (Join-Path $dist $file) -Force -ErrorAction SilentlyContinue
    if ($previous -and ($previous.LinkType -or $previous.PSIsContainer)) { throw "Invalid output file $file" }
}
Copy-Item -LiteralPath $binary,"$root/docs/server-run.md" -Destination $dist -Force
& "$PSScriptRoot/notices.ps1" -Destination $dist -Server -Linux:$LinuxCross
if (!$LinuxCross) { & (Join-Path $dist $program) --version }

# Never add a local server database, operator settings, or other unlisted files.
$archive = "$root/dist/Sanukite-Server-$platform-$cpu"
if ($platform -eq 'Windows') {
    $stream = [IO.File]::Create("$archive.zip")
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($file in @($program) + $documents) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $dist $file), "$prefix/$file")
            }
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
    Get-FileHash -LiteralPath "$archive.zip" -Algorithm SHA256
} else {
    & "$PSScriptRoot/write-targz.ps1" -Archive "$archive.tar.gz" -Dist $dist -Prefix $prefix -Programs @($program) -Documents $documents
}
