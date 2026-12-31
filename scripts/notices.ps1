param([string]$Destination="$PSScriptRoot/../dist/windows-x64",[switch]$Linux,[switch]$Server,
    [string[]]$ClientTargets)
$ErrorActionPreference='Stop'
if ($Linux -and !$PSBoundParameters.ContainsKey('Destination')) { $Destination="$PSScriptRoot/../dist/linux-x64" }
$target = [IO.Directory]::CreateDirectory($Destination).FullName
$root = (Resolve-Path "$PSScriptRoot/..").Path
$notices = [IO.StreamWriter]::new((Join-Path $target 'THIRD-PARTY-NOTICES.txt'),$false,[Text.UTF8Encoding]::new($false))
function Add-SanukiteNotices([string]$Directory) {
    $items = Get-ChildItem -LiteralPath $Directory -File | Where-Object {
        $_.Name -match '^(licen[cs]e|notice|copying|copyright|thirdpartynotices)([.-]|$)' -and $_.Extension -notin '.rtf','.pdf'
    }
    foreach($item in $items) {
        $notices.WriteLine($item.Name)
        $notices.WriteLine([IO.File]::ReadAllText($item.FullName))
    }
}
$seen = [Collections.Generic.HashSet[string]]::new()
function Add-SanukiteRustNotices([string]$Manifest, [string[]]$Packages) {
    $used = cargo tree --manifest-path $Manifest --locked @Packages --prefix none -e normal --target $hostTriple --format '{p}' | ForEach-Object { ($_ -replace ' \(.*','') }
    if ($LASTEXITCODE -ne 0) { throw 'Cannot enumerate dependencies' }
    $metadata = cargo metadata --manifest-path $Manifest --format-version=1 --filter-platform $hostTriple --locked | ConvertFrom-Json -AsHashtable -Depth 100
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read metadata' }
    foreach($lib in $metadata.packages | Sort-Object name,version) {
        $label = "$($lib.name) v$($lib.version)"
        if (-not $lib.source -or $label -notin $used -or !$seen.Add($lib.id)) { continue }
        $notices.WriteLine("=== $label  $($lib.license)  $($lib.repository) ===")
        $dir = Split-Path -Parent $lib.manifest_path
        Add-SanukiteNotices $dir
        if ($lib.name -eq 'rquickjs-sys') { Add-SanukiteNotices (Join-Path $dir 'quickjs') }
    }
}
# The font of formulas is part of the core, so every client carries it.
function Add-SanukiteFontNotice {
    $notices.WriteLine('=== STIX Two Math (subset)  OFL-1.1  https://github.com/stipub/stixfonts ===')
    $notices.WriteLine([IO.File]::ReadAllText((Join-Path $root 'crates/core/fonts/STIXTwoMath-OFL.txt')))
}
try {
    Push-Location $root
    if (!$Server) { Add-SanukiteFontNotice }
    if ($ClientTargets) {
        foreach ($hostTriple in $ClientTargets) {
            Add-SanukiteRustNotices 'Cargo.toml' @('-p','sanukite')
        }
        Copy-Item -LiteralPath LICENSE,LICENSE-APACHE -Destination $target -Force
        if ($ClientTargets -match 'android|apple-ios') {
            Copy-Item -LiteralPath LICENSE-MOBILE -Destination $target -Force
        }
        return
    }
    $hostTriple = if ($Linux) { 'x86_64-unknown-linux-gnu' } else { ((rustc -vV | Select-String '^host: ').Line -replace '^host: ','') }
    $packages = @('-p','sanukite-server')
    if (!$Server) { $packages += @('-p','sanukite') }
    Add-SanukiteRustNotices 'Cargo.toml' $packages
    if ($Linux -or $Server) {
        if (!$Server) { Add-SanukiteRustNotices 'apps/linux/Cargo.toml' @('-p','sanukite-desktop') }
        Copy-Item -LiteralPath LICENSE,LICENSE-APACHE -Destination $target -Force
        return
    }
    $assets = Get-Content apps/windows/obj/project.assets.json -Raw | ConvertFrom-Json -AsHashtable -Depth 100
    $packages = @($assets.packageFolders.Keys)[0]
    foreach($lib in $assets.libraries.Keys | Sort-Object) {
        $dir = Join-Path $packages $assets.libraries[$lib].path
        if (Test-Path -LiteralPath $dir -PathType Container) {
            $notices.WriteLine("=== $lib ===")
            Add-SanukiteNotices $dir
        }
    }
    $notices.WriteLine('=== .NET ===')
    Add-SanukiteNotices (Split-Path (Get-Command dotnet).Source)
    Copy-Item -LiteralPath LICENSE,LICENSE-APACHE,LICENSE-MOBILE -Destination $target -Force
}
finally {
    Pop-Location
    $notices.Dispose()
}
