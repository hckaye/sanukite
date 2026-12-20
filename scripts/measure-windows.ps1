param(
    [string[]]$Desktop = @("$PSScriptRoot/../dist/windows-x64/desktop"),
    [switch]$CompareMemory
)
$ErrorActionPreference = "Stop"
if (!$CompareMemory -and $Desktop.Count -ne 1) { throw 'Use -CompareMemory for multiple builds' }
[string[]]$executables = foreach ($dir in $Desktop) { (Resolve-Path (Join-Path $dir 'Sanukite.Desktop.exe')).Path }
$cli = (Resolve-Path "$PSScriptRoot/../dist/windows-x64/sanukite.exe").Path
function Measure-DesktopProcess([string]$Executable, [string]$Workload) {
    $envVars = @{ SANUKITE_MEASURE_WORKLOAD = $Workload }
    $child = Start-Process -FilePath $Executable -ArgumentList @('--smoke','--startup',('"{0}"' -f $vault)) -WindowStyle Hidden -PassThru -Environment $envVars
    if (-not $child.WaitForExit($(if ($Workload -ne "0") {120000} else {15000}))) { $child.Kill(); throw "Readiness timeout" }
    $result = Join-Path ([IO.Path]::GetTempPath()) "sanukite-ready-$($child.Id).json"
    $row = Get-Content -LiteralPath $result -Raw | ConvertFrom-Json
    if ($child.ExitCode -ne 0) {throw $row.error}
    Remove-Item -LiteralPath $result
    $row
}

$fixture = [IO.Directory]::CreateTempSubdirectory("sanukite-perf-")
$vault = $fixture.CreateSubdirectory('vault').FullName
$state = Join-Path $fixture.FullName 'state'
$body = "会議の決定事項、次回の予定、設計と試作の作業記録。日本語の検索と編集を試す。🌸"
$body = ($body+[Environment]::NewLine) * [Math]::Ceiling(10240/[Text.Encoding]::UTF8.GetByteCount($body))
try {
    [IO.File]::WriteAllText((Join-Path $vault '.sanukite-bench'), 'test')
    $measurements = [Collections.Generic.List[object]]::new()
    function Add-MemorySamples([int]$Count) {
        # MeasureWorkload records memory immediately after indexing and before
        # edits. Exercise the same long-note changes in both published builds.
        $sample = if ($Count -eq 10000) { '1' } else { 'memory' }
        foreach ($program in $executables) {
            $row = Measure-DesktopProcess $program $sample
            if ($row.noteCount -ne $Count) { throw "Expected $Count indexed notes" }
            $label = Split-Path (Split-Path (Split-Path $program)) -Leaf
            $measurements.Add([PSCustomObject]@{build=$label; sample=$row})
        }
    }
    if ($CompareMemory) { Add-MemorySamples 0 }
    foreach ($n in 0..9999) {
        if ($n % 100 -eq 0) {
            $sub = [IO.Directory]::CreateDirectory((Join-Path $vault ('{0:D2}' -f [int]($n/100)))).FullName
        }
        [IO.File]::WriteAllText((Join-Path $sub ('{0:D5}.md' -f $n)), "# $n" + [Environment]::NewLine + $body)
        if ($CompareMemory -and $n -eq 0) { Add-MemorySamples 1 }
    }
    $indexed = @{op='index';root=$vault;stateDir=$state} | ConvertTo-Json -Compress | & $cli call | ConvertFrom-Json
    if ($indexed.data.count -ne 10000) {throw "Fixture index failed"}
    if ($CompareMemory) {
        Add-MemorySamples 10000
        ConvertTo-Json -InputObject $measurements -Depth 4
        return
    }
    $rows = foreach ($i in 1..20) {
        Measure-DesktopProcess $executables[0] ([string][int]($i -eq 20))
    }
    $ms = $rows.readyMs | Sort-Object
    [PSCustomObject]@{samples=$rows; medianMs=($ms[9]+$ms[10])/2; p95Ms=$ms[18]} | ConvertTo-Json -Depth 4
}
finally {
    $resolved = (Resolve-Path -LiteralPath $fixture.FullName).Path
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($resolved.StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -and
        $resolved -eq $fixture.FullName -and $fixture.Name.StartsWith("sanukite-perf-")) {
        Remove-Item -LiteralPath $resolved -Force -Recurse
    }
}
