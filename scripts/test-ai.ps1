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
      $options = Invoke-SanukiteTestOperation 'agentOptions' @{agent=$agent}
      $effort = if ($agent -eq 'gemini') { '' } else { 'high' }
      if ($options.models.Count -eq 0 -or ($effort -and $options.efforts -notcontains $effort) -or
          (!$effort -and $options.efforts.Count)) { throw "$agent options failed" }
      $task = Invoke-SanukiteTestOperation 'agentStart' @{
        agent=$agent;prompt=$prompt;session=$session;model="fixture-$turn";effort=$effort
      }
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
    Invoke-SanukiteTestOperation 'agentForget' @{session=$session}
    Write-Output "$agent verified model and effort on two local turns"

    # A request for an HTML app: the files of the answer wait for review and nothing is written.
    $task = Invoke-SanukiteTestOperation 'agentStart' @{ agent=$agent;prompt='依頼アプリ';session='';app=$true }
    try {
      foreach ($tick in 1..100) {
        Start-Sleep -Milliseconds 30
        $reply = Invoke-SanukiteTestOperation 'agentRead' @{id=$task.id}
        if ($reply.closed) {break}
      }
      if (-not $reply.success -or ($reply.files -join '|') -ne '生成/本棚/index.html|生成/本棚/main.js') {throw "$agent offered no files"}
      $offered = @(Invoke-SanukiteTestOperation 'agentPropose' @{id=$task.id;files=$true})
      $script = $offered | Where-Object path -eq '生成/本棚/main.js'
      if ($offered.Count -ne 2 -or @($offered | Where-Object { $_.source -ne $agent -or $_.version -ne '' }).Count -ne 0 -or
          $script.after -ne "const fence = '``````';`n" -or (Test-Path -LiteralPath (Join-Path $vault '生成/本棚/main.js'))) {throw "$agent file proposals failed"}
      foreach ($item in $offered) { Invoke-SanukiteTestOperation 'approve' @{id=$item.id} | Out-Null }
      $page = [IO.File]::ReadAllText((Join-Path $vault '生成/本棚/index.html'))
      if ($page -ne "<!doctype html>`n<h1>本棚 📚</h1>`n<script src=`"main.js`"></script>`n") {throw "$agent approved page differs"}
      # The same answer offers nothing more once its files are saved.
      $again = try { Invoke-SanukiteTestOperation 'agentPropose' @{id=$task.id;files=$true}; 'offered' } catch { "$_" }
      if ($again -notmatch '変更はありません') {throw "$agent offered saved files again"}
      foreach ($item in @(Invoke-SanukiteTestOperation 'appliedProposals' @{})) { Invoke-SanukiteTestOperation 'undo' @{id=$item.id} | Out-Null }
      if (Test-Path -LiteralPath (Join-Path $vault '生成/本棚/index.html')) {throw "$agent undo left a created file"}
    }
    finally { Invoke-SanukiteTestOperation 'agentStop' @{id=$task.id} }
    Write-Output "$agent offered app files for review"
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
