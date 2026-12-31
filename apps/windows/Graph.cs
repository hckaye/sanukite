using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Shapes;
using Windows.Foundation;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private Window? graphWindow;
    private Action<bool>? selectGraph;

    private async Task ShowGraph(bool local)
    {
        if (!ready || composing || closing || navigating) return;
        var owner = vault;
        if (!sheetVisible) await Save();
        if (closed || owner != vault) return;
        if (graphWindow != null)
        {
            selectGraph?.Invoke(local);
            if (!IsSmoke) graphWindow.Activate();
            return;
        }
        var panel = new Grid { RequestedTheme = prefs.Theme, Background = Themed("CanvasBrush"), RowSpacing = 10, Padding = new(16) };
        panel.RowDefinitions.Add(new() { Height = GridLength.Auto });
        panel.RowDefinitions.Add(new());
        panel.RowDefinitions.Add(new() { Height = GridLength.Auto });
        var frame = new Window { Title = Tr("Graph") + "  ·  " + owner.Name, Content = panel };
        graphWindow = frame;
        var filter = new TextBox { PlaceholderText = Tr("Filter notes"), Width = 188, IsSpellCheckEnabled = false };
        AutomationProperties.SetName(filter, Tr("Filter notes"));
        var nearby = new CheckBox { Content = Tr("Current note"), MinWidth = 0 };
        var depth = new ComboBox { ItemsSource = new[] { "1", "2", "3", "4", "5" }, SelectedIndex = 0 };
        AutomationProperties.SetName(depth, Tr("Depth"));
        ToolTipService.SetToolTip(depth, Tr("Depth"));
        var orphans = new CheckBox { Content = Tr("Unlinked notes"), IsChecked = true, MinWidth = 0 };
        var canvas = new Canvas { Background = Themed("CanvasBrush") };
        var viewport = new ScrollViewer
        {
            Content = canvas, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollMode = ScrollMode.Enabled, VerticalScrollMode = ScrollMode.Enabled,
            ZoomMode = ZoomMode.Enabled, MinZoomFactor = 0.2f, MaxZoomFactor = 4
        };
        AutomationProperties.SetName(viewport, Tr("Graph"));
        Grid.SetRow(viewport, 1);
        panel.Children.Add(viewport);
        var nothing = new TextBlock { Text = Tr("No results"), Foreground = Themed("MutedBrush"), Visibility = Visibility.Collapsed,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, IsHitTestVisible = false };
        Grid.SetRow(nothing, 1);
        panel.Children.Add(nothing);
        var caption = new TextBlock { VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis,
            Foreground = Themed("MutedBrush") };
        var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
        var tools = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Spacing = 4 };
        foreach (var view in new UIElement[] { filter, nearby, depth, orphans }) controls.Children.Add(view);
        panel.Children.Add(controls);
        var foot = new Grid();
        foot.ColumnDefinitions.Add(new());
        foot.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        foot.Children.Add(caption);
        Grid.SetColumn(tools, 1);
        foot.Children.Add(tools);
        Grid.SetRow(foot, 2);
        panel.Children.Add(foot);
        void Zoom(double factor)
        {
            var old = viewport.ZoomFactor;
            float next = factor == 0 ? 1f : Math.Clamp((float)(old * factor), 0.2f, 4f);
            double Center(double offset, double size) => factor == 0 ? 0 : (offset + size/2) * next/old - size/2;
            viewport.ChangeView(Center(viewport.HorizontalOffset, viewport.ViewportWidth),
                Center(viewport.VerticalOffset, viewport.ViewportHeight), next, true);
        }
        LinkGraph? data = null;
        int revision = 0;
        string? anchor = null;
        void Draw()
        {
            if (graphWindow != frame || data == null) return;
            double width = Math.Max(300, viewport.ActualWidth - 6);
            double height = Math.Max(200, viewport.ActualHeight - 6);
            nothing.Visibility = Visible(data.Nodes.Length == 0);
            DrawGraph(canvas, data, width, height, anchor, path => Guard(async () =>
            {
                if (closed || graphWindow != frame || owner != vault) return;
                await Open(path);
                if (!IsSmoke && !closed) window.Activate();
            }));
        }
        async Task RefreshGraph(int delay = 0)
        {
            int ticket = ++revision;
            if (delay > 0) await Task.Delay(delay);
            if (owner != vault || frame != graphWindow || ticket != revision) return;
            var path = nearby.IsChecked == true ? anchor : null;
            var graph = await owner.Call<LinkGraph>("graph", new()
            {
                ["path"] = path, ["query"] = filter.Text, ["depth"] = depth.SelectedIndex + 1,
                ["orphans"] = orphans.IsChecked == true, ["limit"] = 120
            });
            if (owner != vault || graphWindow != frame || revision != ticket) return;
            data = graph;
            caption.Text = (path == null ? "" : NoteTitle(path) + "   ·   ") + Tr("Notes: {0} · Links: {1}", graph.Nodes.Length, graph.Edges.Length)
                + (graph.Truncated ? Tr(" · Showing a subset") : "");
            Draw();
        }
        void Mode()
        {
            depth.Visibility = Visible(nearby.IsChecked == true);
            orphans.Visibility = Visible(nearby.IsChecked != true);
        }
        void Select(bool useLocal)
        {
            anchor = current is { Version.Length: > 0 } && !sheetVisible ? current.Path : null;
            nearby.IsEnabled = anchor != null;
            nearby.IsChecked = useLocal && anchor != null;
            Mode();
            Guard(() => RefreshGraph());
        }
        selectGraph = Select;
        tools.Children.Add(ToolButton(new FontIcon { Glyph = "\uE72C", FontSize = 15 }, Tr("Refresh"), async () =>
        {
            await Refresh();
            if (frame == graphWindow) Select(nearby.IsChecked == true);
        }));
        foreach (var (title, factor, icon) in new[] {
            (Tr("Zoom out"), 0.8, "\uE71F"), (Tr("Reset zoom"), 0.0, "\uE9A6"), (Tr("Zoom in"), 1.25, "\uE8A3") })
            tools.Children.Add(ToolButton(new FontIcon { Glyph = icon, FontSize = 15 }, title, () =>
            {
                Zoom(factor);
                return Task.CompletedTask;
            }));
        viewport.SizeChanged += (_, _) => Draw();
        filter.TextChanged += (_, _) => Guard(() => RefreshGraph(160));
        nearby.Click += (_, _) => Select(nearby.IsChecked == true);
        orphans.Click += (_, _) => Guard(() => RefreshGraph());
        depth.SelectionChanged += (_, _) => Guard(() => RefreshGraph());
        Point? dragging = null;
        canvas.PointerPressed += (_, e) =>
        {
            var pointer = e.GetCurrentPoint(viewport);
            if (!ReferenceEquals(e.OriginalSource, canvas) || !pointer.Properties.IsLeftButtonPressed) return;
            if (canvas.CapturePointer(e.Pointer)) dragging = pointer.Position;
        };
        canvas.PointerMoved += (_, e) =>
        {
            if (dragging is not Point start) return;
            var end = e.GetCurrentPoint(viewport).Position;
            viewport.ChangeView(viewport.HorizontalOffset + start.X - end.X, viewport.VerticalOffset + start.Y - end.Y, null, true);
            dragging = end;
        };
        canvas.PointerReleased += (_, e) => { dragging = null; canvas.ReleasePointerCapture(e.Pointer); };
        canvas.PointerCaptureLost += (_, _) => dragging = null;
        panel.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Escape) frame.Close();
            else if (e.Key == VirtualKey.F && IsKeyDown(VirtualKey.Control)) filter.Focus(FocusState.Keyboard);
            else if (filter.FocusState == FocusState.Unfocused && e.Key is VirtualKey.Add or VirtualKey.Subtract)
                Zoom(e.Key == VirtualKey.Add ? 1.25 : 0.8);
            else return;
            e.Handled = true;
        };
        // The colours come from the main window, so they are taken again when its theme changes.
        Windows.Foundation.TypedEventHandler<FrameworkElement, object> recolor = (_, _) =>
        {
            panel.RequestedTheme = prefs.Theme;
            panel.Background = canvas.Background = Themed("CanvasBrush");
            caption.Foreground = nothing.Foreground = Themed("MutedBrush");
            DarkCaption(frame);
            Draw();
        };
        Shell.ActualThemeChanged += recolor;
        frame.Closed += (_, _) =>
        {
            Shell.ActualThemeChanged -= recolor;
            graphWindow = null;
            selectGraph = null;
            ++revision;
            if (!closed && !IsSmoke) window.Activate();
        };
        DisplayToolWindow(frame);
        Select(local);
    }

    private void DrawGraph(Canvas area, LinkGraph graph, double width, double height, string? anchor, Action<string> open)
    {
        area.Children.Clear();
        area.Width = width;
        area.Height = height;
        var locations = graph.Nodes.Select(n => new Point(52 + n.X * (width - 104), 22 + n.Y * (height - 64))).ToArray();
        var accent = Themed("JadeBrush");
        var muted = Themed("MutedBrush");
        var lines = new List<Line>();
        foreach (var edge in graph.Edges)
        {
            var a = locations[edge.Source];
            var b = locations[edge.Target];
            var line = new Line { Stroke = muted, StrokeThickness = 1, Opacity = 0.7, IsHitTestVisible = false,
                X1 = a.X, Y1 = a.Y, X2 = b.X, Y2 = b.Y };
            lines.Add(line);
            area.Children.Add(line);
        }
        var used = new List<Rect>();
        for (int i = 0; i < graph.Nodes.Length; ++i)
        {
            var node = graph.Nodes[i];
            var pt = locations[i];
            int index = i;
            double size = Math.Clamp(9 + 3 * Math.Sqrt(node.Degree), 10, 26);
            bool shown = node.Path == current?.Path;
            var dot = new Ellipse { Width = size, Height = size, Fill = node.Path == anchor || shown ? accent : muted };
            // A ring marks the open note, not only a colour.
            var button = new Button { Width = 32, Height = 32, Content = dot, Padding = new(0), Background = Themed("CanvasBrush"),
                CornerRadius = new(16), BorderBrush = accent, BorderThickness = new(shown ? 2 : 0) };
            var label = new Border
            {
                Child = new TextBlock { Text = node.Label, TextTrimming = TextTrimming.CharacterEllipsis, Width = 104, FontSize = 12,
                    TextAlignment = TextAlignment.Center },
                IsHitTestVisible = false, Background = Themed("CanvasBrush")
            };
            var rect = new Rect(pt.X-52,pt.Y+17,104,19);
            bool show = !used.Any(r => r.Left < rect.Right && rect.Left < r.Right && r.Top < rect.Bottom && rect.Top < r.Bottom);
            if (show) used.Add(rect);
            label.Visibility = Visible(show);
            Canvas.SetLeft(label, rect.X);
            Canvas.SetTop(label, rect.Y);
            Canvas.SetLeft(button, pt.X-16);
            Canvas.SetTop(button, pt.Y-16);
            AutomationProperties.SetName(button, shown ? Tr("{0}, open now", PlainPath(node.Path)) : PlainPath(node.Path));
            ToolTipService.SetToolTip(button, PlainPath(node.Path));
            void Highlight(bool active)
            {
                label.Visibility = Visible(show || active);
                Canvas.SetZIndex(label, active ? 3 : 0);
                for (int j = 0; j < lines.Count; ++j)
                {
                    if (graph.Edges[j].Source != index && graph.Edges[j].Target != index) continue;
                    lines[j].Stroke = active ? accent : muted;
                    lines[j].Opacity = active ? 1 : 0.7;
                }
            }
            button.Click += (_, _) => open(node.Path);
            button.PointerEntered += (_, _) => Highlight(true);
            button.PointerExited += (_, _) => Highlight(false);
            button.GotFocus += (_, _) => Highlight(true);
            button.LostFocus += (_, _) => Highlight(false);
            area.Children.Add(label);
            area.Children.Add(button);
        }
    }
}
