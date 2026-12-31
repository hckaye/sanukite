using System.Diagnostics;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;

namespace Sanukite.Desktop;

// One process works on the settings and notes of a person. A second start hands its folder to the
// first one and ends. The smoke test and the measurements (--smoke) have settings of their own and
// never ask.
internal sealed class Running : IDisposable
{
    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern int AllowSetForegroundWindow(uint process);

    private readonly Mutex claim;
    private readonly string name;
    private readonly CancellationTokenSource stop = new();
    private Running(Mutex claim, string name) => (this.claim, this.name) = (claim, name);

    internal static Running? First { get; private set; }

    /// True when a running app has taken what this process was started for.
    internal static bool HandsOver()
    {
        // The folder of the settings, without the signs that such a name cannot have.
        string name = "Sanukite." + string.Concat(Preferences.Home.ToUpperInvariant().Select(c => char.IsLetterOrDigit(c) ? c : '.'));
        First = Claim(name);
        if (First != null) return false;
        var args = Environment.GetCommandLineArgs();
        string folder = args.Length > 1 ? Path.GetFullPath(args[1]) : "";
        // The other one may be starting or closing. One that never answers holds nobody.
        for (var clock = Stopwatch.StartNew(); clock.Elapsed < TimeSpan.FromSeconds(6);)
        {
            if (Task.Run(() => HandOver(name, folder)).GetAwaiter().GetResult()) return true;
            First = Claim(name);
            if (First != null) return false;
        }
        return false;
    }

    /// Null while another process has the name.
    internal static Running? Claim(string name)
    {
        try
        {
            var claim = new Mutex(false, @"Local\" + name, out bool first);
            if (first) return new(claim, name);
            claim.Dispose();
        }
        // The other one runs with the rights of an administrator.
        catch (UnauthorizedAccessException) { }
        return null;
    }

    internal static async Task<bool> HandOver(string name, string folder)
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(2));
        try
        {
            using var pipe = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
            await pipe.ConnectAsync(500, limit.Token);
            // Windows lets only the program that was just started put a window in front.
            _ = AllowSetForegroundWindow(uint.MaxValue);
            await pipe.WriteAsync(Encoding.UTF8.GetBytes(folder + "\n"), limit.Token);
            return await pipe.ReadAsync(new byte[1], limit.Token) == 1;
        }
        catch (Exception error) when (error is IOException or TimeoutException or UnauthorizedAccessException or OperationCanceledException)
        {
            return false;
        }
    }

    /// Tells the folder of every later start, or an empty text for a start without one.
    internal void Listen(Action<string> started) => _ = Task.Run(async () =>
    {
        while (!stop.IsCancellationRequested)
        {
            try
            {
                using var pipe = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte,
                    PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
                await pipe.WaitForConnectionAsync(stop.Token);
                using var limit = CancellationTokenSource.CreateLinkedTokenSource(stop.Token);
                limit.CancelAfter(TimeSpan.FromSeconds(2));
                using var reader = new StreamReader(pipe, Encoding.UTF8, leaveOpen: true);
                if (await reader.ReadLineAsync(limit.Token) is not { } folder) continue;
                await pipe.WriteAsync(new byte[] { 1 }, limit.Token);
                started(folder);
            }
            catch (OperationCanceledException) { }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                await Task.Delay(1000);
            }
        }
    });

    public void Dispose()
    {
        stop.Cancel();
        claim.Dispose();
    }
}
