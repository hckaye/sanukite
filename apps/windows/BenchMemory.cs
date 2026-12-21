using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace Sanukite.Desktop;

// Invoked only by the diagnostic and smoke-test modes, after the startup sample.
internal static unsafe class BenchMemory
{
    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessEntry
    {
        public uint Size, Usage, Id;
        public nuint DefaultHeap;
        public uint ModuleId, Threads, ParentId;
        public int BasePriority;
        public uint Flags;
        public fixed char Image[260];
    }

    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    private static extern SafeFileHandle CreateToolhelp32Snapshot(uint flags, uint processId);
    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    private static extern int Process32FirstW(SafeFileHandle snapshot, ref ProcessEntry entry);
    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    private static extern int Process32NextW(SafeFileHandle snapshot, ref ProcessEntry entry);

    // PROCESS_MEMORY_COUNTERS_EX2. Windows fills the last two fields from the September 2023 updates
    // of Windows 10 22H2 and Windows 11 22H2 on, and rejects the size before them.
    [StructLayout(LayoutKind.Sequential)]
    private struct MemoryCounters
    {
        public uint Size, PageFaults;
        public nuint PeakWorkingSet, WorkingSet, PeakPagedPool, PagedPool, PeakNonPagedPool, NonPagedPool,
            Pagefile, PeakPagefile, PrivateUsage, PrivateWorkingSet;
        public ulong SharedCommit;
    }
    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    private static extern SafeProcessHandle OpenProcess(uint access, int inherit, uint id);
    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    private static extern int K32GetProcessMemoryInfo(SafeProcessHandle process, ref MemoryCounters counters, uint size);

    // The private working set: the pages in memory that no other process can share. The
    // criterion for memory counts these, because the shared pages of WinUI and of the graphics
    // driver depend on the PC and not on the app.
    private static long Unshared(int id)
    {
        const uint QueryLimitedInformation = 0x1000, ReadMemory = 0x0010;
        using var process = OpenProcess(QueryLimitedInformation | ReadMemory, 0, (uint)id);
        if (process.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
        var counters = new MemoryCounters { Size = (uint)sizeof(MemoryCounters) };
        if (K32GetProcessMemoryInfo(process, ref counters, counters.Size) == 0)
            throw new Win32Exception(Marshal.GetLastWin32Error());
        return (long)counters.PrivateWorkingSet;
    }

    internal static (int Count, long WorkingSet) Tree(Process root, List<string>? names = null) =>
        Tree(root, names, out _, false);

    // With measure, unshared is the private working set of the same processes.
    internal static (int Count, long WorkingSet) Tree(Process root, List<string>? names, out long unshared, bool measure = true)
    {
        const uint SnapshotProcesses = 2;
        const int NoMoreFiles = 18;
        using var snapshot = CreateToolhelp32Snapshot(SnapshotProcesses, 0);
        if (snapshot.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
        var entry = new ProcessEntry { Size = (uint)sizeof(ProcessEntry) };
        if (Process32FirstW(snapshot, ref entry) == 0) throw new Win32Exception(Marshal.GetLastWin32Error());
        var children = new Dictionary<int, List<int>>();
        do
        {
            int parent = (int)entry.ParentId;
            if (!children.TryGetValue(parent, out var ids)) children[parent] = ids = [];
            ids.Add((int)entry.Id);
        } while (Process32NextW(snapshot, ref entry) != 0);
        int error = Marshal.GetLastWin32Error();
        if (error != NoMoreFiles) throw new Win32Exception(error);

        // A Process object keeps the figures of its first read.
        root.Refresh();
        long total = root.WorkingSet64;
        unshared = measure ? Unshared(root.Id) : 0;
        int count = 1;
        var queue = new Queue<(int Id, DateTime Started)>();
        queue.Enqueue((root.Id, root.StartTime));
        while (queue.TryDequeue(out var parent))
        {
            if (!children.Remove(parent.Id, out var ids)) continue;
            foreach (int id in ids)
            {
                try
                {
                    using var child = Process.GetProcessById(id);
                    var started = child.StartTime;
                    if (started < parent.Started || id == root.Id) continue; // Reused parent PID.
                    total += child.WorkingSet64;
                    if (measure) unshared += Unshared(id);
                    count++;
                    names?.Add(child.ProcessName);
                    queue.Enqueue((id, started));
                }
                catch (ArgumentException) { } // Child exited after the snapshot.
                catch (InvalidOperationException) { }
            }
        }
        return (count, total);
    }
}
