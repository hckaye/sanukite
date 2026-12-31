using Microsoft.UI.Xaml;

namespace Sanukite.Desktop;

public partial class App : Application
{
    private Window? window;
    private readonly Task<Resume> resume;

    internal static DateTime RuntimeReady { get; } = DateTime.UtcNow;
    public App()
    {
        _ = RuntimeReady;
        if (!Workspace.IsSmoke && Running.HandsOver()) Environment.Exit(0);
        // Read the last note and prepare the native editor concurrently. No
        // filesystem enumeration or network activity belongs on this path.
        resume = Task.Run(Resume.Prepare);
        InitializeComponent();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        static void Report(Exception error)
        {
            File.WriteAllText(Path.Combine(Path.GetTempPath(), $"sanukite-smoke-{Environment.ProcessId}.txt"), error.ToString());
            Environment.Exit(2);
        }
        if (Workspace.IsSmoke) UnhandledException += (_, e) => Report(e.Exception);
        try
        {
            window = new Window();
            var workspace = new Workspace(window, resume);
            window.Content = workspace;
            // A measurement may keep its window on the screen. The window then appears without
            // taking the keyboard from the program in use.
            if (Workspace.MeasuresVisible) window.AppWindow.Show(false);
            else
            {
                workspace.ShowWindow();
                if (Workspace.IsSmoke) window.AppWindow.Hide();
            }
        }
        catch (Exception e) when (Workspace.IsSmoke) { Report(e); }
    }
}
