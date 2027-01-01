# Type and paste into the Windows client with real keys, and check that it still runs and has saved
# the text. The smoke test hides its window and gets no keys, so it cannot see what a key press does.
# The keys go to whatever is in front and the settings of the app are replaced, so this runs on a
# disposable runner only.
param([Parameter(Mandatory)][string]$Desktop)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Requires a disposable GitHub-hosted runner' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Sanukite -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr window);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] public static extern int GetWindowText(System.IntPtr window, System.Text.StringBuilder text, int length);
'@
$exe = Join-Path (Resolve-Path -LiteralPath $Desktop).Path 'Sanukite.Desktop.exe'
$fixture = [IO.Directory]::CreateTempSubdirectory('sanukite-keys-').FullName
$vault = [IO.Directory]::CreateDirectory((Join-Path $fixture 'ノート')).FullName
[IO.File]::WriteAllText((Join-Path $vault '最初.md'), "# 最初`n`n本文`n")
[IO.File]::WriteAllText((Join-Path $vault '海辺の調査.md'), "# 海辺の調査`n")
$settings = [IO.Directory]::CreateDirectory((Join-Path $env:LOCALAPPDATA 'Sanukite/Desktop')).FullName
@{ Language = 'ja'; Vaults = @(@{ Root = $vault; Active = '最初.md'; Tabs = @('最初.md') }) } | ConvertTo-Json -Depth 6 |
    Set-Content -LiteralPath (Join-Path $settings 'session.json') -Encoding utf8NoBOM

function Assert-Running([string]$Step) {
    if (!$app.HasExited) { return }
    Start-Sleep -Seconds 3
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $started } -ErrorAction Ignore |
        Where-Object ProviderName -In 'Application Error', '.NET Runtime', 'Windows Error Reporting' |
        ForEach-Object { Write-Host "$($_.ProviderName): $($_.Message)" }
    throw ('The app ended with {0:X8}: {1}' -f $app.ExitCode, $Step)
}
function Send-Key([string]$Keys, [int]$Wait = 300) {
    Assert-Running "before $Keys"
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds $Wait
}
function Send-Text([string]$Text) {
    Set-Clipboard -Value $Text
    Send-Key '^v' 600
}
function Save-Picture([string]$Name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
    $canvas = [System.Drawing.Graphics]::FromImage($image)
    $canvas.CopyFromScreen(0, 0, 0, 0, $image.Size)
    $folder = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot '../.tools/keys')).FullName
    $image.Save((Join-Path $folder "$Name.png"))
    $canvas.Dispose(); $image.Dispose()
}
# The words have to reach a note of the Vault.
function Assert-Saved([string]$Text, [string]$Step) {
    $limit = [DateTime]::UtcNow.AddSeconds(15)
    while ($true) {
        Assert-Running $Step
        $notes = Get-ChildItem -LiteralPath $vault -Recurse -Filter *.md |
            ForEach-Object { [IO.File]::ReadAllText($_.FullName).Replace("`r`n", "`n") }
        if ($notes | Where-Object { $_.Contains($Text) }) { Write-Host "ok: $Step"; return }
        if ([DateTime]::UtcNow -gt $limit) {
            Save-Picture 'failed'
            Write-Host ($notes -join "`n---`n")
            throw "Not saved: $Step"
        }
        Start-Sleep -Milliseconds 200
    }
}
$started = Get-Date
$app = Start-Process -FilePath $exe -PassThru
try {
    $limit = [DateTime]::UtcNow.AddSeconds(60)
    while (!$app.MainWindowHandle -or $app.MainWindowHandle -eq [IntPtr]::Zero) {
        if ([DateTime]::UtcNow -gt $limit) { throw 'The app has no window' }
        Assert-Running 'the start'
        Start-Sleep -Milliseconds 200
        $app.Refresh()
    }
    Start-Sleep -Seconds 3
    [Sanukite.Win]::SetForegroundWindow($app.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 500

    Send-Key '^{END}'
    Send-Text "貼った行`r`n次の行"
    Assert-Saved "本文`n貼った行`n次の行" 'paste two lines at the end of a note'
    Send-Key '^z'
    Send-Text '貼り直し'
    Assert-Saved "本文`n貼り直し" 'undo a paste and paste again'

    Send-Key '{ENTER}'
    Send-Text '- 牛乳'
    Send-Key '{ENTER}'
    Send-Text '卵'
    Assert-Saved "- 牛乳`n- 卵" 'Enter goes on with a list'
    Send-Key '^%2'
    Assert-Saved "- 牛乳`n## 卵" 'Ctrl+Alt+2 makes a heading'
    # RichEdit has uses of its own for these keys, which put an accent on the next letter.
    Send-Key '^%0'
    Send-Key '^+7'
    Assert-Saved "- 牛乳`n1. 卵" 'Ctrl+Shift+7 makes a numbered list'
    Send-Key '^{,}' 1500
    $title = [System.Text.StringBuilder]::new(200)
    [Sanukite.Win]::GetWindowText([Sanukite.Win]::GetForegroundWindow(), $title, 200) | Out-Null
    if ("$title" -notlike '設定*') { Save-Picture 'failed'; throw "Ctrl+, from the text shows: $title" }
    Write-Host 'ok: Ctrl+, opens the settings from the text'
    Send-Key '{ESC}' 800
    [Sanukite.Win]::SetForegroundWindow($app.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 500

    Send-Key '^n' 1200
    Send-Text "新しいノート`r`n"
    Send-Text '[['
    Start-Sleep -Seconds 3
    Assert-Running 'paste [[ into a new note'
    Send-Key '{ESC}'
    Send-Key '{BACKSPACE}{BACKSPACE}'
    foreach ($bracket in 1..2) { Send-Key '{[}' 120 }
    Start-Sleep -Seconds 2
    Save-Picture 'link-suggestions'
    Send-Key '{DOWN}{ENTER}' 500
    $limit = [DateTime]::UtcNow.AddSeconds(15)
    do {
        Assert-Running 'pick a link suggestion'
        Start-Sleep -Milliseconds 300
        $notes = Get-ChildItem -LiteralPath $vault -Recurse -Filter *.md | ForEach-Object { [IO.File]::ReadAllText($_.FullName).Replace("`r`n", "`n") }
        $picked = $notes | Where-Object { $_ -match "新しいノート\n\[\[[^\[\]\n]+\]\]" }
    } until ($picked -or [DateTime]::UtcNow -gt $limit)
    if (!$picked) { Save-Picture 'failed'; Write-Host ($notes -join "`n---`n"); throw 'The picked suggestion was not saved' }
    Write-Host 'ok: type [[ in a new note and pick a suggestion'
    Start-Sleep -Seconds 2
    Assert-Running 'the end'
}
finally {
    if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
}
