#requires -Version 7.4
# Packs the existing release programs of linux-cross.ps1 -Release into an unsigned package for
# Debian 12, Ubuntu 24.04 and later, without running a build and without any tool of Debian.
param([string]$Version)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot/..").Path
$dist = Join-Path $root 'dist/linux-x64'
if ((Get-Content -LiteralPath "$dist/.cargo-profile" -Raw).Trim() -ne 'release') {
    throw 'Build with linux-cross.ps1 -Release before packaging a deb.'
}
$place = 'usr/lib/sanukite'
$programs = 'sanukite','sanukite-desktop','sanukite-plugin','sanukite-server'
# The packages of the libraries that the programs are linked to, in the versions of Debian 12.
# Nothing older was tried. Ubuntu 24.04 provides libglib2.0-0 under another name.
$libraries = [ordered]@{
    'libc.so.6' = 'libc6 (>= 2.36)'
    'libm.so.6' = 'libc6 (>= 2.36)'
    'ld-linux-x86-64.so.2' = 'libc6 (>= 2.36)'
    'libgcc_s.so.1' = 'libgcc-s1'
    'libglib-2.0.so.0' = 'libglib2.0-0 (>= 2.74)'
    'libgobject-2.0.so.0' = 'libglib2.0-0 (>= 2.74)'
    'libgio-2.0.so.0' = 'libglib2.0-0 (>= 2.74)'
    'libgdk_pixbuf-2.0.so.0' = 'libgdk-pixbuf-2.0-0 (>= 2.42)'
    'libgraphene-1.0.so.0' = 'libgraphene-1.0-0 (>= 1.10)'
    'libcairo.so.2' = 'libcairo2 (>= 1.16)'
    'libpango-1.0.so.0' = 'libpango-1.0-0 (>= 1.50)'
    'libgtk-4.so.1' = 'libgtk-4-1 (>= 4.8)'
    'libgtksourceview-5.so.0' = 'libgtksourceview-5-0 (>= 5.6)'
}

# The names that the dynamic section of an ELF file of 64 bits asks the loader for.
function Get-NeededLibraries([byte[]]$File) {
    if ([BitConverter]::ToUInt32($File,0) -ne 0x464c457f -or $File[4] -ne 2 -or $File[5] -ne 1 -or [BitConverter]::ToUInt16($File,18) -ne 62) { throw 'Not an ELF file for x86_64' }
    $table = [BitConverter]::ToInt64($File,32)
    $size = [BitConverter]::ToUInt16($File,54)
    $segments = for ($i = 0; $i -lt [BitConverter]::ToUInt16($File,56); $i++) {
        $at = $table + $i*$size
        [pscustomobject]@{ Type = [BitConverter]::ToUInt32($File,$at); Offset = [BitConverter]::ToInt64($File,$at+8)
            Address = [BitConverter]::ToInt64($File,$at+16); Size = [BitConverter]::ToInt64($File,$at+32) }
    }
    $dynamic = $segments | Where-Object Type -eq 2
    $needed = [Collections.Generic.List[long]]::new()
    $strings = 0L
    for ($at = $dynamic.Offset; $at -lt $dynamic.Offset + $dynamic.Size; $at += 16) {
        $value = [BitConverter]::ToInt64($File,$at+8)
        switch ([BitConverter]::ToInt64($File,$at)) { 1 { $needed.Add($value) } 5 { $strings = $value } }
    }
    $segment = $segments | Where-Object { $_.Type -eq 1 -and $strings -ge $_.Address -and $strings -lt $_.Address + $_.Size }
    foreach ($name in $needed) {
        $start = $strings - $segment.Address + $segment.Offset + $name
        [Text.Encoding]::ASCII.GetString($File, $start, [Array]::IndexOf($File, [byte]0, $start) - $start)
    }
}

$changed = [DateTimeOffset]::FromUnixTimeSeconds([long](git -C $root log -1 --format=%ct))
if (!$Version) {
    $release = (Select-String -LiteralPath "$root/apps/linux/Cargo.toml" -Pattern '^version = "([0-9.]+)"$').Matches[0].Groups[1].Value
    # Sorts before the release of this number, and after the packages of earlier commits.
    $Version = "$release~dev.$($changed.UtcDateTime.ToString('yyyyMMddHHmm'))"
}
if ($Version -notmatch '^[0-9][A-Za-z0-9.+~]*$') { throw "Not a version of a package: $Version" }

