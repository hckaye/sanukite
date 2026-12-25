#requires -Version 7.4
# Use -Prepare once for portable tooling and verified packages. Default mode is offline.
# -Accel whpx is much faster where the Windows Hypervisor Platform is enabled. The default needs nothing from the host.
# -Session runs one check of scripts/linux-session.sh in place of the smoke test, in a guest that
# also has sway, Fcitx 5 and Mozc.
# -Ubuntu fills the guest with the programs and libraries of Ubuntu 24.04 in place of those of
# Debian 12, on the same kernel, for the smoke test or a session check. Only that guest has
# IBus. -Prepare fetches these packages when -Ubuntu is given too.
# -Pictures adds a Japanese font to that guest and saves pictures of the screen that the
# checks fcitx-candidates, ibus-candidates and ibus-gnome take, for a person to look at. The
# check ibus-gnome adds GNOME Shell and what it loads to that guest.
# -Camera gives the guest with the packages of Debian two cameras that show what the smoke test
# writes to them, so that the test reads the QR code of an invitation with the client. -Prepare
# fetches the driver and the tools for them when -Camera is given too.
# -Package installs the newest package that package-deb.ps1 has left in dist with the dpkg of the
# guest, runs the smoke test with the installed programs as an ordinary user, and removes the
# package. With -Ubuntu the guest also boots the kernel of Ubuntu 24.04. -Prepare fetches dpkg,
# AppArmor and that kernel when -Package is given too.
# -Measure runs measure-linux.sh in place of the smoke test, once with the Cairo renderer of GTK
# and once with the one GTK chooses, and saves its two results in .tools/linux-vm. The guest has
# no GPU, no disk and no other program, so its times are not those of a computer with Linux.
param([switch]$Prepare, [switch]$CrossSync, [ValidateSet('tcg','whpx')][string]$Accel='tcg',
    [ValidateSet('','ibus','fcitx','wayland','fcitx-wayland','fcitx-wayland-start','ibus-wayland','fcitx-switch','ibus-switch','fcitx-candidates','ibus-candidates','ibus-gnome','names')][string]$Session='',
    [switch]$Ubuntu, [switch]$Pictures, [switch]$Camera, [switch]$Package, [switch]$Measure)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=(Resolve-Path "$PSScriptRoot/..").Path
$vm=[IO.Directory]::CreateDirectory("$root/.tools/linux-vm").FullName
$packages=[IO.Directory]::CreateDirectory("$root/.tools/linux-cross").FullName
if ($Session -and $CrossSync) { throw 'A session check and the test between two systems run in guests of their own.' }
if ($Ubuntu -and $CrossSync) { throw 'The test between two systems runs in the guest with the packages of Debian.' }
if ($Session -eq 'names' -and !$Ubuntu) { throw 'Only the guest with the packages of Ubuntu has the bus for screen readers. Add -Ubuntu.' }
if ($Session -in 'ibus','ibus-wayland','ibus-switch','ibus-candidates','ibus-gnome' -and !$Ubuntu) { throw 'Only the guest with the packages of Ubuntu has IBus. Add -Ubuntu.' }
if ($Pictures -and !($Ubuntu -and $Session -in 'fcitx-candidates','ibus-candidates','ibus-gnome')) { throw 'Pictures are taken in the checks fcitx-candidates, ibus-candidates and ibus-gnome with the packages of Ubuntu. Add -Ubuntu and one of them as -Session.' }
if ($Camera -and ($Session -or $Ubuntu -or $CrossSync)) { throw 'The cameras are for the smoke test with the packages of Debian.' }
if ($Package -and ($Session -or $CrossSync -or $Camera)) { throw 'The package is tried in a guest of its own.' }
if ($Measure -and ($Session -or $CrossSync -or $Camera -or $Package)) { throw 'The measurement has a guest of its own.' }
if ($Package) {
    $built=Get-ChildItem -Path "$root/dist/sanukite_*_amd64.deb" | Sort-Object LastWriteTime | Select-Object -Last 1
    if (!$built) { throw 'Build the package with package-deb.ps1 first.' }
}
$manifest=Get-Content "$PSScriptRoot/linux-smoke.debs"
$cameraPackages=Get-Content "$PSScriptRoot/linux-camera.debs"
$sessionPackages=Get-Content "$PSScriptRoot/linux-session.debs"
$ubuntuPackages=Get-Content "$PSScriptRoot/linux-ubuntu.debs"
$fontPackages=Get-Content "$PSScriptRoot/linux-ubuntu-fonts.debs"
$gnomePackages=Get-Content "$PSScriptRoot/linux-ubuntu-gnome.debs"
$namesPackages=Get-Content "$PSScriptRoot/linux-ubuntu-names.debs"
$packageTools=Get-Content "$PSScriptRoot/$(if ($Ubuntu) { 'linux-ubuntu-package.debs' } else { 'linux-package.debs' })"
$ubuntuCache=[IO.Directory]::CreateDirectory("$root/.tools/linux-ubuntu").FullName
. "$PSScriptRoot/linux-packages.ps1"

