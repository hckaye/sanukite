# Take pictures of the Windows client on the screen of this PC. The keys go to whatever is in front
# and the settings of the app are replaced, so this runs on a disposable runner only.
param([Parameter(Mandatory)][string]$Desktop, [Parameter(Mandatory)][string]$Out,
    [string[]]$Looks = @('first-launch', 'ja-light', 'ja-dark', 'en-light'))
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Requires a disposable GitHub-hosted runner' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Sanukite -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr window);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool MoveWindow(System.IntPtr window, int x, int y, int width, int height, bool repaint);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@
[Sanukite.Win]::SetProcessDPIAware() | Out-Null
try { Set-DisplayResolution -Width 1600 -Height 1000 -Force } catch { Write-Host "The screen keeps its size: $_" }
$exe = Join-Path (Resolve-Path -LiteralPath $Desktop).Path 'Sanukite.Desktop.exe'
$target = [IO.Directory]::CreateDirectory($Out).FullName
$settings = Join-Path $env:LOCALAPPDATA 'Sanukite/Desktop'
$words = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../../crates/core/locales/windows.json') | ConvertFrom-Json -AsHashtable
$script:process = $null
function Send-Key([string]$Keys, [int]$Wait = 700) {
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds $Wait
}
function Send-Text([string]$Text) {
    Set-Clipboard -Value $Text
    Send-Key '^v' 900
}
# Say why the app is gone. Windows writes the module and the code of a crash to its event log.
function Assert-Running([string]$Step) {
    if (!$script:process.HasExited) { return }
    Start-Sleep -Seconds 3
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $script:started } -ErrorAction Ignore |
        Where-Object ProviderName -In 'Application Error', '.NET Runtime', 'Windows Error Reporting' |
        ForEach-Object { Write-Host "$($_.ProviderName): $($_.Message)" }
    throw "$script:look ended with $($script:process.ExitCode) before $Step"
}
function Save-Picture([string]$Name) {
    Assert-Running $Name
    Start-Sleep -Milliseconds 500
    $script:number++
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $width = [Math]::Min(1240, $area.Width); $height = [Math]::Min(860, $area.Height)
    $image = [System.Drawing.Bitmap]::new($width, $height)
    $canvas = [System.Drawing.Graphics]::FromImage($image)
    $canvas.CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save((Join-Path $target ('windows-{0}-{1:00}-{2}.png' -f $script:look, $script:number, $Name)))
    $canvas.Dispose(); $image.Dispose()
}
function Stop-Client {
    if ($script:process -and !$script:process.HasExited) { $script:process.Kill(); $script:process.WaitForExit() }
}
function Start-Client([string]$Look, [string]$Language, [int]$Theme) {
    Stop-Client
    $script:look = $Look; $script:number = 0; $script:language = $Language
    if (Test-Path -LiteralPath $settings) { Remove-Item -LiteralPath $settings -Recurse -Force }
    [IO.Directory]::CreateDirectory($settings) | Out-Null
    $saved = @{ Theme = $Theme; Language = $Language }
    if ($Look -ne 'first-launch') {
        $vault = Join-Path $env:RUNNER_TEMP "screens-$Look/研究ノート"
        bash (Join-Path $PSScriptRoot 'vault.sh').Replace('\', '/') $vault.Replace('\', '/')
        if ($LASTEXITCODE -ne 0) { throw 'The Vault was not made' }
        $note = 'プロジェクト/海辺のフィールドワーク.md'
        $saved.Vaults = @(@{ Root = $vault; Active = $note; Tabs = @('観察日誌.md', $note) })
    }
    $saved | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $settings 'session.json') -Encoding utf8NoBOM
    $script:started = Get-Date
    # Only the app is to be in the pictures, and not the window of the runner behind it.
    try { (New-Object -ComObject Shell.Application).MinimizeAll() } catch { }
    $script:process = Start-Process -FilePath $exe -PassThru
    $limit = [DateTime]::UtcNow.AddSeconds(60)
    while (!$script:process.MainWindowHandle -or $script:process.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($script:process.HasExited -or [DateTime]::UtcNow -gt $limit) { throw "$Look has no window" }
        Start-Sleep -Milliseconds 300
        $script:process.Refresh()
    }
    Start-Sleep -Seconds 4
    $room = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    Set-Size ([Math]::Min(1220, $room.Width)) ([Math]::Min(840, $room.Height))
}
function Set-Size([int]$Width, [int]$Height) {
    [Sanukite.Win]::MoveWindow($script:process.MainWindowHandle, 0, 0, $Width, $Height, $true) | Out-Null
    [Sanukite.Win]::SetForegroundWindow($script:process.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 900
}
# Run a command of the palette by its name in the language of the app.
function Invoke-Named([string]$Command, [string]$Name) {
    $text = $Command
    if ($script:language -eq 'ja' -and $words.ContainsKey($Command)) { $text = $words[$Command] }
    Send-Key '^p' 900
    Send-Text ($text -split '  ')[0]
    Send-Key '{ENTER}' 1500
    Save-Picture $Name
    Send-Key '{ESC}' 600
}
$failures = @()
function Show-Look([string]$look) {
    if ($look -eq 'first-launch') {
        Start-Client $look 'ja' 1
        Save-Picture 'first'
        return
    }
    $language, $theme = $look -split '-'
    Start-Client $look $language $(if ($theme -eq 'dark') { 2 } else { 1 })
    Save-Picture 'live'
    Send-Key '^{END}'; Save-Picture 'live-end'
    Send-Key '^e'; Save-Picture 'read'
    Send-Key '^e'
    Send-Key '^+e'; Save-Picture 'split'
    Invoke-Named 'Live preview' 'live-again'
    Send-Key '^{HOME}'
    Send-Key '^+f'; Send-Text '海'; Save-Picture 'search'
    Send-Key '{ESC}'
    Send-Key '^o' 1000; Save-Picture 'open-note'
    Send-Key '{ESC}'
    Send-Key '^f'; Send-Text '浜'; Save-Picture 'find'
    Send-Key '{ESC}'
    Send-Key '^h'; Save-Picture 'replace'
    Send-Key '{ESC}'
    Send-Key '^p' 1000; Save-Picture 'commands'
    Send-Key '{ESC}'
    Send-Key '^{,}' 1500; Save-Picture 'settings'
    Send-Key '{ESC}'
    [Sanukite.Win]::SetForegroundWindow($script:process.MainWindowHandle) | Out-Null
    foreach ($command in 'Graph    Ctrl+G', 'Tags', 'Bookmarks', 'Properties', 'Sync and conflicts',
        'Drafts and history', 'Restore deleted notes', 'Suggested changes', 'Plugins', 'AI settings') {
        Invoke-Named $command ((($command -split '  ')[0]).ToLowerInvariant().Replace(' ', '-'))
    }
    Send-Key '^n' 1200; Save-Picture 'new-note'
    Send-Text '[['; Save-Picture 'link-suggestions'
    Send-Key '{ESC}'
    Assert-Running 'the window gets narrow'
    Set-Size 640 700; Save-Picture 'narrow'
    Send-Key '{F11}'; Save-Picture 'focus'
}
# One look that ends early does not cost the pictures of the others.
foreach ($look in $Looks) {
    try { Show-Look $look }
    catch { $failures += "$_"; Write-Host "$_" }
    finally { Stop-Client }
}
Get-ChildItem -LiteralPath $target -Name
if ($failures) { throw ($failures -join "`n") }
