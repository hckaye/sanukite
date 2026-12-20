#requires -Version 7.4
# Cache verified Debian payloads, skipping all maintainer scripts.
function Get-SanukiteDebianPackages([string[]]$Packages,[string]$Directory) {
    $packages | ForEach-Object -Parallel {
        $ErrorActionPreference = 'Stop'
        $PSNativeCommandUseErrorActionPreference = $true
        $name, $sha, $file = $_.Split(' ')
        if ($name -notmatch '^[a-z0-9][a-z0-9.+-]+$' -or $sha -notmatch '^[a-f0-9]{64}$' -or $file -notlike 'pool/main/*.deb') { throw "Unexpected Debian package entry" }
        $path = Join-Path $using:Directory $name
        if (!(Test-Path -LiteralPath "$path.deb")) {
            curl.exe -fsSL --proto '=https' --retry 2 --max-time 60 -o "$path.deb" "https://deb.debian.org/debian/$file"
        }
        if ((Get-FileHash "$path.deb" -Algorithm SHA256).Hash -ne $sha) {throw "SHA256 mismatch $name"}
        $archive = tar -tf "$path.deb" | Where-Object { $_ -match '^data\.tar\.' }
        tar -xOf "$path.deb" $archive > "$path.tar.xz"
        tar -cf "$path.tar" "@$path.tar.xz"
    } -ThrottleLimit 6
}
