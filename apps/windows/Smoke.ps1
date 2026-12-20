param([string]$Desktop = (Join-Path $PSScriptRoot 'bin\Release\net10.0-windows10.0.26100.0\win-x64'), [switch]$Preview)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Desktop 'Sanukite.Desktop.exe'
$variables = @{
    SANUKITE_SMOKE_PREVIEW = $(if ($Preview) { '1' } else { '0' })
    SANUKITE_SMOKE_SERVER = $(if (Test-Path -LiteralPath (Join-Path $Desktop '../sanukite-server.exe')) { '1' } else { '0' })
}
$process = Start-Process -FilePath $exe -ArgumentList '--smoke' -WindowStyle Hidden -PassThru -Environment $variables
if (-not $process.WaitForExit(30000)) {
    $process.Kill()
    throw 'Smoke test timeout'
}
$result = Join-Path ([IO.Path]::GetTempPath()) "sanukite-smoke-$($process.Id).txt"
if (Test-Path -LiteralPath $result) { Get-Content -LiteralPath $result }
if ($process.ExitCode -ne 0) { throw "Smoke failed ($($process.ExitCode))" }
if ($Preview) {
    $target = Join-Path $PSScriptRoot '../../.tools'
    [IO.Directory]::CreateDirectory($target) | Out-Null
    foreach ($mode in 'preview','reading','search') {
        $file = Join-Path ([IO.Path]::GetTempPath()) "sanukite-$mode-$($process.Id).png"
        Copy-Item -LiteralPath $file -Destination (Join-Path $target "windows-$mode.png")
    }
}
