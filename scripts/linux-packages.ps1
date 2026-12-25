#requires -Version 7.4
# Cache verified Debian payloads, skipping all maintainer scripts. The archive of Ubuntu holds
# packages of the same form, and names its own top folders. A package that the archive no
# longer serves is fetched by its file name from $Fallback, when one is given.
function Get-SanukiteDebianPackages([string[]]$Packages,[string]$Directory,[string]$Archive='https://deb.debian.org/debian',[string]$Fallback='') {
    $packages | ForEach-Object -Parallel {
        $ErrorActionPreference = 'Stop'
        $PSNativeCommandUseErrorActionPreference = $true
        $name, $sha, $file = $_.Split(' ')
        if ($name -notmatch '^[a-z0-9][a-z0-9.+-]+$' -or $sha -notmatch '^[a-f0-9]{64}$' -or $file -notmatch '^pool/(main|universe)/[A-Za-z0-9.+~_/-]+\.deb$') { throw "Unexpected Debian package entry" }
        $path = Join-Path $using:Directory $name
        if (!(Test-Path -LiteralPath "$path.deb")) {
            $sources = @("$using:Archive/$file")
            if ($using:Fallback) { $sources += "$using:Fallback/$(Split-Path -Leaf $file)" }
            # The messages of curl are kept here. On the error stream, the first failure would end
            # the run before the fallback is tried.
            $PSNativeCommandUseErrorActionPreference = $false
            $messages = foreach ($source in $sources) {
                curl.exe -fsSL --proto '=https' --retry 2 --max-time 120 -o "$path.deb" $source 2>&1
                if ($LASTEXITCODE -eq 0) { break }
            }
            $fetched = $LASTEXITCODE -eq 0
            $PSNativeCommandUseErrorActionPreference = $true
            if (!$fetched) {
                if (Test-Path -LiteralPath "$path.deb") { Remove-Item -LiteralPath "$path.deb" }
                throw "Could not fetch $name. $($messages -join ' ')"
            }
        }
        if ((Get-FileHash "$path.deb" -Algorithm SHA256).Hash -ne $sha) {
            # The next run fetches it again.
            Remove-Item -LiteralPath "$path.deb"
            throw "SHA256 mismatch $name"
        }
        # The package of a kernel of Ubuntu holds its files uncompressed.
        $archive = tar -tf "$path.deb" | Where-Object { $_ -match '^data\.tar(\.|$)' }
        tar -xOf "$path.deb" $archive > "$path.tar.xz"
        tar -cf "$path.tar" "@$path.tar.xz"
    } -ThrottleLimit 6
}
