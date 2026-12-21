param([string]$Desktop = (Join-Path $PSScriptRoot 'bin\Release\net10.0-windows10.0.26100.0\win-x64'), [switch]$Preview)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Desktop 'Sanukite.Desktop.exe'
$variables = @{
    SANUKITE_SMOKE_PREVIEW = $(if ($Preview) { '1' } else { '0' })
    SANUKITE_SMOKE_SERVER = $(if (Test-Path -LiteralPath (Join-Path $Desktop '../sanukite-server.exe')) { '1' } else { '0' })
}
# The hand-written HTML app of docs/vault-apps.md runs in the real web view when the repository is present.
$example = Join-Path $PSScriptRoot '../../docs/examples/読書'
if (Test-Path -LiteralPath $example) { $variables.SANUKITE_SMOKE_EXAMPLE = (Resolve-Path -LiteralPath $example).Path }
# The command an agent reaches the Vault through: beside a published application, or the Rust build of the repository.
$cli = (Join-Path $Desktop '../sanukite.exe'), (Join-Path $PSScriptRoot '../../target/release/sanukite.exe') |
    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if ($cli) { $variables.SANUKITE_SMOKE_CLI = (Resolve-Path -LiteralPath $cli).Path }
# Fixture commands stand in for the AI CLIs, so the AI pane answers without a prompt leaving the machine.
$agents = $null
$fixture = Join-Path $PSScriptRoot '../../scripts/fixture_agent.rs'
if ((Test-Path -LiteralPath $fixture) -and (Get-Command rustc -ErrorAction SilentlyContinue)) {
    $agents = [IO.Directory]::CreateTempSubdirectory('sanukite-smoke-agents-').FullName
    rustc --edition 2024 -Ctarget-feature=+crt-static $fixture -o (Join-Path $agents 'codex.exe')
    if ($LASTEXITCODE -ne 0) { throw 'CLI fixture build failed' }
    foreach ($file in 'claude.exe','gemini.exe') { Copy-Item -LiteralPath (Join-Path $agents 'codex.exe') -Destination (Join-Path $agents $file) }
    $variables.SANUKITE_SMOKE_AGENTS = $agents
}
try {
    $process = Start-Process -FilePath $exe -ArgumentList '--smoke' -WindowStyle Hidden -PassThru -Environment $variables
    # The run includes real WebView2 pages. A slow machine needs more than the usual ten seconds.
    if (-not $process.WaitForExit(90000)) {
        $process.Kill()
        throw 'Smoke test timeout'
    }
}
finally {
    if ($agents -and (Split-Path -Leaf $agents).StartsWith('sanukite-smoke-agents-')) { Remove-Item -LiteralPath $agents -Recurse -Force }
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
