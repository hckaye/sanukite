#requires -Version 7.4
# Use -Prepare once for portable tooling and verified packages. Default mode is offline.
# -Accel whpx is much faster where the Windows Hypervisor Platform is enabled. The default needs nothing from the host.
# -Session runs one check of scripts/linux-session.sh in place of the smoke test, in a guest that
# also has sway, Fcitx 5 and Mozc.
# -Ubuntu fills the guest with the programs and libraries of Ubuntu 24.04 in place of those of
# Debian 12, on the same kernel, for the smoke test or a session check. Only that guest has
# IBus. -Prepare fetches these packages when -Ubuntu is given too.
param([switch]$Prepare, [switch]$CrossSync, [ValidateSet('tcg','whpx')][string]$Accel='tcg',
    [ValidateSet('','ibus','fcitx','wayland','fcitx-wayland','fcitx-wayland-start')][string]$Session='',
    [switch]$Ubuntu)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=(Resolve-Path "$PSScriptRoot/..").Path
$vm=[IO.Directory]::CreateDirectory("$root/.tools/linux-vm").FullName
$packages=[IO.Directory]::CreateDirectory("$root/.tools/linux-cross").FullName
if ($Session -and $CrossSync) { throw 'A session check and the test between two systems run in guests of their own.' }
if ($Ubuntu -and $CrossSync) { throw 'The test between two systems runs in the guest with the packages of Debian.' }
if ($Session -eq 'ibus' -and !$Ubuntu) { throw 'Only the guest with the packages of Ubuntu has IBus. Add -Ubuntu.' }
$manifest=Get-Content "$PSScriptRoot/linux-smoke.debs"
$sessionPackages=Get-Content "$PSScriptRoot/linux-session.debs"
$ubuntuPackages=Get-Content "$PSScriptRoot/linux-ubuntu.debs"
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
    # The archive of Ubuntu stops serving a package once a newer version replaces it. Launchpad
    # still serves the replaced versions by their file names.
    if ($Ubuntu) {
        Get-SanukiteDebianPackages $ubuntuPackages $ubuntuCache 'https://archive.ubuntu.com/ubuntu' 'https://launchpad.net/ubuntu/+archive/primary/+files'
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
if ($Ubuntu) {
    $manifest=$ubuntuPackages
    $packages=$ubuntuCache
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
    foreach($directory in 'bin','lib','lib64') {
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
                if ($Ubuntu -and $path -cmatch '^(bin|lib|lib64)(/|$)') { $path="usr/$path" }
                if ($path -cnotmatch '^(bin/(busybox|ps)$|lib(64)?/|usr/lib(64)?(/|$)|usr/bin/(busybox|ps|Xvfb|xdotool|xkbcomp|bwrap|xdg-dbus-proxy|xwd|dwm\.default|sway|swaymsg|wtype|wl-copy|wl-paste|fcitx5|fcitx5-remote|ibus|ibus-daemon|dbus-daemon|dbus-monitor|gdbus|pgrep)$|usr/libexec(/(ibus-|dconf-service$)|$)|etc/(fonts|dconf)|usr/share/(X11|fonts|fontconfig|glib-2.0|gtksourceview-5|glvnd|drirc\.d|fcitx5|ibus))') {continue}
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
    foreach ($name in 'sanukite','sanukite-server','sanukite-plugin','sanukite-desktop') {
        $file=[IO.File]::OpenRead("$root/dist/linux-x64/$name")
        try {Add-GuestEntry "app/$name" 0x81ed $file $file.Length} finally {$file.Dispose()}
    }
    foreach ($pair in @(@('init','linux-init.sh'),@('smoke','linux-smoke.sh'),@('session','linux-session.sh'))) {
        $text=[IO.File]::ReadAllText("$PSScriptRoot/$($pair[1])").Replace("`r`n","`n")
        $bytes=[Text.Encoding]::UTF8.GetBytes($text)
        Add-GuestEntry $pair[0] 0x81ed ([IO.MemoryStream]::new($bytes)) $bytes.Length
    }
    if ($CrossSync) {
        $file=[IO.File]::OpenRead("$vm/e1000.ko")
        try {Add-GuestEntry 'e1000.ko' 0x81a4 $file $file.Length} finally {$file.Dispose()}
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
# A session check gets four processors. A client that asked sway for its text input after its
# window had a size was offered the keyboard in each of 40 starts with one processor, and in
# 30 of 40 with four, on the packages of Ubuntu.
$processors=if ($Session) {'4'} else {'1'}
$arguments=@('-nodefaults','-accel',$Accel,'-cpu',$cpu,'-smp',$processors,'-m','4096','-nic',$nic,'-display','none','-monitor','none','-serial','file:serial.log','-no-reboot','-kernel','linux','-initrd','guest.cpio','-append',('"' + $boot + '"'))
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
    Get-Content -LiteralPath $log | Where-Object {$_ -notmatch 'sanukite://pair'}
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
