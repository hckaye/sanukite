# -Visible keeps the window of the app on the screen, where it draws frames, and adds the time
# until the frame with the first accepted input was drawn. The window does not take the keyboard.
param(
    [string[]]$Desktop = @("$PSScriptRoot/../dist/windows-x64/desktop"),
    [switch]$CompareMemory,
    [switch]$Visible
)
$ErrorActionPreference = "Stop"
if (!$CompareMemory -and $Desktop.Count -ne 1) { throw 'Use -CompareMemory for multiple builds' }
[string[]]$executables = foreach ($dir in $Desktop) { (Resolve-Path (Join-Path $dir 'Sanukite.Desktop.exe')).Path }
$cli = (Resolve-Path (Join-Path $Desktop[0] '../sanukite.exe')).Path
if (($executables | Sort-Object -Unique).Count -ne $executables.Count) { throw "Use distinct builds" }
function Measure-DesktopProcess([string]$Executable, [string]$Workload) {
    $envVars = @{ SANUKITE_MEASURE_WORKLOAD = $Workload }
    if ($Visible) { $envVars.SANUKITE_MEASURE_VISIBLE = '1' }
    $child = Start-Process -FilePath $Executable -ArgumentList @('--smoke','--startup',('"{0}"' -f $vault)) -PassThru -Environment $envVars `
        -WindowStyle $(if ($Visible) { 'Normal' } else { 'Hidden' })
    if (-not $child.WaitForExit($(if ($Workload -ne "0") {120000} else {15000}))) { $child.Kill(); throw "Readiness timeout" }
    $result = Join-Path ([IO.Path]::GetTempPath()) "sanukite-ready-$($child.Id).json"
    $row = Get-Content -LiteralPath $result -Raw | ConvertFrom-Json
    if ($child.ExitCode -ne 0) {throw $row.error}
    Remove-Item -LiteralPath $result
    $row
}

$unshared = 0L
$fixture = [IO.Directory]::CreateTempSubdirectory("sanukite-perf-")
$vault = $fixture.CreateSubdirectory('vault').FullName
$state = Join-Path $fixture.FullName 'state'
$body = "会議の決定事項、次回の予定、設計と試作の作業記録。日本語の検索と編集を試す。🌸"
$body = ($body+[Environment]::NewLine) * [Math]::Ceiling(10240/[Text.Encoding]::UTF8.GetByteCount($body))
try {
    [IO.File]::WriteAllText((Join-Path $vault '.sanukite-bench'), 'test')
    $measurements = [Collections.Generic.List[object]]::new()
    function Measure-Vault([int]$Count, [int]$Rounds) {
        $series = @{}
        foreach ($program in $executables) { $series[$program] = [Collections.Generic.List[object]]::new() }
        for ($round = 0; $round -lt $Rounds; $round++) {
            # Rotate the first build on each pass over the same fixture.
            $workload = if ($Count -lt 10000) { 'memory' } elseif ($round -eq $Rounds - 1) { '1' } else { '0' }
            for ($slot = 0; $slot -lt $executables.Count; $slot++) {
                $program = $executables[($round + $slot) % $executables.Count]
                $row = Measure-DesktopProcess $program $workload
                if ($workload -ne '0' -and ($row.noteCount -ne $Count -or $row.processCountAfterIndex -lt 1 -or
                    $row.treeWorkingSetAfterIndex -lt $row.workingSetAfterIndex -or $row.treePrivateWorkingSetAfterIndex -le 0 -or
                    $row.treePrivateWorkingSetAfterIndex -gt $row.treeWorkingSetAfterIndex)) { throw "Invalid memory sample for $Count notes: $($row | ConvertTo-Json -Compress)" }
                if ($workload -ne '0' -and $Count -eq 10000) {
                    $script:unshared = [Math]::Max($script:unshared, [long]$row.treePrivateWorkingSetAfterIndex)
                }
                $series[$program].Add($row)
            }
        }
        foreach ($program in $executables) {
            $rows = $series[$program]
            $result = [ordered]@{}
            if ($CompareMemory) {
                $result.build = Split-Path (Split-Path (Split-Path $program)) -Leaf
                $result.sample = $rows[-1]
                if ($Rounds -gt 1) { $result.readyMs = $rows.readyMs }
            } else { $result.samples = $rows }
            if ($Rounds -gt 1) {
                $ms = $rows.readyMs | Sort-Object
                $result.medianMs = ($ms[9]+$ms[10])/2
                $result.p95Ms = $ms[18]
                if ($Visible) {
                    $ms = $rows.shownMs | Sort-Object
                    $result.shownMedianMs = ($ms[9]+$ms[10])/2
                    $result.shownP95Ms = $ms[18]
                }
            }
            $measurements.Add([PSCustomObject]$result)
        }
    }
    if ($CompareMemory) { Measure-Vault 0 1 }
    foreach ($n in 0..9999) {
        if ($n % 100 -eq 0) {
            $sub = [IO.Directory]::CreateDirectory((Join-Path $vault ('{0:D2}' -f [int]($n/100)))).FullName
        }
        [IO.File]::WriteAllText((Join-Path $sub ('{0:D5}.md' -f $n)), "# $n" + [Environment]::NewLine + $body)
        if ($CompareMemory -and $n -eq 0) { Measure-Vault 1 1 }
    }
    $indexed = @{op='index';root=$vault;stateDir=$state} | ConvertTo-Json -Compress | & $cli call | ConvertFrom-Json
    if ($indexed.data.count -ne 10000) {throw "Fixture index failed"}
    Measure-Vault 10000 20
    if ($CompareMemory) { ConvertTo-Json -InputObject $measurements -Depth 4 }
    else { $measurements[0] | ConvertTo-Json -Depth 4 }
    # The memory criterion of docs/clients.md: with 10,000 notes indexed, the pages of the app and
    # of its child processes that no other process can share stay within 100 MB.
    if ($unshared -gt 100e6) {
        throw ('The app keeps {0:F1} MB that no other process can share. The limit is 100 MB.' -f ($unshared / 1e6))
    }
}
finally {
    $resolved = (Resolve-Path -LiteralPath $fixture.FullName).Path
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($resolved.StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -and
        $resolved -eq $fixture.FullName -and $fixture.Name.StartsWith("sanukite-perf-")) {
        Remove-Item -LiteralPath $resolved -Force -Recurse
    }
}
