# Offline Windows smoke test. Only the three local fixture processes can be launched.
param([string]$Lib = "$PSScriptRoot/../target/release/sanukite.dll")
$ErrorActionPreference = 'Stop'
$libPath = (Resolve-Path -LiteralPath $Lib).Path.Replace('\','/')
$fixture = [IO.Directory]::CreateTempSubdirectory('sanukite-ai-')
$bin = $fixture.CreateSubdirectory("bin").FullName
$vault = $fixture.CreateSubdirectory("notes").FullName
$originalPath = $env:PATH
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SanukiteFixture {
[DllImport("$libPath")] public static extern IntPtr sanukite_call([MarshalAs(UnmanagedType.LPUTF8Str)] string request);
[DllImport("$libPath")] public static extern void sanukite_free(IntPtr result);
}
"@
function Invoke-SanukiteTestOperation($op,$data) {
  $data.root = $vault
  $data.stateDir = Join-Path $fixture.FullName 'state'
  $data.op = $op
  $ptr=[SanukiteFixture]::sanukite_call(($data|ConvertTo-Json -Compress))
  try { $response=[Runtime.InteropServices.Marshal]::PtrToStringUTF8($ptr)|ConvertFrom-Json }
  finally { [SanukiteFixture]::sanukite_free($ptr) }
  if (-not $response.ok) { throw $response.error }
  $response.data
}
try {
  $exe = Join-Path $bin 'codex.exe'
  rustc --edition 2024 -Ctarget-feature=+crt-static "$PSScriptRoot/fixture_agent.rs" -o $exe
  if ($LASTEXITCODE -ne 0) { throw 'CLI fixture build failed' }
  foreach ($file in 'claude.exe','gemini.exe') { Copy-Item -LiteralPath $exe -Destination (Join-Path $bin $file) }
  $env:PATH=$bin
  foreach ($agent in 'codex','claude','gemini') {
    $session = ''
    foreach($turn in 1..2) {
      $prompt = "依頼$turn"
      $task = Invoke-SanukiteTestOperation 'agentStart' @{ agent=$agent;prompt=$prompt;session=$session }
      try {
        foreach ($tick in 1..100) {
          Start-Sleep -Milliseconds 30
          $reply = Invoke-SanukiteTestOperation 'agentRead' @{id=$task.id}
          if ($reply.closed) {break}
        }
        if (-not $reply.success -or $reply.text -ne '確認済み' -or -not $reply.session) {throw "$agent offline smoke failed"}
        $session = $reply.session
      }
      finally { Invoke-SanukiteTestOperation 'agentStop' @{id=$task.id} }
    }
    Write-Output "$agent verified two local turns"
  }
}
finally {
  $env:PATH=$originalPath
  $resolved = (Resolve-Path -LiteralPath $fixture.FullName).Path
  $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
  if ($resolved.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -and $resolved -eq $fixture.FullName -and $fixture.Name.StartsWith('sanukite-ai-')) {
     Remove-Item -LiteralPath $resolved -Force -Recurse
  }
}
