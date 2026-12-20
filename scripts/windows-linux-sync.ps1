# Invoked by linux-smoke.ps1 -CrossSync. Only ephemeral, synthetic notes.
function Test-SanukiteCrossSync([string]$Cli,[string]$Log,[int]$Port) {
    $fixture=[IO.Directory]::CreateTempSubdirectory('sanukite-cross-')
    $vault=$fixture.CreateSubdirectory('vault').FullName
    function Invoke-SanukiteFixture([hashtable]$Request,[switch]$ExpectRevoked) {
        $Request.root=$vault
        $Request.stateDir=Join-Path $fixture.FullName 'state'
        $PSNativeCommandUseErrorActionPreference=$false
        $reply=$Request | ConvertTo-Json -Compress | & $Cli call | ConvertFrom-Json
        if ($ExpectRevoked) {
            if ($LASTEXITCODE -ne 1 -or $reply.ok -or $reply.code -ne 'unauthorized') {
                throw 'Expected a revoked device to be denied'
            }
            return
        }
        if ($LASTEXITCODE -ne 0 -or !$reply.ok) {throw "Failed $($Request.op) $($reply.error)"}
        $reply.data
    }
    function Wait-SanukiteGuest([string]$Marker) {
        $deadline=[DateTime]::UtcNow.AddSeconds(35)
        do {
            if (Select-String -LiteralPath $Log -Pattern "^$Marker$" -Quiet) {return}
            if (Select-String -LiteralPath $Log -Pattern '^SANUKITE_SMOKE_FAILED$' -Quiet) {break}
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        throw "Linux did not reach $Marker"
    }
    try {
        $invite=(Select-String -LiteralPath $Log -Pattern '^sanukite://pair#').Line
        if (!$invite.StartsWith("sanukite://pair#v1|https://127.0.0.1:$Port|")) {throw 'Unexpected endpoint'}
        $pair=Invoke-SanukiteFixture @{op='pair';invite=$invite;device='WindowsFixture';review=$true}
        $sync=@{op='sync';credentials=$pair.credentials}
        $paused=Invoke-SanukiteFixture $sync
        if (!$paused.review -or $paused.sent -or $paused.received) {throw 'Initial transfer was not paused'}
        $preview=Invoke-SanukiteFixture @{op='syncPreview';credentials=$pair.credentials}
        if ($preview.localCount -ne 0 -or $preview.remoteCount -ne 2) {throw 'Unexpected inventory'}
        $null=Invoke-SanukiteFixture @{op='approveSync';token=$preview.token}
        $incoming=Invoke-SanukiteFixture $sync
        $note=Join-Path $vault 'target.md'
        $hash=(Get-FileHash -LiteralPath (Join-Path $vault 'pixel.png')).Hash
        if ($incoming.received -ne 2 -or [IO.File]::ReadAllText($note) -cne "共通の原稿 🌸`r`n" -or
            !(Select-String -LiteralPath $Log -Pattern "^$hash +notes/pixel\.png$" -Quiet)) {
            throw 'Downloaded data differs from guest'
        }
        Write-Host 'Linux to Windows over TLS: first-sync approval, CRLF and PNG verified'
        [IO.File]::WriteAllText((Join-Path $vault 'windows.md'),"Windows から`n")
        if ((Invoke-SanukiteFixture $sync).sent -ne 1) {throw 'Upload failed'}
        [IO.File]::WriteAllText($note,"Windows で編集 🌸`r`n")
        Wait-SanukiteGuest SANUKITE_LINUX_EDIT
        if ((Invoke-SanukiteFixture $sync).conflicts -ne 1) {throw 'Missing conflict'}
        $entry=Invoke-SanukiteFixture @{op='conflicts'}
        if ($entry.path -ne 'target.md' -or $entry.local -notmatch 'Windows で編集' -or
            $entry.remote -notmatch 'Linux で編集') {throw 'Unexpected conflict'}
        $null=Invoke-SanukiteFixture @{op='resolveConflict';id=$entry.id;choice='both'}
        $merged=Invoke-SanukiteFixture $sync
        if ($merged.sent -ne 1 -or $merged.pending -or $merged.conflicts) {throw 'Failed to keep both versions'}
        Wait-SanukiteGuest SANUKITE_WINDOWS_REVOKED
        Invoke-SanukiteFixture $sync -ExpectRevoked
        Write-Host 'Windows to Linux over TLS: both edits preserved, revoked client rejected'
    } finally {
        $path=(Resolve-Path -LiteralPath $fixture.FullName).Path
        if ($path -eq $fixture.FullName -and $fixture.Name.StartsWith('sanukite-cross-') -and
            $path.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath()),[StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $path -Force -Recurse
        }
    }
}
