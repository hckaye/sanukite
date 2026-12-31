param([Parameter(Mandatory)][string]$Desktop, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Requires a disposable GitHub-hosted runner' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Sanukite -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr window);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool MoveWindow(System.IntPtr window, int x, int y, int width, int height, bool repaint);
'@
try { Set-DisplayResolution -Width 1600 -Height 1000 -Force } catch { Write-Host "size: $_" }
$exe = Join-Path (Resolve-Path -LiteralPath $Desktop).Path 'Sanukite.Desktop.exe'
$target = [IO.Directory]::CreateDirectory($Out).FullName
$settings = Join-Path $env:LOCALAPPDATA 'Sanukite/Desktop'
$log = Join-Path ([IO.Path]::GetTempPath()) 'sanukite-crash.txt'
$dumps = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP 'dumps')).FullName
$key = 'HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\Sanukite.Desktop.exe'
New-Item -Path $key -Force | Out-Null
New-ItemProperty $key DumpFolder -Value $dumps -PropertyType ExpandString -Force | Out-Null
New-ItemProperty $key DumpType -Value 2 -PropertyType DWord -Force | Out-Null
New-ItemProperty $key DumpCount -Value 3 -PropertyType DWord -Force | Out-Null
$script:process = $null
function Key([string]$Keys, [int]$Wait = 700) { [System.Windows.Forms.SendKeys]::SendWait($Keys); Start-Sleep -Milliseconds $Wait }
function Paste([string]$Text) { Set-Clipboard -Value $Text; Key '^v' 100 }
function Shot([string]$Name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = [System.Drawing.Bitmap]::new([Math]::Min(1240, $area.Width), [Math]::Min(860, $area.Height))
    $canvas = [System.Drawing.Graphics]::FromImage($image)
    $canvas.CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save((Join-Path $target "$Name.png")); $canvas.Dispose(); $image.Dispose()
}
function Stop-Client { if ($script:process -and !$script:process.HasExited) { $script:process.Kill(); $script:process.WaitForExit() } }
function Start-Client([string]$Name, [bool]$Fresh) {
    Stop-Client
    $script:vault = Join-Path $env:RUNNER_TEMP "probe-$Name/研究ノート"
    if ($Fresh) {
        if (Test-Path -LiteralPath $settings) { Remove-Item -LiteralPath $settings -Recurse -Force }
        [IO.Directory]::CreateDirectory($settings) | Out-Null
        bash (Join-Path $PSScriptRoot 'screens/vault.sh').Replace('\', '/') $script:vault.Replace('\', '/')
        $note = 'プロジェクト/海辺のフィールドワーク.md'
        @{ Theme = 1; Language = 'ja'; Vaults = @(@{ Root = $script:vault; Active = $note; Tabs = @('観察日誌.md', $note) }) } |
            ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $settings 'session.json') -Encoding utf8NoBOM
    }
    $script:process = Start-Process -FilePath $exe -PassThru
    $limit = [DateTime]::UtcNow.AddSeconds(60)
    while (!$script:process.MainWindowHandle -or $script:process.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($script:process.HasExited -or [DateTime]::UtcNow -gt $limit) { throw "$Name has no window" }
        Start-Sleep -Milliseconds 300; $script:process.Refresh()
    }
    Start-Sleep -Seconds 4
    [Sanukite.Win]::MoveWindow($script:process.MainWindowHandle, 0, 0, 1220, 840, $true) | Out-Null
    [Sanukite.Win]::SetForegroundWindow($script:process.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 900
}
# Where the text of the note is now: notes, and the state with its drafts.
function Kept([string]$Word) {
    $found = foreach ($root in $script:vault, (Join-Path $env:LOCALAPPDATA 'Sanukite'), (Join-Path $env:APPDATA 'Sanukite')) {
        if (!(Test-Path -LiteralPath $root)) { continue }
        foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -File -Force) {
            $stream = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite,Delete')
            try { $copy = [IO.MemoryStream]::new(); $stream.CopyTo($copy) } finally { $stream.Dispose() }
            $text = [Text.Encoding]::UTF8.GetString($copy.ToArray())
            if ($text.Contains($Word)) { "$($file.FullName.Substring($root.Length)) (with [[: $($text.Contains($Word + ' [[')))" }
        }
    }
    if ($found) { $found -join '; ' } else { 'nowhere' }
}
function Try-It([string]$Name, [scriptblock]$Do, [int]$Watch = 8) {
    Write-Host "== $Name"
    try {
        Start-Client $Name $true
        $start = Get-Date
        & $Do
        $typed = Get-Date
        Start-Sleep -Milliseconds 400; Shot "$Name-1"
        while (((Get-Date) - $typed).TotalSeconds -lt $Watch -and !$script:process.HasExited) { Start-Sleep -Milliseconds 100 }
        if ($script:process.HasExited) {
            Write-Host ("$Name ENDED {0:X8} {1:N1} s after the last key" -f $script:process.ExitCode, ($script:process.ExitTime - $typed).TotalSeconds)
        } else { Write-Host "$Name runs"; Shot "$Name-2" }
        Write-Host "text: $(Kept 'しるし123')"
        if ($script:process.HasExited) { Start-Client $Name $false; Shot "$Name-again" }
    } catch { Write-Host "$Name $_" }
    finally { Stop-Client }
}
Try-It 'paste' { Key '^n' 1200; Paste '[['; Start-Sleep -Seconds 1 }
Try-It 'paste-after-text' { Key '^n' 1200; Paste "しるし123 [["; Start-Sleep -Seconds 1 }
Try-It 'paste-later' { Key '^n' 1200; Paste "しるし123 "; Start-Sleep -Seconds 4; Paste '[[' }
Try-It 'typed' { Key '^n' 1200; Key '{[}' 120; Key '{[}' 120 }
Try-It 'typed-old-note' { Key '^{END}' 500; Key '{ENTER}{[}' 120; Key '{[}' 120 }
Try-It 'pick' { Key '^n' 1200; Paste "しるし123 "; Key '{[}' 120; Key '{[}' 1500; Key '{DOWN}' 300; Key '{ENTER}' 300 }
Try-It 'no-list' { Key '^n' 1200; Paste "しるし123 本文"; Start-Sleep -Seconds 1 }
if (Test-Path $log) { Write-Host '--- unhandled'; Get-Content $log | Select-Object -First 120; Copy-Item $log $target }
Get-ChildItem $dumps
$cdb = 'C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe'
$dump = Get-ChildItem $dumps -Filter *.dmp | Select-Object -First 1
if ($dump -and (Test-Path $cdb)) {
    & $cdb -z $dump.FullName -y 'srv*C:\symbols*https://msdl.microsoft.com/download/symbols' -c '!analyze -v; .ecxr; k 60; ~0s; k 80; q' 2>&1 | Tee-Object (Join-Path $target 'cdb.txt') | Select-Object -Last 260
} else { Write-Host "cdb: $(Test-Path $cdb), dump: $dump" }