function Get-SanukiteArtifact($name, $url, $hash) {
    $local=Join-Path $vm $name
    if (!(Test-Path -LiteralPath $local)) {
        if (!$Prepare) { throw "Missing $name. Run with -Prepare first." }
        curl.exe -fsSL --proto '=https' --retry 2 --max-time 180 -o $local $url
    }
    $algorithm=if ($hash.Length -eq 128) { 'SHA512' } else { 'SHA256' }
    if ((Get-FileHash -LiteralPath $local -Algorithm $algorithm).Hash -ne $hash) { throw "Invalid checksum for $name" }
}

# QEMU Windows builds linked by https://www.qemu.org/download/#windows .
# Extract NSIS and SFX payloads without launching their installers.
if ($Prepare) {
    Get-SanukiteArtifact 7zr.exe 'https://github.com/ip7z/7zip/releases/download/26.06/7zr.exe' 'e80db2dad715a6c5adabe292d31ed54e11f4e9b99ca349827b50573b175891bc'
    Get-SanukiteArtifact 7z2606.exe 'https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.exe' '9b697f65ecc2d9b0152f5ee96d72dde522a7827690349d9307935dacf40f42ec'
    Get-SanukiteArtifact qemu.exe 'https://qemu.weilnetz.de/w64/qemu-w64-setup-20261218.exe' 'ce9e978ccf715a9cb987c7097ce7e99eb60567af771672eb215895943e89e3e0fa86dafa21394cd4dcfcb9b3f796515c43daa3dd1bef8983917bcc0466a6d2c8'
    & "$vm/7zr.exe" x -y "-o$vm" "$vm/7z2606.exe" 7z.exe 7z.dll | Out-Null
    & "$vm/7z.exe" x -y "-o$vm/qemu" "$vm/qemu.exe" qemu-system-x86_64.exe '*.dll' 'share\*.bin' 'share\*.rom' | Out-Null
    Get-SanukiteDebianPackages ($manifest + $sessionPackages) $packages
    if ($Camera) { Get-SanukiteDebianPackages $cameraPackages $packages }
    if ($Package -and !$Ubuntu) { Get-SanukiteDebianPackages $packageTools $packages }
    # The archive of Ubuntu stops serving a package once a newer version replaces it. Launchpad
    # still serves the replaced versions by their file names.
    if ($Ubuntu) {
        Get-SanukiteDebianPackages $ubuntuPackages $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
        if ($Package) {
            Get-SanukiteDebianPackages $packageTools $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
        }
        if ($Pictures) {
            Get-SanukiteDebianPackages $fontPackages $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
        }
        if ($Session -eq 'names') {
            Get-SanukiteDebianPackages $namesPackages $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
        }
        if ($Session -eq 'ibus-gnome') {
            Get-SanukiteDebianPackages $gnomePackages $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
        }
    }
}
Get-SanukiteArtifact linux 'https://deb.debian.org/debian/dists/bookworm/main/installer-amd64/20230607+deb12u15/images/netboot/debian-installer/amd64/linux' 'd8808aa4ca188560da1e6d749dcb930c87a5fd8b11ebff1f3fa6d728af35203d'
if ($CrossSync) {
    . "$PSScriptRoot/windows-linux-sync.ps1"
    $cli=(Resolve-Path "$root/dist/windows-x64/sanukite.exe").Path
    Get-SanukiteArtifact netboot.gz 'https://deb.debian.org/debian/dists/bookworm/main/installer-amd64/20230607+deb12u15/images/netboot/debian-installer/amd64/initrd.gz' 'cb24a28a5ba13dfb22e6e75bdd8ab997dbdee6e3ec6c1102f6c7f93044bd817d'
    tar.exe -xOf "$vm/netboot.gz" lib/modules/6.1.0-50-amd64/kernel/drivers/net/ethernet/intel/e1000/e1000.ko > "$vm/e1000.ko"
    $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    try { $listener.Start(); $port=$listener.LocalEndpoint.Port } finally { $listener.Stop() }
}

