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
# The most memory the worker held while it ran one command. The worker is started here
# outside the sandbox, with the source, command and selection that the CLI gives it.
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
import os, resource, subprocess, sys, time

worker, request = sys.argv[1], sys.argv[2]
subprocess.run(["/usr/bin/true"])
idle = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
if sys.platform != "linux":
    done = subprocess.run([worker], stdin=open(request, "rb"), stdout=subprocess.DEVNULL)
    after = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    print(done.returncode, after, idle, after)
    sys.exit(0)
# The worker stops at the write of its answer, into a pipe that is already full. The most
# memory it held is then read from the kernel, and the pipe is emptied to let it end.
reader, writer = os.pipe()
os.set_blocking(writer, False)
for size in (4096, 1):
    try:
        while True:
            os.write(writer, b"\0" * size)
    except BlockingIOError:
        pass
os.set_blocking(writer, True)
child = subprocess.Popen([worker], stdin=open(request, "rb"), stdout=writer)
os.close(writer)
peak = 0
limit = time.monotonic() + 10
while time.monotonic() < limit:
    time.sleep(0.05)
    try:
        with open("/proc/%d/stat" % child.pid) as stat:
            state = stat.read().rsplit(")", 1)[1].split()[0]
        with open("/proc/%d/status" % child.pid) as status:
            held = [line.split()[1] for line in status if line.startswith("VmHWM:")]
    except OSError:
        break
    if state == "Z":
        break
    if state == "S" and held:
        if int(held[0]) == peak:
            break
        peak = int(held[0])
while os.read(reader, 65536):
    pass
code = child.wait()
print(code, peak * 1024, idle * 1024, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss * 1024)
'@
    $reply = (& python3 -c $code $worker $file) -split " "
    if ($LASTEXITCODE -ne 0 -or $reply[0] -ne "0") { throw "The worker failed when started for the measurement" }
    if ([long]$reply[1] -le 0) { throw "The memory of the worker cannot be read" }
    if ($reply.Count -gt 2) {
        Write-Host ("As its parent counts it: a program that does nothing {0:F1} MiB, then the worker {1:F1} MiB" -f
            ([long]$reply[2] / $megabyte), ([long]$reply[3] / $megabyte))
    }
    return "{0:F1} MiB of resident memory" -f ([long]$reply[1] / $megabyte)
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
