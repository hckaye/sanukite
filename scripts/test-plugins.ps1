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
# The most memory the worker held while it ran one command. The worker is started here as
# the CLI starts it in the sandbox: the same program, source, command and selection.
function Measure-WorkerMemory([string]$Source, [string]$Command, [string]$Selection) {
    $worker = Join-Path (Split-Path -Parent $Cli) ("sanukite-plugin" + ($IsWindows ? ".exe" : ""))
    $request = ConvertTo-Json @($Source, $Command, $Selection) -Compress
    $megabyte = 1024 * 1024
    if ($IsWindows) {
        Add-Type -Namespace Sanukite -Name Memory -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct Counters {
    public uint Size;
    public uint PageFaultCount;
    public UIntPtr PeakWorkingSetSize;
    public UIntPtr WorkingSetSize;
    public UIntPtr QuotaPeakPagedPoolUsage;
    public UIntPtr QuotaPagedPoolUsage;
    public UIntPtr QuotaPeakNonPagedPoolUsage;
    public UIntPtr QuotaNonPagedPoolUsage;
    public UIntPtr PagefileUsage;
    public UIntPtr PeakPagefileUsage;
}
[DllImport("psapi.dll", SetLastError = true)]
public static extern bool GetProcessMemoryInfo(IntPtr process, out Counters counters, uint size);
'@
        $info = [Diagnostics.ProcessStartInfo]::new($worker)
        $info.UseShellExecute = $false
        $info.RedirectStandardInput = $true
        $info.RedirectStandardOutput = $true
        $info.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
        $process = [Diagnostics.Process]::Start($info)
        # The handle stays open after the worker ends, and its counters stay readable.
        $handle = $process.Handle
        $process.StandardInput.Write($request)
        $process.StandardInput.Close()
        $null = $process.StandardOutput.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "The worker failed when started for the measurement" }
        $counters = [Sanukite.Memory+Counters]::new()
        $size = [Runtime.InteropServices.Marshal]::SizeOf($counters)
        if (![Sanukite.Memory]::GetProcessMemoryInfo($handle, [ref]$counters, $size)) {
            throw "The memory of the worker cannot be read"
        }
        return "{0:F1} MiB of working set and {1:F1} MiB of private memory" -f
            ($counters.PeakWorkingSetSize.ToUInt64() / $megabyte), ($counters.PeakPagefileUsage.ToUInt64() / $megabyte)
    }
    $file = Join-Path $fixture.FullName "worker-input.json"
    [IO.File]::WriteAllText($file, $request)
    $code = @'
import resource, subprocess, sys
done = subprocess.run([sys.argv[1]], stdin=open(sys.argv[2], "rb"), stdout=subprocess.DEVNULL)
print(done.returncode, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
'@
    $reply = (& python3 -c $code $worker $file) -split " "
    if ($LASTEXITCODE -ne 0 -or $reply[0] -ne "0") { throw "The worker failed when started for the measurement" }
    # Linux counts kilobytes and macOS counts bytes.
    $bytes = [long]$reply[1] * ($IsMacOS ? 1 : 1024)
    return "{0:F1} MiB of resident memory" -f ($bytes / $megabyte)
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
        $source = [IO.File]::ReadAllText((Join-Path $directory "main.js"))
        $peak = Measure-WorkerMemory $source $plugin.commands[0].id $text.Substring($prefix.Length)
        Write-Host ("Sanukite {0} worker held at most {1}" -f $example,$peak)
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
