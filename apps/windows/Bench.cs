using System.Diagnostics;
using System.Text.Json.Nodes;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    internal const string FixturePath = "00/00000.md";
    // Diagnostic only. No OS keyboard events are measured. A hidden window draws no frame: only a
    // window kept on the screen reports when the frame with the accepted input was drawn.
    private async void MeasureReady(string folder)
    {
        var loaded = DateTime.UtcNow;
        var output = Path.Combine(Path.GetTempPath(), $"sanukite-ready-{Environment.ProcessId}.json");
        try
        {
            if (!File.Exists(Path.Combine(folder, ".sanukite-bench"))) throw new IOException("Missing fixture marker");
            string root = Path.GetFullPath(folder);
            await RestoreFirst(Path.Combine(Directory.GetParent(root)!.FullName, "fallback"));
            var workload = Environment.GetEnvironmentVariable("SANUKITE_MEASURE_WORKLOAD");
            bool empty = workload == "memory" && !File.Exists(Path.Combine(folder, FixturePath));
            if (current == null || Editor.IsReadOnly || vault.Root != root ||
                (empty ? current.Version.Length != 0 : current.Path != FixturePath))
                throw new IOException("Fixture not ready");
            var original = Source();
            Insert("あ");
            autosave.Stop();
            if (Source().Length != original.Length + 1 || !dirty) throw new IOException("Editor did not accept input");
            using var process = Process.GetCurrentProcess();
            var ready = DateTime.UtcNow;
            var started = process.StartTime.ToUniversalTime();
            var report = new JsonObject {
                ["readyMs"] = (ready - started).TotalMilliseconds, ["runtimeMs"] = (App.RuntimeReady-started).TotalMilliseconds,
                ["xamlMs"] = (loaded-App.RuntimeReady).TotalMilliseconds, ["openMs"] = (ready-loaded).TotalMilliseconds,
                ["workingSet"] = process.WorkingSet64, ["privateBytes"] = process.PrivateMemorySize64
            };
            if (MeasuresVisible)
            {
                var frame = new TaskCompletionSource<DateTime>();
                void Drawn(object? sender, Microsoft.UI.Xaml.Media.RenderedEventArgs e) => frame.TrySetResult(DateTime.UtcNow);
                Microsoft.UI.Xaml.Media.CompositionTarget.Rendered += Drawn;
                try { report["shownMs"] = ((await frame.Task.WaitAsync(TimeSpan.FromSeconds(5))) - started).TotalMilliseconds; }
                catch (TimeoutException) { throw new IOException("No frame was drawn"); }
                finally { Microsoft.UI.Xaml.Media.CompositionTarget.Rendered -= Drawn; }
            }
            if (workload is "1" or "memory")
                await MeasureWorkload(report, process, current, workload == "memory");
            File.WriteAllText(output, report.ToJsonString());
            // A script that counts the pages of this process keeps it until the count is done.
            if (Environment.GetEnvironmentVariable("SANUKITE_MEASURE_HOLD") is { Length: > 0 } hold)
                for (int tick = 0; tick < 600 && File.Exists(hold); tick++) await Task.Delay(100);
            Environment.Exit(0);
        }
        catch (Exception ex)
        {
            File.WriteAllText(output, new JsonObject { ["error"] = ex.Message }.ToJsonString());
            Environment.Exit(1);
        }
    }

    private async Task MeasureWorkload(JsonObject report, Process process, Note fixture, bool memoryOnly)
    {
        LoadNote(fixture);
        long refreshStart = Stopwatch.GetTimestamp();
        await Refresh();
        report["refreshMs"] = Stopwatch.GetElapsedTime(refreshStart).TotalMilliseconds;
        await Task.Delay(500);
        process.Refresh();
        report["noteCount"] = files.Length;
        // The list and the editor hold what fits in the window, so a sample names the window it was taken in.
        report["windowWidth"] = AppWindow.Size.Width;
        report["windowHeight"] = AppWindow.Size.Height;
        report["scale"] = XamlRoot.RasterizationScale;
        report["workingSetAfterIndex"] = process.WorkingSet64;
        report["privateBytesAfterIndex"] = process.PrivateMemorySize64;
        report["managedHeapAfterIndex"] = GC.GetTotalMemory(false);
        var tree = BenchMemory.Tree(process, null, out long unshared);
        report["processCountAfterIndex"] = tree.Count;
        report["treeWorkingSetAfterIndex"] = tree.WorkingSet;
        report["treePrivateWorkingSetAfterIndex"] = unshared;
        // Windows can take pages away between the two counts, and the tree holds this process as well.
        process.Refresh();
        report["workingSetAfterIndex"] = Math.Min(report["workingSetAfterIndex"]!.GetValue<long>(), process.WorkingSet64);
        if (memoryOnly) return;
        if (files.Length != 10000) throw new IOException("Incomplete test Vault");
        string[] words = ["会議の決定", "次回の予定", "設計と試作", "作業記録", "日本語の検索"];
        var times = new double[20];
        for (int i = 0; i < times.Length; i++)
        {
            var start = Stopwatch.GetTimestamp();
            Query.Text = words[i % words.Length];
            await CommitSearch();
            FileList.UpdateLayout();
            times[i] = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
            if (displayedQuery != Query.Text || FileList.Items.Count < 20) throw new IOException("Missing search results");
            await Task.Yield();
        }
        report["searchLayoutP95Ms"] = times.Order().ElementAt(18);
        Query.Text = "";
        await Search();
        int copies = (int)Math.Ceiling(1048576.0 / System.Text.Encoding.UTF8.GetByteCount(fixture.Text));
        int updateOffset = fixture.Text.Length * (copies / 2);
        async Task<double> Input(Note note, string loadMetric)
        {
            var before = Stopwatch.GetTimestamp();
            LoadNote(note);
            Editor.UpdateLayout();
            report[loadMetric] = Stopwatch.GetElapsedTime(before).TotalMilliseconds;
            if (loadMetric == "largeDocumentLayoutMs")
            {
                var update = note with { Text = note.Text.Insert(updateOffset, "追記🍀\n") };
                void MeasureChange(Note next, string metric)
                {
                    long started = Stopwatch.GetTimestamp();
                    LoadNote(next);
                    Editor.UpdateLayout();
                    report[metric] = Stopwatch.GetElapsedTime(started).TotalMilliseconds;
                    if (Source() != next.Text || dirty) throw new IOException("Unexpected text after refresh");
                }
                MeasureChange(update, "largeDocumentUpdateMs");
                MeasureChange(update, "largeDocumentReturnMs");
                LoadNote(note);
                Editor.UpdateLayout();
            }
            await Task.Delay(300);
            return await InsertSample(note.Text.Length);
        }
        async Task<double> InsertSample(int length)
        {
            for (int i = 0; i < times.Length; i++)
            {
                var start = Stopwatch.GetTimestamp();
                Insert("あ");
                Editor.UpdateLayout();
                times[i] = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
                autosave.Stop();
                await Task.Yield();
            }
            if (!dirty || Source().Length != length + times.Length) throw new IOException("Missing edits");
            return times.Order().ElementAt(18);
        }
        LoadNote(Blank());
        Editor.UpdateLayout();
        report["inputLayoutP95Ms"] = await Input(fixture, "smallDocumentLayoutMs");
        var large = fixture with { Text = string.Concat(Enumerable.Repeat(fixture.Text, copies)) };
        report["inputLargeLayoutP95Ms"] = await Input(large, "largeDocumentLayoutMs");
        int middle = updateOffset + times.Length;
        Jump(middle);
        await Task.Delay(300);
        report["inputMiddleLayoutP95Ms"] = await InsertSample(large.Text.Length + times.Length);
        var expected = new string('あ', times.Length);
        if (Source() != (expected + large.Text).Insert(middle, expected))
            throw new IOException("Edits outside the intended range");
    }
}