if ($Session) { $manifest+=$sessionPackages }
# The tools that set the cameras up and draw a QR code. The package of the kernel is read for
# its modules alone, further down.
if ($Camera) { $manifest+=$cameraPackages | Where-Object { $_ -notmatch '^linux-image-' } }
if ($Ubuntu) {
    $manifest=$ubuntuPackages
    $packages=$ubuntuCache
    # The runner of the CI has no Japanese font, and neither has this guest without -Pictures.
    if ($Pictures) { $manifest+=$fontPackages }
    # GNOME Shell and what it loads, for the one check that runs under it.
    if ($Session -eq 'ibus-gnome') { $manifest+=$gnomePackages }
    # The bus on which GTK answers a screen reader.
    if ($Session -eq 'names') { $manifest+=$namesPackages }
}
$kernel='linux'
$paths='bin/(busybox|ps)$|lib(64)?/|usr/lib(64)?(/|$)|usr/bin/(busybox|ps|Xvfb|xdotool|xkbcomp|bwrap|xdg-dbus-proxy|xwd|dwm\.default|sway|swaymsg|gnome-shell|wtype|wl-copy|wl-paste|fcitx5|fcitx5-remote|ibus|ibus-daemon|dbus-daemon|dbus-monitor|gdbus|pgrep|v4l2-ctl|qrencode)$|usr/libexec(/(ibus-|at-spi|dconf-service$)|$)|etc/(fonts|dconf)|usr/share/(X11|fonts|fontconfig|glib-2.0|gtksourceview-5|glvnd|drirc\.d|fcitx5|ibus|gnome-shell|dbus-1(/accessibility-services|$)|defaults)'
if ($Package) {
    # What dpkg knows as installed is what the guest has, in the same versions, so that it checks
    # the dependencies of the package as it does on a computer.
    $known=($manifest + $packageTools) | ForEach-Object { $_.Split(' ')[0] } | Where-Object { $_ -notmatch '^linux-image-' } | ForEach-Object -ThrottleLimit 8 -Parallel {
        $ErrorActionPreference='Stop'
        $PSNativeCommandUseErrorActionPreference=$true
        $deb="$using:packages/$_.deb"
        $member=tar.exe -tf $deb | Where-Object { $_ -match '^control\.tar' }
        $fields=(tar.exe -xOf $deb $member | tar.exe -xOf - ./control) -match '^(Package|Version|Architecture|Multi-Arch|Provides): '
        (@($fields) + 'Status: install ok installed','Maintainer: none','Description: none','') -join "`n"
    }
    $manifest+=$packageTools | Where-Object { $_ -notmatch '^linux-image-' }
    $paths+='|(usr/)?bin/tar$|usr/bin/(dpkg|dpkg-deb|dpkg-query|dpkg-split|dpkg-trigger|desktop-file-validate|aa-enabled)$|(usr/)?sbin(/(ldconfig|ldconfig\.real|apparmor_parser)$|$)|etc/apparmor(\.d)?(/|$)|usr/share/apparmor-features(/|$)'
    if ($Ubuntu) {
        $kernel='linux-ubuntu'
        $image=($packageTools | Where-Object { $_ -match '^linux-image-' }).Split(' ')[0]
        $reader=[System.Formats.Tar.TarReader]::new([IO.File]::OpenRead("$packages/$image.tar"))
        try {
            while (($entry=$reader.GetNextEntry()) -and $entry.Name -notmatch '^\./boot/vmlinuz-') {}
            $entry.ExtractToFile("$vm/$kernel",$true)
        } finally { $reader.Dispose() }
    }
}

