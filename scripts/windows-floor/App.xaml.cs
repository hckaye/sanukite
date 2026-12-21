using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Floor;

// What WinUI 3 and the graphics driver hold on a machine before an app adds anything of its own.
// "bare" is a window with one line of text and no control styles. "editor" adds the control
// styles, a list of 200 names and a rich edit box: the least a note app shows.
// scripts/measure-windows-pages.ps1 -Floor counts the pages of both.
public partial class App : Application
{
    private Window? window;
    public App() { InitializeComponent(); }

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        bool editor = Environment.GetCommandLineArgs() is [_, "editor"];
        if (editor) Resources.MergedDictionaries.Add(new XamlControlsResources());
        window = new Window();
        // The window of the app: 1220 by 805 at the scale of the screen, or what the screen leaves.
        // At the size Windows picks, the window grows with the screen and the list holds more rows.
        double scale = Math.Max(1, GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(window)) / 96d);
        var work = Microsoft.UI.Windowing.DisplayArea.GetFromWindowId(window.AppWindow.Id,
            Microsoft.UI.Windowing.DisplayAreaFallback.Primary).WorkArea;
        int width = Math.Min((int)(1220 * scale), (int)(work.Width * .96));
        int height = Math.Min((int)(805 * scale), (int)(work.Height * .95));
        window.AppWindow.MoveAndResize(new(work.X + (work.Width - width) / 2, work.Y + (work.Height - height) / 2, width, height));
        if (editor)
        {
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(260) });
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            var list = new ListView { ItemsSource = Enumerable.Range(0, 200).Select(n => $"ノート {n}").ToList() };
            var text = new RichEditBox { FontSize = 17, IsSpellCheckEnabled = false, IsTextPredictionEnabled = false };
            text.Document.SetText(Microsoft.UI.Text.TextSetOptions.None, "# 見出し\n\n本文を書く。🌸\n");
            Grid.SetColumn(text, 1);
            grid.Children.Add(list);
            grid.Children.Add(text);
            window.Content = grid;
        }
        else window.Content = new TextBlock { Text = "空のウィンドウ" };
        // The same two ways to start as the measurements of the app: hidden, or on the screen
        // without taking the keyboard.
        if (Environment.GetEnvironmentVariable("SANUKITE_MEASURE_VISIBLE") == "1") window.AppWindow.Show(false);
        else
        {
            window.Activate();
            window.AppWindow.Hide();
        }
        await Task.Delay(TimeSpan.FromSeconds(60));
        Environment.Exit(0);
    }
}