$text = { param([string]$content) ,[Text.UTF8Encoding]::new($false).GetBytes($content.Replace("`r`n","`n")) }
$files = [ordered]@{}
$depends = [Collections.Generic.SortedSet[string]]::new([StringComparer]::Ordinal)
foreach ($program in $programs) {
    $bytes = [IO.File]::ReadAllBytes("$dist/$program")
    foreach ($library in Get-NeededLibraries $bytes) {
        if (!$libraries.Contains($library)) { throw "$program needs $library, which no package here is known for" }
        [void]$depends.Add($libraries[$library])
    }
    $files["$place/$program"] = @{ Data = $bytes; Mode = 493 } # 0755
}
$links = [ordered]@{}
foreach ($program in 'sanukite','sanukite-desktop','sanukite-server') { $links["usr/bin/$program"] = "../lib/sanukite/$program" }
$files['usr/share/applications/org.sanukite.Desktop.desktop'] = @{ Data = & $text ([IO.File]::ReadAllText("$root/apps/linux/org.sanukite.Desktop.desktop")) }
$files['usr/share/icons/hicolor/scalable/apps/org.sanukite.Desktop.svg'] = @{ Data = & $text ([IO.File]::ReadAllText("$root/apps/linux/org.sanukite.Desktop.svg")) }

# The profile of the archive, for the programs in their fixed place and under a name of its own.
# A profile that was put in place for an unpacked archive stays as it is.
$apparmor = [IO.File]::ReadAllText("$root/apps/linux/sanukite.apparmor").Replace("`r`n","`n")
$apparmor = $apparmor.Substring($apparmor.IndexOf('abi <abi/4.0>'))
foreach ($change in @('profile sanukite "@DIR@/','profile usr.lib.sanukite "/usr/lib/sanukite/'),@('<local/sanukite>','<local/usr.lib.sanukite>')) {
    if ($apparmor.Split($change[0]).Count -ne 2) { throw "Unexpected AppArmor profile: $($change[0])" }
    $apparmor = $apparmor.Replace($change[0],$change[1])
}
$apparmor = @'
# Ubuntu 24.04 and later give the capabilities of a user namespace only to a program whose
# profile allows it. Bubblewrap needs them to isolate a plugin and the page of an HTML app.
# This profile confines nothing. The package of Sanukite replaces this file: changes belong
# in /etc/apparmor.d/local/usr.lib.sanukite.

'@.Replace("`r`n","`n") + "`n" + $apparmor
$files['usr/share/sanukite/apparmor'] = @{ Data = & $text $apparmor }

$notices = [IO.Directory]::CreateDirectory((Join-Path $root '.tools/deb-notices')).FullName
try {
    & "$PSScriptRoot/notices.ps1" -Linux -Destination $notices
    $files['usr/share/doc/sanukite/THIRD-PARTY-NOTICES.txt'] = @{ Data = [IO.File]::ReadAllBytes("$notices/THIRD-PARTY-NOTICES.txt") }
} finally { Remove-Item -LiteralPath $notices -Recurse -Force }
$files['usr/share/doc/sanukite/copyright'] = @{ Data = & $text ([IO.File]::ReadAllText("$root/LICENSE") + "`n`n" + [IO.File]::ReadAllText("$root/LICENSE-APACHE")) }
foreach ($document in 'linux.md','server-run.md') { $files["usr/share/doc/sanukite/$document"] = @{ Data = & $text ([IO.File]::ReadAllText("$root/docs/$document")) } }

$installed = [math]::Ceiling((($files.Values | ForEach-Object { [math]::Ceiling($_.Data.Length/1024) }) | Measure-Object -Sum).Sum)
$control = @"
Package: sanukite
Version: $Version
Architecture: amd64
Maintainer: Sanukite
Installed-Size: $installed
Depends: $($depends -join ', ')
Recommends: bubblewrap, libsecret-tools, libwebkitgtk-6.0-4, libenchant-2-2
Section: editors
Priority: optional
Homepage: https://github.com/hckaye/sanukite
Description: notes in a folder of Markdown files
 Sanukite edits the Markdown files of a folder, links and searches them, and
 synchronizes them with a server of your own. The package has the desktop
 client, the command line and the server.
 .
 Plugins and HTML apps need bubblewrap, HTML apps also WebKitGTK, and
 synchronization needs libsecret-tools and a running Secret Service. The
 spell check uses the dictionaries that libenchant-2-2 finds.