# The check prints a picture in base64 between two marks: a PNG file where the first mark says
# so, and else a gzipped dump of xwd. A dump of 24 or 32 bits for a pixel, with the low byte
# first, has its pixels as a BMP file has them from the top down. Its rows can be longer than
# those of the file: Xvfb gave 5600 bytes to a row of 1400 pixels of 24 bits.
function Save-SanukitePictures([string]$Log,[string]$Directory) {
    $name=$null
    $text=[Text.StringBuilder]::new()
    # QEMU still has the log open for writing, which Get-Content allows.
    foreach ($line in Get-Content -LiteralPath $Log) {
        if ($line -match '^PICTURE_BEGIN ([a-z-]+)( png)?\s*$') { $name=$Matches[1]; $png=[bool]$Matches[2]; [void]$text.Clear(); continue }
        if ($name -and $png -and $line -match '^PICTURE_END ') {
            [IO.File]::WriteAllBytes((Join-Path $Directory "$name.png"),[Convert]::FromBase64String($text.ToString()))
            Write-Host "Saved $(Join-Path $Directory "$name.png")"
            $name=$null
            continue
        }
        if ($name -and $line -match '^PICTURE_END ') {
            $unpacked=[IO.MemoryStream]::new()
            $gzip=[IO.Compression.GZipStream]::new([IO.MemoryStream]::new([Convert]::FromBase64String($text.ToString())),[IO.Compression.CompressionMode]::Decompress)
            try { $gzip.CopyTo($unpacked) } finally { $gzip.Dispose() }
            $dump=$unpacked.ToArray()
            # The numbers of the header have their high byte first.
            $field={ param([int]$index) $at=$index*4; ([int]$dump[$at] -shl 24) -bor ([int]$dump[$at+1] -shl 16) -bor ([int]$dump[$at+2] -shl 8) -bor [int]$dump[$at+3] }
            $width=& $field 4; $height=& $field 5; $bits=& $field 11; $stride=& $field 12
            $row=($width*$bits/8+3) -band -4
            if ((& $field 1) -ne 7 -or (& $field 7) -ne 0 -or $bits -notin 24,32 -or $stride -lt $row) { throw "Unexpected form of the picture $name" }
            $start=(& $field 0) + 12*(& $field 19)
            $size=$row*$height
            $file=[IO.File]::Create((Join-Path $Directory "$name.bmp"))
            try {
                $writer=[IO.BinaryWriter]::new($file)
                $writer.Write([byte[]](0x42,0x4d)); $writer.Write([int](54+$size)); $writer.Write([int]0); $writer.Write([int]54)
                $writer.Write([int]40); $writer.Write([int]$width); $writer.Write([int](-$height)); $writer.Write([int16]1); $writer.Write([int16]$bits)
                $writer.Write([int]0); $writer.Write([int]$size); $writer.Write([int]2835); $writer.Write([int]2835); $writer.Write([int]0); $writer.Write([int]0)
                for ($y=0; $y -lt $height; $y++) { $writer.Write($dump,$start+$y*$stride,$row) }
                $writer.Flush()
            } finally { $file.Dispose() }
            Write-Host "Saved $(Join-Path $Directory "$name.bmp")"
            $name=$null
            continue
        }
        if ($name) { [void]$text.Append($line.Trim()) }
    }
}

