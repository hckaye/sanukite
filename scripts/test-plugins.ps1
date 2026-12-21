#requires -Version 7.4
# Exercise the packaged CLI and its adjacent isolated worker using only temporary data.
param([string]$Cli = "$PSScriptRoot/../dist/windows-x64/sanukite.exe")
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false
$Cli = (Resolve-Path -LiteralPath $Cli).Path
$fixture = [IO.Directory]::CreateTempSubdirectory("sanukite-extensions-")
$root = $fixture.CreateSubdirectory("vault").FullName
$state = Join-Path $fixture.FullName "state"
$examples = (Resolve-Path "$PSScriptRoot/../plugins").Path
function Invoke-PluginCheck([hashtable]$Request, [switch]$Denied, [switch]$FromCmd) {
    $requestBody = $Request + @{root = $root; stateDir = $state}
    $json = $requestBody | ConvertTo-Json -Compress
    $answer = if ($FromCmd) {
        # cmd.exe hands its per-drive current directories ("=C:") to the child process.
        $json | & $env:ComSpec /d /c "cd /d `"$root`" && `"$Cli`" call" | ConvertFrom-Json
    } else {
        $json | & $Cli call | ConvertFrom-Json
    }
    if ($Denied) {
        if ($LASTEXITCODE -ne 1 -or $answer.ok -ne $false) { throw "Expected refusal of $($Request.op)" }
        return
    }
    if ($LASTEXITCODE -ne 0 -or !$answer.ok) { throw "Failed $($Request.op) $($answer.error)" }
    return $answer.data
}
try {
    # Shows what the sandbox itself reports when it cannot start the worker on this machine.
    & $Cli isolation
    if ($LASTEXITCODE -ne 0) { throw "The isolated worker cannot start" }
    foreach ($example in "markdown-list","task-list") {
        if ($example -eq "markdown-list") {
            $prefix = "# 日本語 👨🏽‍💻`n"
            $text = $prefix + "・香川`n・讃岐`n"
        } else {
            $prefix = ""
            $text = "- [ ] 資料 🌸`n- [x] 確認`n・ 記録"
        }
        $note = Invoke-PluginCheck @{op="save";path="$example.md";version="";text=$text}
        $selection = @{op="command";path=$note.path;version=$note.version
            start=[Text.Encoding]::UTF8.GetByteCount($prefix);end=[Text.Encoding]::UTF8.GetByteCount($text)}
        $directory = Join-Path $examples $example
        $plugin = Invoke-PluginCheck @{op="install";directory=$directory}
        $action = $selection + @{command=$plugin.commands[0].id;plugin=$plugin.id}
        Invoke-PluginCheck $action -Denied
        Invoke-PluginCheck @{op="grant";directory=$directory;hash=$plugin.hash}
        $started = [Diagnostics.Stopwatch]::GetTimestamp()
        $result = Invoke-PluginCheck $action
        $elapsed = [Diagnostics.Stopwatch]::GetElapsedTime($started).TotalMilliseconds
        if ($example -eq "task-list") {
            if ($result.items.Count -ne 1 -or $result.items[0].title -ne "資料 🌸" -or $result.id) {throw "Incorrect read-only result"}
            if ($IsWindows) {
                $viaShell = Invoke-PluginCheck $action -FromCmd
                if ($viaShell.items.Count -ne 1 -or $viaShell.items[0].title -ne "資料 🌸") {throw "Isolated worker failed below cmd.exe"}
            }
        } elseif (!$result.id -or $result.after -cne ($prefix + "- 香川`n- 讃岐`n")) {throw "Incorrect replacement"}
        Write-Host ("Sanukite {0} first granted call (CLI + isolated worker) {1:F2} ms" -f $example,$elapsed)
        Invoke-PluginCheck @{op="revoke";id=$plugin.id}
        Invoke-PluginCheck $action -Denied
        if ($result.id) {Invoke-PluginCheck @{op="approve";id=$result.id} -Denied}
        if ((Invoke-PluginCheck @{op="read";path=$note.path}).text -cne $text) {throw "Unexpected edit"}
        Write-Host "Verified external $example and revocation"
    }
}
finally {
    $resolved = (Resolve-Path -LiteralPath $fixture.FullName).Path
    if ($resolved -eq $fixture.FullName -and $fixture.Name.StartsWith("sanukite-extensions-") -and
        $resolved.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath()), [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
