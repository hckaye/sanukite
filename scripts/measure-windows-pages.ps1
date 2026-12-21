# Counts the working set pages of the desktop app by what they hold, to see where its memory goes.
# Run with PowerShell 7.4+ on a published build: ./scripts/measure-windows-pages.ps1 -Notes 1
# -Floor counts, in place of the app, a WinUI 3 program that shows nothing of its own
# (scripts/windows-floor): what the framework and the graphics driver hold on this machine.
# -Visible keeps the window on the screen, where it draws frames. It does not take the keyboard.
param(
    [string]$Desktop = "$PSScriptRoot/../dist/windows-x64/desktop",
    [ValidateRange(0, 10000)][int]$Notes = 1,
    [int]$Top = 20,
    [switch]$Floor,
    [switch]$Visible
)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

public static class WorkingSetPages
{
    [StructLayout(LayoutKind.Sequential)]
    struct Region
    {
        public IntPtr BaseAddress; public IntPtr AllocationBase; public uint AllocationProtect; public ushort PartitionId;
        public IntPtr RegionSize; public uint State; public uint Protect; public uint Type;
    }
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenProcess(uint access, bool inherit, int id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)] static extern UIntPtr VirtualQueryEx(IntPtr process, IntPtr address, out Region region, UIntPtr length);
    [DllImport("psapi.dll", SetLastError = true)] static extern bool QueryWorkingSet(IntPtr process, IntPtr buffer, uint size);
    [DllImport("psapi.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern uint GetMappedFileNameW(IntPtr process, IntPtr address, StringBuilder name, uint size);
    [DllImport("ntdll.dll")] static extern int NtSuspendProcess(IntPtr process);
    [DllImport("ntdll.dll")] static extern int NtResumeProcess(IntPtr process);

    static string File(IntPtr process, IntPtr address)
    {
        var text = new StringBuilder(1024);
        if (GetMappedFileNameW(process, address, text, 1024) == 0) return "(no file)";
        string path = text.ToString().ToLowerInvariant();
        string place = path.Contains("\\driverstore\\") ? "[driver] " : path.Contains("\\windows\\") ? "[windows] " : "[app folder] ";
        return place + path.Substring(path.LastIndexOf('\\') + 1);
    }

    // The process stands still while its pages are counted, then runs on.
    public static string Count(int id, int top)
    {
        const uint QueryInformation = 0x0400, ReadMemory = 0x0010, SuspendResume = 0x0800;
        const uint Commit = 0x1000, Image = 0x1000000, Mapped = 0x40000;
        IntPtr process = OpenProcess(QueryInformation | ReadMemory | SuspendResume, false, id);
        if (process == IntPtr.Zero) throw new InvalidOperationException("OpenProcess failed: " + Marshal.GetLastWin32Error());
        NtSuspendProcess(process);
        IntPtr buffer = IntPtr.Zero;
        try
        {
            var starts = new List<long>(); var ends = new List<long>(); var labels = new List<string>();
            long address = 0;
            Region region;
            while (VirtualQueryEx(process, (IntPtr)address, out region, (UIntPtr)(uint)Marshal.SizeOf<Region>()) != UIntPtr.Zero)
            {
                long start = (long)region.BaseAddress, size = (long)region.RegionSize;
                if (region.State == Commit)
                {
                    starts.Add(start);
                    ends.Add(start + size);
                    labels.Add(region.Type == Image ? "image " + File(process, region.AllocationBase)
                        : region.Type == Mapped ? "mapped " + File(process, region.BaseAddress) : "private");
                }
                address = start + size;
                if (address <= start) break;
            }
            const int Capacity = 1 << 20;
            uint bytes = 8 + 8 * (uint)Capacity;
            buffer = Marshal.AllocHGlobal((int)bytes);
            if (!QueryWorkingSet(process, buffer, bytes)) throw new InvalidOperationException("QueryWorkingSet failed: " + Marshal.GetLastWin32Error());
            long count = Marshal.ReadInt64(buffer);
            var totals = new Dictionary<string, long[]>();
            long outside = 0;
            for (long i = 0; i < count; i++)
            {
                // PSAPI_WORKING_SET_BLOCK: bit 8 says the page can be shared, bits 12 and up are the page number.
                ulong entry = (ulong)Marshal.ReadInt64(buffer, (int)(8 + 8 * i));
                bool shareable = ((entry >> 8) & 1) != 0;
                long page = (long)(entry & ~0xFFFUL);
                int low = 0, high = starts.Count - 1, found = -1;
                while (low <= high)
                {
                    int middle = (low + high) / 2;
                    if (page < starts[middle]) high = middle - 1;
                    else if (page >= ends[middle]) low = middle + 1;
                    else { found = middle; break; }
                }
                if (found < 0) { outside++; continue; }
                long[] row;
                if (!totals.TryGetValue(labels[found], out row)) totals[labels[found]] = row = new long[2];
                row[0]++;
                if (shareable) row[1]++;
            }
            const double MB = 4096 / 1e6;
            var text = new StringBuilder();
            long all = totals.Values.Sum(r => r[0]), shared = totals.Values.Sum(r => r[1]);
            text.AppendLine(string.Format("working set {0:F1} MB: {1:F1} MB shareable, {2:F1} MB not shared, {3} pages outside committed regions",
                count * MB, shared * MB, (all - shared) * MB, outside));
            foreach (string kind in new[] { "image", "mapped", "private" })
            {
                var rows = totals.Where(p => p.Key.StartsWith(kind)).ToList();
                text.AppendLine(string.Format("{0,-20} {1,7:F1} MB  ({2,6:F1} not shared)", kind, rows.Sum(p => p.Value[0]) * MB,
                    rows.Sum(p => p.Value[0] - p.Value[1]) * MB));
            }
            foreach (string place in new[] { "[driver]", "[windows]", "[app folder]" })
            {
                var rows = totals.Where(p => p.Key.StartsWith("image " + place)).ToList();
                text.AppendLine(string.Format("image {0,-14} {1,7:F1} MB  in {2} files", place, rows.Sum(p => p.Value[0]) * MB, rows.Count));
            }
            foreach (var pair in totals.OrderByDescending(p => p.Value[0]).Take(top))
                text.AppendLine(string.Format("{0,7:F1} MB  ({1,6:F1} not shared)  {2}", pair.Value[0] * MB, (pair.Value[0] - pair.Value[1]) * MB, pair.Key));
            return text.ToString();
        }
        finally
        {
            if (buffer != IntPtr.Zero) Marshal.FreeHGlobal(buffer);
            NtResumeProcess(process);
            CloseHandle(process);
        }
    }
}
'@
$shown = @{ WindowStyle = $(if ($Visible) { 'Normal' } else { 'Hidden' }) }
$environment = if ($Visible) { @{ SANUKITE_MEASURE_VISIBLE = '1' } } else { @{} }
# Waits until the working set has stopped growing for 150 ms.
function Wait-WorkingSet([Diagnostics.Process]$Process) {
    $last = 0L
    $still = 0
    while ($still -lt 3 -and -not $Process.HasExited) {
        Start-Sleep -Milliseconds 50
        $Process.Refresh()
        $now = $Process.WorkingSet64
        $still = if ($now -gt 0 -and [Math]::Abs($now - $last) -lt 262144) { $still + 1 } else { 0 }
        $last = $now
    }
}
if ($Floor) {
    # Built with the options of scripts/publish-windows.ps1. Nothing is written beside the sources.
    $work = [IO.Directory]::CreateDirectory("$PSScriptRoot/../.tools/windows-floor").FullName
    $log = dotnet publish "$PSScriptRoot/windows-floor" -c Release -r win-x64 --self-contained true -p:WindowsAppSDKSelfContained=true `
        -p:PublishAot=true -p:OptimizationPreference=Speed --artifacts-path "$work/artifacts" -o "$work/out" 2>&1
    if ($LASTEXITCODE -ne 0) { $log | Write-Host; throw 'The floor program did not build' }
    foreach ($mode in 'bare', 'editor') {
        $child = Start-Process -FilePath "$work/out/Floor.exe" -ArgumentList $mode -PassThru -Environment $environment @shown
        try {
            # The program does nothing after its first frame. Three seconds cover its start.
            Start-Sleep -Seconds 3
            Wait-WorkingSet $child
            if ($child.HasExited) { throw 'The floor program exited before its pages were counted' }
            "floor: $mode"
            [WorkingSetPages]::Count($child.Id, $Top)
        }
        finally { if (-not $child.HasExited) { $child.Kill() } }
    }
    return
}
$exe = (Resolve-Path (Join-Path $Desktop 'Sanukite.Desktop.exe')).Path
$cli = (Resolve-Path (Join-Path $Desktop '../sanukite.exe')).Path
$fixture = [IO.Directory]::CreateTempSubdirectory('sanukite-pages-')
$vault = $fixture.CreateSubdirectory('vault').FullName
$body = "会議の決定事項、次回の予定、設計と試作の作業記録。日本語の検索と編集を試す。🌸"
$body = ($body + [Environment]::NewLine) * [Math]::Ceiling(10240 / [Text.Encoding]::UTF8.GetByteCount($body))
try {
    [IO.File]::WriteAllText((Join-Path $vault '.sanukite-bench'), 'test')
    for ($n = 0; $n -lt $Notes; $n++) {
        if ($n % 100 -eq 0) { $sub = [IO.Directory]::CreateDirectory((Join-Path $vault ('{0:D2}' -f [int]($n / 100)))).FullName }
        [IO.File]::WriteAllText((Join-Path $sub ('{0:D5}.md' -f $n)), "# $n" + [Environment]::NewLine + $body)
    }
    if ($Notes -gt 0) {
        $indexed = @{ op = 'index'; root = $vault; stateDir = (Join-Path $fixture.FullName 'state') } | ConvertTo-Json -Compress | & $cli call | ConvertFrom-Json
        if ($indexed.data.count -ne $Notes) { throw 'Fixture index failed' }
    }
    # The same start as measure-windows.ps1. The app refreshes its index, waits 500 ms and reports.
    # It then stays while this file exists, and its pages are counted in that state.
    $hold = Join-Path $fixture.FullName 'hold'
    [IO.File]::WriteAllText($hold, '')
    $child = Start-Process -FilePath $exe -ArgumentList @('--smoke', '--startup', ('"{0}"' -f $vault)) -PassThru @shown `
        -Environment ($environment + @{ SANUKITE_MEASURE_WORKLOAD = 'memory'; SANUKITE_MEASURE_HOLD = $hold })
    try {
        $result = Join-Path ([IO.Path]::GetTempPath()) "sanukite-ready-$($child.Id).json"
        $waited = [Diagnostics.Stopwatch]::StartNew()
        while (-not $child.HasExited -and -not (Test-Path -LiteralPath $result)) {
            if ($waited.Elapsed.TotalSeconds -gt 120) { throw 'Readiness timeout' }
            Start-Sleep -Milliseconds 50
        }
        if ($child.HasExited) { throw 'The app exited before its pages were counted' }
        # The report is complete once it parses.
        $row = $null
        while ($null -eq $row) {
            try { $row = Get-Content -LiteralPath $result -Raw | ConvertFrom-Json } catch { Start-Sleep -Milliseconds 50 }
            if ($waited.Elapsed.TotalSeconds -gt 120) { throw 'Readiness timeout' }
        }
        if ($row.error) { throw $row.error }
        [WorkingSetPages]::Count($child.Id, $Top)
    }
    finally {
        Remove-Item -LiteralPath $hold -ErrorAction SilentlyContinue
        if (-not $child.WaitForExit(15000)) { $child.Kill() }
    }
    Remove-Item -LiteralPath $result
    'reported by the app: working set {0:F1} MB, {1:F1} MB of it not shared, private bytes {2:F1} MB, {3} notes, window {4} x {5} pixels at scale {6}' -f
        ($row.workingSetAfterIndex / 1e6), ($row.treePrivateWorkingSetAfterIndex / 1e6), ($row.privateBytesAfterIndex / 1e6),
        $row.noteCount, $row.windowWidth, $row.windowHeight, $row.scale
}
finally {
    $resolved = (Resolve-Path -LiteralPath $fixture.FullName).Path
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($resolved.StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -and
        $resolved -eq $fixture.FullName -and $fixture.Name.StartsWith('sanukite-pages-')) {
        Remove-Item -LiteralPath $resolved -Force -Recurse
    }
}