# Write newc directly. No guest symlink is ever followed or created on Windows.
$names=[Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
function Add-GuestEntry([string]$name,[int]$mode,[IO.Stream]$data=$null,[long]$size=0) {
    if (!$names.Add($name)) {return}
    $encoded=[Text.Encoding]::UTF8.GetBytes($name)
    $header='070701'+( (@($names.Count,$mode,0,0,1,0,$size,0,0,0,0,($encoded.Length+1),0) | ForEach-Object { '{0:x8}' -f $_ }) -join '')
    $image.Write([Text.Encoding]::ASCII.GetBytes($header))
    $image.Write($encoded)
    $image.WriteByte(0)
    while (($image.Position % 4) -ne 0) {$image.WriteByte(0)}
    if ($size) {$data.CopyTo($image)}
    while (($image.Position % 4) -ne 0) {$image.WriteByte(0)}
}

$image=[IO.File]::Create("$vm/guest.cpio")
try {
    foreach($directory in 'usr','usr/bin','usr/share','proc','dev','sys','tmp','etc','run','var','root','app') {
        Add-GuestEntry $directory 0x41ed
    }
    # Ubuntu keeps these folders under /usr and reaches them through links.
    foreach($directory in @('bin','lib','lib64') + @(if ($Package) { 'sbin' })) {
        if ($Ubuntu) {
            Add-GuestEntry "usr/$directory" 0x41ed
            $link=[Text.Encoding]::UTF8.GetBytes("usr/$directory")
            Add-GuestEntry $directory 0xa1ff ([IO.MemoryStream]::new($link)) $link.Length
        } else {
            Add-GuestEntry $directory 0x41ed
        }
    }
    foreach($line in $manifest) {
        $name=$line.Split(' ')[0]
        $reader=[System.Formats.Tar.TarReader]::new([IO.File]::OpenRead("$packages/$name.tar"))
        try {
            while($entry=$reader.GetNextEntry()) {
                $path=$entry.Name.TrimStart('.','/').TrimEnd('/')
                # A few packages of Ubuntu still name a folder that is a link there.
                if ($Ubuntu -and $path -cmatch '^(bin|lib|lib64|sbin)(/|$)') { $path="usr/$path" }
                # Of the Japanese font, the faces without serifs are enough for the pictures.
                if ($path -cmatch 'NotoSerifCJK') {continue}
                if ($path -cnotmatch "^($paths)") {continue}
                switch ($entry.EntryType.ToString()) {
                    'Directory' { Add-GuestEntry $path 0x41ed }
                    'RegularFile' { Add-GuestEntry $path (0x8000 -bor ([int]$entry.Mode -band 0x1ff)) $entry.DataStream $entry.Length }
                    'SymbolicLink' {
                        $link=[Text.Encoding]::UTF8.GetBytes($entry.LinkName)
                        Add-GuestEntry $path 0xa1ff ([IO.MemoryStream]::new($link)) $link.Length
                    }
                    # Mesa ships one driver under several names. The guest gets the other names as links.
                    'HardLink' {
                        $link=[Text.Encoding]::UTF8.GetBytes('/' + $entry.LinkName.TrimStart('.','/'))
                        Add-GuestEntry $path 0xa1ff ([IO.MemoryStream]::new($link)) $link.Length
                    }
                }
            }
        } finally { $reader.Dispose() }
    }
    # The guest that tries the package has the programs from there alone.
    if ($Package) {
        $file=[IO.File]::OpenRead($built.FullName)
        try {Add-GuestEntry 'package.deb' 0x81a4 $file $file.Length} finally {$file.Dispose()}
        foreach ($directory in 'var/lib','var/lib/dpkg','var/lib/dpkg/info','var/lib/dpkg/updates','var/lib/dpkg/triggers','var/log') { Add-GuestEntry $directory 0x41ed }
        $bytes=[Text.Encoding]::UTF8.GetBytes(($known -join "`n"))
        Add-GuestEntry 'var/lib/dpkg/status' 0x81a4 ([IO.MemoryStream]::new($bytes)) $bytes.Length
    }
    else { foreach ($name in 'sanukite','sanukite-server','sanukite-plugin','sanukite-desktop') {
        $file=[IO.File]::OpenRead("$root/dist/linux-x64/$name")
        try {Add-GuestEntry "app/$name" 0x81ed $file $file.Length} finally {$file.Dispose()}
    } }
    foreach ($pair in @(@('init','linux-init.sh'),@('smoke','linux-smoke.sh'),@('session','linux-session.sh'),@('package','linux-package.sh'),@('measure','measure-linux.sh'))) {
        $text=[IO.File]::ReadAllText("$PSScriptRoot/$($pair[1])").Replace("`r`n","`n")
        $bytes=[Text.Encoding]::UTF8.GetBytes($text)
        Add-GuestEntry $pair[0] 0x81ed ([IO.MemoryStream]::new($bytes)) $bytes.Length
    }
    if ($CrossSync) {
        $file=[IO.File]::OpenRead("$vm/e1000.ko")
        try {Add-GuestEntry 'e1000.ko' 0x81a4 $file $file.Length} finally {$file.Dispose()}
    }
    if ($Camera) {
        # vivid, the test driver of the kernel for video, and the modules that it needs, each
        # after those that it needs itself. They come from the package of the kernel that the
        # guest boots, Debian 6.1.176-1. The guest loads them in the order of their numbers.
        $modules='media/mc/mc','media/v4l2-core/videodev','media/common/videobuf2/videobuf2-common','media/common/videobuf2/videobuf2-v4l2',
            'media/rc/rc-core','media/cec/core/cec','media/v4l2-core/v4l2-dv-timings','media/common/v4l2-tpg/v4l2-tpg',
            'media/common/videobuf2/videobuf2-memops','media/common/videobuf2/videobuf2-dma-contig','media/common/videobuf2/videobuf2-vmalloc',
            'media/test-drivers/vivid/vivid'
        $kernel=($cameraPackages | Where-Object { $_ -match '^linux-image-' }).Split(' ')[0]
        $found=0
        Add-GuestEntry 'camera' 0x41ed
        $reader=[System.Formats.Tar.TarReader]::new([IO.File]::OpenRead("$packages/$kernel.tar"))
        try {
            while($entry=$reader.GetNextEntry()) {
                $at=[Array]::IndexOf($modules,($entry.Name -replace '^\./lib/modules/[^/]+/kernel/drivers/','' -replace '\.ko$',''))
                if ($at -lt 0 -or $entry.EntryType.ToString() -ne 'RegularFile') {continue}
                Add-GuestEntry ('camera/{0:d2}-{1}.ko' -f ($at+1),(Split-Path -Leaf $modules[$at])) 0x81a4 $entry.DataStream $entry.Length
                $found++
            }
        } finally { $reader.Dispose() }
        if ($found -ne $modules.Count) { throw "The package of the kernel has $found of the $($modules.Count) modules of the cameras." }
    }
    Add-GuestEntry 'TRAILER!!!' 0
} finally { $image.Dispose() }

# Only the optional cross-OS test has a virtual NIC. No outbound network or LAN listener.
$log="$vm/serial.log"
[IO.File]::WriteAllText($log,'')
$nic='none'
$boot='console=ttyS0 quiet panic=-1 rdinit=/init'
if ($CrossSync) {
    $nic="user,model=e1000,restrict=on,hostfwd=tcp:127.0.0.1:${port}-10.0.2.15:47173"
    $boot+=" SANUKITE_TEST_PORT=$port"
}
# The initramfs holds WebKitGTK and Mesa beside GTK, and is unpacked into memory. Mesa compiles
# its software renderer for the processor it finds, and the LLVM it uses refuses the one that
# "max" describes under TCG.
$cpu=if ($Accel -eq 'tcg') { 'Nehalem' } else { 'max' }
# Pages are drawn with the GL renderer of GTK only where the processor is not emulated.
if ($Accel -ne 'tcg') { $boot+=' SANUKITE_SMOKE_GL=1' }
$marker='SMOKE'
if ($Session) {
    $boot+=" SANUKITE_SESSION=$Session"
    $marker='SESSION'
}
if ($Pictures) { $boot+=' SANUKITE_PICTURES=1' }
if ($Camera) { $boot+=' SANUKITE_CAMERA=1' }
if ($Package) {
    $boot+=' SANUKITE_PACKAGE=1'
    $marker='PACKAGE'
    Write-Host "Trying $($built.Name)"
}
if ($Measure) {
    $boot+=' SANUKITE_PERFORMANCE=1'
    $marker='MEASURE'
}
# A session check gets four processors. A client that asked sway for its text input after its
# window had a size was offered the keyboard in each of 40 starts with one processor, and in
# 30 of 40 with four, on the packages of Ubuntu. The measurement gets as many.
$processors=if ($Session -or $Measure) {'4'} else {'1'}
$arguments=@('-nodefaults','-accel',$Accel,'-cpu',$cpu,'-smp',$processors,'-m','4096','-nic',$nic,'-display','none','-monitor','none','-serial','file:serial.log','-no-reboot','-kernel',$kernel,'-initrd','guest.cpio','-append',('"' + $boot + '"'))
$child=Start-Process -FilePath "$vm/qemu/qemu-system-x86_64.exe" -WorkingDirectory $vm -ArgumentList $arguments -WindowStyle Hidden -PassThru -RedirectStandardError "$vm/qemu.log"
try {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $verified=$false
    # On a Core i7-14700F, the smoke test with debug builds took 213 to 272 seconds on WHPX and
    # 1267 to 1373 on TCG, about 880 of them in the 30 saves that are ended. A session check
    # took at most 57 seconds on either.
    $limit=if ($Session) {300} elseif ($Accel -eq 'whpx') {600} else {2700}
    while (!$child.WaitForExit(500) -and $timer.Elapsed.TotalSeconds -lt $limit) {
        if ($CrossSync -and !$verified -and (Select-String -LiteralPath $log -Pattern '^SANUKITE_PAIR_READY$' -Quiet)) {
            Test-SanukiteCrossSync -Cli $cli -Log $log -Port $port
            $verified=$true
            break
        }
        if (Select-String -LiteralPath $log -Pattern "^SANUKITE_${marker}_(OK|FAILED)$" -Quiet) {break}
    }
    # The lines of a picture are left out of what is shown.
    $picture=$false
    Get-Content -LiteralPath $log | Where-Object {
        if ($_ -match '^PICTURE_BEGIN ') { $picture=$true; return $false }
        if ($_ -match '^PICTURE_END ') { $picture=$false; return $false }
        !$picture -and $_ -notmatch 'sanukite://pair'
    }
    if ($Measure) {
        $name=$null
        foreach ($line in Get-Content -LiteralPath $log) {
            if ($line -match '^MEASURED ([a-z]+)$') { $name="$vm/measure-$($Matches[1]).json"; [IO.File]::WriteAllText($name,'') }
            elseif ($name -and $line -match '^[{"]') { [IO.File]::AppendAllText($name,"$line`n") }
            else { $name=$null }
        }
    }
    if ($Pictures) { Save-SanukitePictures $log ([IO.Directory]::CreateDirectory("$vm/pictures").FullName) }
    if (($CrossSync -and !$verified) -or (!$CrossSync -and !(Select-String -LiteralPath $log -Pattern "^SANUKITE_${marker}_OK$" -Quiet))) {
        Get-Content -LiteralPath "$vm/qemu.log"
        if ($timer.Elapsed.TotalSeconds -ge $limit) { Write-Host "The guest gave no result within $limit seconds." }
        throw "Linux $($marker.ToLowerInvariant()) failed"
    }
} finally {
    if (!$child.HasExited) {$child.Kill(); $child.WaitForExit()}
    if ($CrossSync) {
        $lines = Get-Content -LiteralPath $log | Where-Object {$_ -notmatch 'sanukite://pair'}
        [IO.File]::WriteAllLines($log,[string[]]@($lines))
    }
}
