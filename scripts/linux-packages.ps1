#requires -Version 7.4
# Cache verified Debian payloads, skipping all maintainer scripts. The archive of Ubuntu holds
# packages of the same form, and names its own top folders.
function Get-SanukiteDebianPackages([string[]]$Packages,[string]$Directory,[string]$Archive='https://deb.debian.org/debian') {
    $packages | ForEach-Object -Parallel {
        $ErrorActionPreference = 'Stop'
        $PSNativeCommandUseErrorActionPreference = $true
        $name, $sha, $file = $_.Split(' ')
        if ($name -notmatch '^[a-z0-9][a-z0-9.+-]+$' -or $sha -notmatch '^[a-f0-9]{64}$' -or $file -notmatch '^pool/(main|universe)/[A-Za-z0-9.+~_/-]+\.deb$') { throw "Unexpected Debian package entry" }
        $path = Join-Path $using:Directory $name
        if (!(Test-Path -LiteralPath "$path.deb")) {
            curl.exe -fsSL --proto '=https' --retry 2 --max-time 60 -o "$path.deb" "$using:Archive/$file"
        }
        if ((Get-FileHash "$path.deb" -Algorithm SHA256).Hash -ne $sha) {throw "SHA256 mismatch $name"}
        $archive = tar -tf "$path.deb" | Where-Object { $_ -match '^data\.tar\.' }
        tar -xOf "$path.deb" $archive > "$path.tar.xz"
        tar -cf "$path.tar" "@$path.tar.xz"
    } -ThrottleLimit 6
}
