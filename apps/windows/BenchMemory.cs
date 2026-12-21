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

    internal static (int Count, long WorkingSet) Tree(Process root)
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

        long total = root.WorkingSet64;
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
                    count++;
                    queue.Enqueue((id, started));
                }
                catch (ArgumentException) { } // Child exited after the snapshot.
                catch (InvalidOperationException) { }
            }
        }
        return (count, total);
    }
}