"@
# AppArmor before 4.0, as in Debian 12, cannot read the profile and does not need it.
$postinst = @'
#!/bin/sh
set -e
profile=/etc/apparmor.d/usr.lib.sanukite
if [ "$1" = configure ] && [ -e /etc/apparmor.d/abi/4.0 ]; then
    cp /usr/share/sanukite/apparmor "$profile"
    chmod 644 "$profile"
    if aa-enabled --quiet 2> /dev/null; then
        apparmor_parser --replace "$profile" ||
            echo "sanukite: the AppArmor profile was not loaded. Plugins and HTML apps may not start." >&2
    fi
fi
'@
$postrm = @'
#!/bin/sh
set -e
profile=/etc/apparmor.d/usr.lib.sanukite
case "$1" in
    remove|purge)
        if [ -e "$profile" ]; then
            if aa-enabled --quiet 2> /dev/null; then apparmor_parser --remove "$profile" || true; fi
            rm -f "$profile"
        fi ;;
esac
'@
$sums = ($files.GetEnumerator() | ForEach-Object { "$([Convert]::ToHexString([Security.Cryptography.MD5]::HashData([byte[]]$_.Value.Data)).ToLowerInvariant())  $($_.Key)" }) -join "`n"

# Every folder has an entry of its own ahead of what it holds, owned by root like the rest.
function New-Archive([Collections.IDictionary]$Files,[Collections.IDictionary]$Links) {
    $output = [IO.MemoryStream]::new()
    $tar = [System.Formats.Tar.TarWriter]::new([IO.Compression.GZipStream]::new($output,[IO.Compression.CompressionLevel]::Optimal,$true))
    $made = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $add = {
        param([string]$type,[string]$name,[int]$mode,$data,[string]$link)
        $entry = [System.Formats.Tar.UstarTarEntry]::new($type,$name)
        $entry.Mode = [IO.UnixFileMode]$mode
        $entry.UserName = $entry.GroupName = 'root'
        $entry.ModificationTime = $changed
        if ($link) { $entry.LinkName = $link }
        if ($data) { $entry.DataStream = [IO.MemoryStream]::new([byte[]]$data) }
        $tar.WriteEntry($entry)
    }
    try {
        & $add 'Directory' './' 493
        foreach ($name in @($Files.Keys) + @($Links.Keys)) {
            $folders = $name.Split('/')
            for ($i = 1; $i -lt $folders.Count; $i++) {
                $folder = './' + ($folders[0..($i-1)] -join '/') + '/'
                if ($made.Add($folder)) { & $add 'Directory' $folder 493 }
            }
            if ($Links.Contains($name)) { & $add 'SymbolicLink' "./$name" 511 $null $Links[$name] }
            else { & $add 'RegularFile' "./$name" $(if ($Files[$name].Mode) { $Files[$name].Mode } else { 420 }) $Files[$name].Data }
        }
    } finally { $tar.Dispose() }
    ,$output.ToArray()
}
$controls = [ordered]@{
    control = @{ Data = & $text $control }
    md5sums = @{ Data = & $text "$sums`n" }
    postinst = @{ Data = & $text "$postinst`n"; Mode = 493 }
    postrm = @{ Data = & $text "$postrm`n"; Mode = 493 }
}
$archive = Join-Path $root "dist/sanukite_${Version}_amd64.deb"
$deb = [IO.File]::Create($archive)
try {
    $deb.Write([Text.Encoding]::ASCII.GetBytes("!<arch>`n"))
    foreach ($member in @('debian-binary',(& $text "2.0`n")),@('control.tar.gz',(New-Archive $controls ([ordered]@{}))),@('data.tar.gz',(New-Archive $files $links))) {
        $header = '{0,-16}{1,-12}{2,-6}{3,-6}{4,-8}{5,-10}' -f $member[0],$changed.ToUnixTimeSeconds(),0,0,'100644',$member[1].Length
        $deb.Write([Text.Encoding]::ASCII.GetBytes($header + [char]0x60 + "`n"))
        $deb.Write([byte[]]$member[1])
        if ($member[1].Length % 2) { $deb.WriteByte(10) }
    }
} finally { $deb.Dispose() }
Get-FileHash -LiteralPath $archive -Algorithm SHA256
