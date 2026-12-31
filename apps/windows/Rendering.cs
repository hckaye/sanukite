using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Input;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics.Imaging;
using Windows.System;
using Windows.UI.Core;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private Parsed? parsed;
    private long parsedAt = -1;
    private Task<Parsed>? parsing;
    private long parsingAt;
    private int linkStart = -1;
    private int completionTicket;
    private string[] candidates = [];
    private void ToggleReading()
    {
        if (sheetVisible) { Guard(ToggleSheet); return; }
        if (prefs.Mode != "read") { SelectMode("read"); return; }
        SelectMode(prefs.LastEditingMode switch
        {
            "source" => "source",
            "split" when Shell.ActualWidth > 640 => "split",
            _ => "live"
        });
    }
    private void ModeMenu(object sender, RoutedEventArgs e)
    {
        var menu = new MenuFlyout();
        if (sheetVisible)
        {
            if (sheet is not { Html: true } page) return;
            Item(menu, Tr("Preview"), () => { if (page == sheet && page.ShowSource) Guard(ToggleSheet); });
            Item(menu, Tr("Source"), () => { if (page == sheet && !page.ShowSource) Guard(ToggleSheet); });
            menu.ShowAt(ModeButton);
            return;
        }
        Item(menu, Tr("Edit"), () => SelectMode("source"));
        Item(menu, Tr("Live preview"), () => SelectMode("live"));
        Item(menu, Tr("Split view"), () => SelectMode("split"));
        Item(menu, Tr("Read"), () => SelectMode("read"));
        menu.ShowAt(ModeButton);
    }
    private void SelectMode(string mode)
    {
        if (composing || sheetVisible) return;
        if (mode == "split" && ready && PageArea.ActualWidth <= 620)
        {
            if (Shell.ActualWidth > 640) focused = true;
            else { Message(Tr("Not enough space for split view.")); return; }
        }
        if (mode == "read" && prefs.Mode is "live" or "source" or "split")
            prefs.LastEditingMode = prefs.Mode;
        if (mode == "read") HideFind();
        prefs.Mode = mode;
        ApplyMode();
        if (ready) { Schedule(syntax, 1); FocusEditor(); }
    }
    private void ApplyMode()
    {
        ModeIcon.Glyph = prefs.Mode switch { "read" => "\uE8F1", "live" => "\uE8FD", "split" => "\uE8A7", _ => "\uE70F" };
        if (prefs.Mode == "live" && InlineStyles == null) ConfigureInline();
        if (prefs.Mode is "read" or "split" && PreviewBox == null) FindName(nameof(PreviewBox));
        if (InlineStyles != null)
        {
            InlineStyles.Children.Clear();
            InlineStyles.Visibility = Visible(prefs.Mode == "live");
        }
        if (Preview != null)
        {
            Preview.Blocks.Clear();
            previewState = default;
        }
        Layout();
    }
    private void AddLink(object? sender = null, RoutedEventArgs? e = null)
    {
        if (!CanEdit) return;
        var selection = Editor.TextDocument.Selection;
        int start = selection.StartPosition, end = Math.Min(selection.EndPosition, Snapshot().Length);
        if (start < end)
        {
            string selected = Snapshot()[start..end];
            Insert("[[" + selected + "]]");
        }
        else Insert("[[");
    }
    private void AddTask(object sender, RoutedEventArgs e) => Insert("- [ ] ");

    private void Insert(string value)
    {
        if (composing || navigating || !ready || sheetVisible) return;
        if (prefs.Mode == "read") ToggleReading();
        var selection = Editor.TextDocument.Selection;
        var end = selection.StartPosition + value.Length;
        selection.SetText(TextSetOptions.None, value);
        selection.SetRange(end, end);
        FocusEditor();
    }
    private void Jump(int offset, int length = 0)
    {
        if (composing) return;
        if (prefs.Mode == "read") ToggleReading();
        showNarrowRail = false;
        Layout();
        FocusEditor();
        Editor.TextDocument.Selection.SetRange(offset, offset + length);
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            Editor.TextDocument.Selection.ScrollIntoView(PointOptions.Start));
    }

    private static TextBlock Label(string text) => new()
    {
        Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, Margin = new(3, 4, 3, 4)
    };

    private void LinkButton(StackPanel area, string text, Func<Task> target, int indent = 0)
    {
        var button = ToolButton(new TextBlock { Text = text, TextTrimming = TextTrimming.CharacterEllipsis, FontSize = 13 }, text, target);
        button.HorizontalAlignment = HorizontalAlignment.Stretch;
        button.HorizontalContentAlignment = HorizontalAlignment.Left;
        button.Margin = new(indent, 0, 0, 0);
        area.Children.Add(button);
    }
    private int backlinksTicket;
    private (Vault? Vault, string? Path) referencesFor;
    private string[] displayedBacklinks = [];
    private async Task UpdateBacklinks()
    {
        var owner = vault;
        int ticket = ++backlinksTicket;
        string? path = current is { Version.Length: > 0 } ? current.Path : null;
        if (referencesFor != (owner, path))
        {
            referencesFor = (owner, path);
            displayedBacklinks = [];
            References.Children.Clear();
            ClearMentions();
        }
        if (path == null) return;
        if (Mentions.IsExpanded && Inspector.Visibility == Visibility.Visible) Guard(() => LoadMentions());
        var refs = await owner.Call<string[]>("backlinks", new() { ["path"] = path });
        if (ticket != backlinksTicket || vault != owner || current?.Path != path) return;
        var links = refs.Take(100);
        if (displayedBacklinks.SequenceEqual(links)) return;
        if (displayedBacklinks.Length > 0) References.Children.Clear();
        displayedBacklinks = links.ToArray();
        foreach (var entry in displayedBacklinks) LinkButton(References, entry, () => Open(entry));
    }

    private CancellationTokenSource? mentionToken;
    private Match[] displayedMentions = [];
    private void ClearMentions()
    {
        mentionToken?.Cancel();
        displayedMentions = [];
        MentionList.Children.Clear();
    }

    private async Task LoadMentions(string[]? starts = null)
    {
        if (current is not { Version.Length: > 0 } note) return;
        var owner = vault;
        starts ??= [""];
        mentionToken?.Cancel();
        using var cancel = mentionToken = new();
        try
        {
            var page = await ReadMatches(owner, "mentions", note.Path, starts[^1], 20, cancel.Token);
            if (closed || cancel.IsCancellationRequested || owner != vault || current?.Path != note.Path) return;
            if (displayedMentions.SequenceEqual(page.Items) && page.Next == null && starts.Length == 1 &&
                MentionList.Children.Count == Math.Max(1, page.Items.Length)) return;
            displayedMentions = page.Items;
            MentionList.Children.Clear();
            if (page.Items.Length == 0) MentionList.Children.Add(Label(Tr("No results")));
            foreach (var hit in page.Items)
            {
                var row = SearchRow(hit, Path.GetFileNameWithoutExtension(note.Path));
                var body = new StackPanel { Spacing = 2 };
                body.Children.Add(new TextBlock { Text = row.Title, FontSize = 13, TextTrimming = TextTrimming.CharacterEllipsis });
                body.Children.Add(new TextBlock { Text = row.Detail, FontSize = 12, Foreground = Themed("MutedBrush"),
                    TextWrapping = TextWrapping.Wrap, MaxLines = 2, TextTrimming = TextTrimming.CharacterEllipsis });
                var button = ToolButton(body, hit.Path + "\n" + hit.Snippet, () => Open(hit.Path, query: hit.MatchText, hit: hit));
                button.HorizontalAlignment = HorizontalAlignment.Stretch;
                button.HorizontalContentAlignment = HorizontalAlignment.Stretch;
                MentionList.Children.Add(button);
            }
            if (starts.Length > 1 || page.Next != null)
            {
                var pages = new StackPanel { Orientation = Orientation.Horizontal };
                if (starts.Length > 1) pages.Children.Add(ToolButton("←", Tr("Previous results"), () => LoadMentions(starts[..^1])));
                if (page.Next != null) pages.Children.Add(ToolButton("→", Tr("Next results"), () => LoadMentions([.. starts, page.Next])));
                MentionList.Children.Add(pages);
            }
        }
        catch (IOException) when (cancel.IsCancellationRequested) { }
        catch (OperationCanceledException) when (cancel.IsCancellationRequested) { }
        finally { if (mentionToken == cancel) mentionToken = null; }
    }

    private async Task Render()
    {
        if (!ready || composing || current is null) return;
        EnsurePanels();
        long tick = serial;
        var text = Snapshot();
        int caret = Math.Clamp(Editor.TextDocument.Selection.StartPosition, 0, text.Length);
        Stats.Text = Tr("Line {0}  ·  {1} characters", (text.AsSpan()[..caret].Count('\n') + 1).ToString("N0"), (text.Length).ToString("N0"));
        if (Finding) Locate(0, select: false);
        else UpdateCompletions(text, caret);
        if (parsedAt != tick || parsed == null)
        {
            if (parsing == null || parsingAt != tick)
            {
                parsingAt = tick;
                parsing = vault.Parse(text, current.Path);
            }
            Parsed result;
            try { result = await parsing; }
            finally { if (parsingAt == tick) parsing = null; }
            if (tick != serial || parsedAt == tick || composing || closed) return;
            parsed = result;
            parsedAt = tick;
            Outline.Children.Clear();
            foreach (var heading in parsed.Headings.Take(100))
            {
                LinkButton(Outline, heading.Title, () =>
                {
                    if (tick == serial && !composing)
                    {
                        if (Here.Caret != heading.Start) RememberBack();
                        BackButton.IsEnabled = back.Count > 0;
                        Jump(heading.Start);
                    }
                    return Task.CompletedTask;
                }, (heading.Level - 1) * 10);
            }
            Links.Children.Clear();
            foreach (var target in parsed.Links.Select(l => l.Target).Distinct().Take(100))
                LinkButton(Links, target, () => Follow(target));
        }
        if (prefs.Mode == "live") DrawInline(text, parsed);
        else if (prefs.Mode is "split" or "read") await DrawPreview(text, parsed);
    }

    // RichEditBox.CharacterFormat changes are undoable. Use the native document
    // solely for measurement and keep all display runs out of the edit history.
    private int inlineCaret;
    private void ConfigureInline()
    {
        FindName(nameof(InlineStyles));
        void Invalidate(bool render)
        {
            if (prefs.Mode != "live") return;
            InlineStyles.Children.Clear();
            if (render && ready && !composing && !injecting) Schedule(syntax, 70);
        }
        Editor.SizeChanged += (_, _) => Invalidate(true);
        if (Scroller(Editor) is { } view)
            view.ViewChanged += (_, args) => Invalidate(!args.IsIntermediate);
        Editor.TextCompositionStarted += (_, _) => Invalidate(false);
        Editor.TextCompositionEnded += (_, _) => Invalidate(true);
        Editor.TextChanging += (_, args) =>
        {
            if (!args.IsContentChanging || prefs.Mode != "live") return;
            if (injecting || composing) { Invalidate(false); return; }
            // Rows above the insertion point remain stable during uninterrupted typing.
            int cursor = Editor.TextDocument.Selection.StartPosition;
            foreach (FrameworkElement child in InlineStyles.Children)
                if (child.Tag is Span s && s.End >= Math.Min(inlineCaret, cursor))
                    child.Visibility = Visibility.Collapsed;
        };
        Editor.SelectionChanged += (_, _) =>
        {
            if (prefs.Mode != "live" || injecting || composing || !ready) return;
            // Expose the original Markdown immediately on pointer/keyboard selection.
            if (InlineStyles.Children.Count > 0)
            {
                var active = SelectedLines();
                inlineCaret = active.start;
                foreach (FrameworkElement child in InlineStyles.Children)
                    if (child.Tag is Span s && s.Start <= active.end && s.End >= active.start)
                        child.Visibility = Visibility.Collapsed;
            }
            if (parsedAt == serial) Schedule(syntax, 65);
        };
    }

    private (int start, int end) SelectedLines()
    {
        var doc = Editor.TextDocument;
        var selected = doc.Selection;
        var first = doc.GetRange(selected.StartPosition, selected.StartPosition);
        first.Expand(TextRangeUnit.Paragraph);
        if (selected.StartPosition == selected.EndPosition)
            return (first.StartPosition, Math.Max(first.EndPosition - 1, selected.StartPosition));
        var last = doc.GetRange(selected.EndPosition, selected.EndPosition);
        last.Expand(TextRangeUnit.Paragraph);
        return (first.StartPosition, Math.Max(last.EndPosition - 1, selected.EndPosition));
    }

    private void DrawInline(string text, Parsed parsed)
    {
        InlineStyles.Children.Clear();
        if (composing || text.Length == 0 || Editor.ActualWidth < 40 || Editor.ActualHeight < 20) return;
        var doc = Editor.TextDocument;
        var active = SelectedLines();
        inlineCaret = active.start;
        var origin = Editor.TransformToVisual(InlineStyles).TransformPoint(new(Editor.Padding.Left, Editor.Padding.Top));
        double scroll = Scroller(Editor)?.VerticalOffset ?? 0;
        double height = Editor.ActualHeight - Editor.Padding.Top - Editor.Padding.Bottom;
        double width = Editor.ActualWidth - Editor.Padding.Left - Editor.Padding.Right;
        if (height <= 0 || width <= 0) return;
        const PointOptions client = PointOptions.ClientCoordinates;
        int first = doc.GetRangeFromPoint(new(0, scroll), client).StartPosition;
        int last = Math.Min(text.Length, doc.GetRangeFromPoint(new(width, scroll + height), client).EndPosition);
        if (last <= first || first < 0) return;
        var canvas = Themed("CanvasBrush");
        var accent = Themed("JadeBrush");
        int through = -1;
        foreach (var item in parsed.Within(first, last).Take(120))
        {
            int start = item.Start, end = item.End;
            if (start < through || start >= end || start <= active.end && end >= active.start) continue;
            if (end - start > 512 || text.AsSpan(start, end - start).Contains('\n')) continue;
            string raw = text[start..end];
            start = MarkerStart(text, item.Kind, start);
            doc.GetRange(start, end).GetRect(client, out var rect, out _);
            // Keep wrapped runs, clipped lines and very large spans as editable source.
            if (rect.Width <= 0 || rect.X < 0 || rect.Right > width || rect.Y < scroll ||
                rect.Bottom > scroll + height || rect.Height > Editor.FontSize * 1.95) continue;
            bool heading = item.Kind.StartsWith("heading");
            var label = new TextBlock
            {
                FontFamily = Editor.FontFamily, FontSize = Editor.FontSize,
                VerticalAlignment = VerticalAlignment.Center, Foreground = Editor.Foreground
            };
            var run = MarkdownRun(item.Kind, raw, accent);
            label.Inlines.Add(run);
            label.HorizontalAlignment = heading ? HorizontalAlignment.Left : HorizontalAlignment.Center;
            double boxWidth = heading ? width - rect.X : rect.Width;
            label.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
            if (run.Text.Length == 0 || label.DesiredSize.Width > boxWidth) continue;
            AutomationProperties.SetAccessibilityView(label, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
            var box = new Border
            {
                Child = label, Background = canvas, Width = boxWidth, Height = rect.Height,
                IsHitTestVisible = item.Kind == "task",
                Tag = new Span(item.Kind, start, end)
            };
            if (item.Kind == "task")
            {
                var tick = serial;
                int marker = end - raw.Length;
                box.Tapped += (_, e) => { e.Handled = true; ToggleTask(marker, tick); };
                ToolTipService.SetToolTip(box, Tr("Toggle task   Ctrl+Enter"));
            }
            Canvas.SetLeft(box, origin.X + rect.X);
            Canvas.SetTop(box, origin.Y + rect.Y - scroll);
            InlineStyles.Children.Add(box);
            through = end;
        }
    }

    private void ToggleTask(int marker, long tick)
    {
        if (composing || navigating || Editor.IsReadOnly || tick != serial || prefs.Mode == "read") return;
        var doc = Editor.TextDocument;
        doc.GetRange(marker, marker + 3).GetText(TextGetOptions.None, out string raw);
        if (raw is not ("[x]" or "[X]" or "[ ]")) return;
        doc.GetRange(marker + 1, marker + 2).SetText(TextSetOptions.None, raw == "[ ]" ? "x" : " ");
        FocusEditor();
    }

    private static string LinkLabel(string raw) =>
        raw.TrimStart('!').Trim('[', ']').Split('|').Last().Split("](").First();

    private static int MarkerStart(string text, string kind, int start) =>
        kind == "task" && start >= 2 && text[start-1] == ' ' && "-*+".Contains(text[start-2])
            ? start - 2 : start;

    private Run MarkdownRun(string kind, string raw, Brush accent)
    {
        var run = new Run { Text = raw };
        switch (kind)
        {
            case "strong": run.Text = raw.Trim('*', '_'); run.FontWeight = FontWeights.Bold; break;
            case "italic": run.Text = raw.Trim('*', '_'); run.FontStyle = Windows.UI.Text.FontStyle.Italic; break;
            case "strike": run.Text = raw.Trim('~'); run.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough; break;
            case "code":
                run.Text = raw.Trim((char)96);
                run.FontFamily = new FontFamily(prefs.CodeFont);
                run.Foreground = accent;
                break;
            case "task":
                run.Text = raw.Contains(' ') ? "☐" : "☑\uFE0E";
                run.FontFamily = new FontFamily("Segoe UI Symbol");
                run.Foreground = accent;
                break;
            case "tag": run.Foreground = accent; break;
            case "quote": run.Text = raw.TrimStart('>'); run.Foreground = Themed("MutedBrush"); break;
            case "link":
                run.Text = LinkLabel(raw);
                run.Foreground = accent;
                run.TextDecorations = Windows.UI.Text.TextDecorations.Underline;
                break;
            default:
                if (kind.StartsWith("heading"))
                {
                    run.Text = raw.TrimStart('#').Trim();
                    run.FontSize = Editor.FontSize * (kind == "heading1" ? 1.13 : 1.04);
                    run.FontWeight = FontWeights.Bold;
                }
                break;
        }
        return run;
    }

    // How a piece of text looks when every span around it is taken together.
    private readonly record struct Look(int Heading, bool Bold, bool Italic, bool Strike, bool Code, bool Accent, bool Muted, bool Small)
    {
        public static Look Of(List<Span> open)
        {
            var look = new Look();
            bool block = false;
            foreach (var span in open)
                look = span.Kind switch
                {
                    "strong" => look with { Bold = true },
                    "italic" => look with { Italic = true },
                    "strike" => look with { Strike = true },
                    "code" => look with { Code = true },
                    "quote" => look with { Muted = true },
                    "footnote" => look with { Small = true, Accent = true },
                    _ when span.Kind.StartsWith("heading") => look with { Heading = span.Kind[^1] - '0' },
                    _ => look
                };
            foreach (var span in open) block |= span.Kind == "block";
            return look with { Accent = look.Accent || look.Code && !block };
        }
    }
    private Run Styled(string text, Look look)
    {
        var run = new Run { Text = text };
        if (look.Heading > 0)
        {
            run.FontSize = Editor.FontSize * look.Heading switch { 1 => 1.7, 2 => 1.4, _ => 1.15 };
            run.FontWeight = FontWeights.SemiBold;
        }
        if (look.Small) run.FontSize = Editor.FontSize * 0.75;
        if (look.Bold) run.FontWeight = FontWeights.Bold;
        if (look.Italic) run.FontStyle = Windows.UI.Text.FontStyle.Italic;
        if (look.Strike) run.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough;
        if (look.Code) run.FontFamily = new FontFamily(prefs.CodeFont);
        if (look.Accent) run.Foreground = Themed("JadeBrush");
        else if (look.Muted) run.Foreground = Themed("MutedBrush");
        return run;
    }

    // A list item, a quote and a code block stand to the right of the text around them.
    private static double LineMargin(List<Span> open)
    {
        double depth = 0, quotes = 0, extra = 0;
        foreach (var span in open)
        {
            if (span.Kind.StartsWith("item")) depth = Math.Max(depth, span.Kind[^1] - '0');
            else if (span.Kind == "quote") ++quotes;
            else if (span.Kind == "continued") extra = 14;
            else if (span.Kind == "block") extra = 10;
        }
        return depth * 20 + quotes * 16 + extra;
    }

    private readonly List<FrameworkElement> previewRules = [];
    private readonly List<(ScrollViewer Area, Grid Grid, double[] Wanted)> previewTables = [];
    private bool previewSized;
    private double PreviewWidth => Preview.ActualWidth > 0 ? Math.Max(80, Preview.ActualWidth - 8) : 480;
    private void FitPreview()
    {
        double width = PreviewWidth;
        foreach (var rule in previewRules) rule.Width = width;
        foreach (var (area, grid, wanted) in previewTables)
        {
            // The widest columns of a table that does not fit wrap first.
            double limit = wanted.Max();
            while (limit > 84 && wanted.Sum(w => Math.Min(w, limit)) > width) limit -= 4;
            for (int i = 0; i < wanted.Length; ++i)
                grid.ColumnDefinitions[i].Width = new(Math.Min(wanted[i], limit));
            area.MaxWidth = width;
        }
    }

    private FrameworkElement TableView(Table table)
    {
        var grid = new Grid { BorderBrush = Themed("RuleBrush"), BorderThickness = new(1, 1, 0, 0) };
        var wanted = new double[Math.Max(1, table.Align.Length)];
        for (int i = 0; i < wanted.Length; ++i) grid.ColumnDefinitions.Add(new());
        for (int y = 0; y < table.Rows.Length; ++y)
        {
            grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
            for (int x = 0; x < Math.Min(wanted.Length, table.Rows[y].Length); ++x)
            {
                var cell = table.Rows[y][x];
                var label = new TextBlock
                {
                    TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true,
                    FontFamily = Editor.FontFamily, FontSize = Editor.FontSize,
                    FontWeight = y == 0 ? FontWeights.SemiBold : FontWeights.Normal,
                    TextAlignment = table.Align[x] switch
                    {
                        "center" => TextAlignment.Center, "right" => TextAlignment.Right, _ => TextAlignment.Left
                    }
                };
                if (cell.Target is { } target)
                {
                    var link = new Hyperlink { Foreground = Themed("JadeBrush") };
                    link.Inlines.Add(new Run { Text = cell.Text.Trim() });
                    link.Click += (_, _) => Guard(() => Follow(target));
                    label.Inlines.Add(link);
                }
                else label.Text = cell.Text.Trim();
                var box = new Border
                {
                    Child = label, Padding = new(10, 5, 10, 5),
                    BorderBrush = Themed("RuleBrush"), BorderThickness = new(0, 0, 1, 1)
                };
                box.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
                wanted[x] = Math.Max(wanted[x], Math.Ceiling(box.DesiredSize.Width) + 1);
                Grid.SetRow(box, y);
                Grid.SetColumn(box, x);
                grid.Children.Add(box);
            }
        }
        var area = new ScrollViewer
        {
            Content = grid, HorizontalScrollMode = ScrollMode.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollMode = ScrollMode.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled
        };
        previewTables.Add((area, grid, wanted));
        return area;
    }

    private (long Serial, ElementTheme Theme, double Size) previewState;
    private async Task DrawPreview(string text, Parsed doc)
    {
        var state = (serial, Shell.ActualTheme, Editor.FontSize);
        if (previewState == state) return;
        previewState = state;
        if (!previewSized)
        {
            previewSized = true;
            Preview.SizeChanged += (_, args) => { if (args.NewSize.Width != args.PreviousSize.Width) FitPreview(); };
        }
        Preview.Blocks.Clear();
        previewRules.Clear();
        previewTables.Clear();
        Preview.FontSize = Editor.FontSize;
        Preview.FontFamily = Editor.FontFamily;
        Preview.MaxWidth = Editor.MaxWidth;
        var accent = Themed("JadeBrush");
        var images = new List<(string path, InlineUIContainer slot)>();
        var embeds = new List<(string target, Run body)>();
        var links = doc.Links.DistinctBy(l => l.Start).ToDictionary(l => l.Start, l => l.Target);
        var rich = new Paragraph();
        double margin = -1;
        void Begin(double left)
        {
            margin = left;
            rich = new Paragraph { LineHeight = Editor.FontSize * 1.7, Margin = new(left, 0, 0, 0) };
            Preview.Blocks.Add(rich);
        }
        // Neighbouring pieces with the same look become one run.
        var waiting = new System.Text.StringBuilder();
        Look style = default;
        void Flush()
        {
            if (waiting.Length > 0) rich.Inlines.Add(Styled(waiting.ToString(), style));
            waiting.Clear();
        }
        void Write(ReadOnlySpan<char> value, Look look)
        {
            if (look != style) Flush();
            style = look;
            waiting.Append(value);
        }
        void Place(Inline item) { Flush(); rich.Inlines.Add(item); }
        var layout = doc.Layout;
        var open = new List<Span>();
        int at = 0, next = 0, hidden = 0, table = 0, pieces = 0, cells = 0;
        string Shown(int from, int to)
        {
            var result = new System.Text.StringBuilder();
            foreach (var part in doc.Hidden.AsSpan(hidden))
            {
                if (part.End <= from) continue;
                if (part.Start >= to) break;
                if (part.Start > from) result.Append(text, from, part.Start - from);
                from = part.End;
            }
            if (from < to) result.Append(text, from, to - from);
            return result.ToString();
        }

        bool fresh = true;
        while (at < text.Length && pieces++ < 20_000)
        {
            while (next < layout.Length && layout[next].Start <= at) open.Add(layout[next++]);
            open.RemoveAll(s => s.End <= at);
            while (hidden < doc.Hidden.Length && doc.Hidden[hidden].End <= at) ++hidden;
            while (table < doc.Tables.Length && doc.Tables[table].End <= at) ++table;
            if (fresh)
            {
                double left = LineMargin(open);
                if (left != margin) { Flush(); Begin(left); }
                else waiting.Append('\n');
                fresh = false;
            }
            if (table < doc.Tables.Length && doc.Tables[table] is var found && found.Start <= at &&
                (cells += found.Rows.Length * found.Align.Length) <= 3000)
            {
                Place(new InlineUIContainer { Child = TableView(found) });
                at = found.End;
                continue;
            }
            var look = Look.Of(open);
            int position = at;
            var atom = open.FirstOrDefault(s => s.Start == position && s.Kind is "link" or "tag" or "task" or "bullet" or "rule");
            if (atom != null && atom.Start == at)
            {
                at = atom.End;
                var raw = text[atom.Start..atom.End];
                if (atom.Kind == "bullet") Write("•", look);
                else if (atom.Kind == "task") Place(MarkdownRun("task", raw, accent));
                else if (atom.Kind == "rule")
                {
                    var rule = new Border { Height = 1, Background = Themed("RuleBrush"), Margin = new(0, 8, 0, 8) };
                    previewRules.Add(rule);
                    Place(new InlineUIContainer { Child = rule });
                }
                else if (atom.Kind == "tag")
                {
                    var tag = new Hyperlink { Foreground = accent };
                    tag.Inlines.Add(new Run { Text = raw });
                    tag.Click += (_, _) => Find("tag:" + raw);
                    Place(tag);
                }
                else if (!links.TryGetValue(atom.Start, out var target)) Write(raw.StartsWith('!') ? raw : Shown(atom.Start, atom.End), look);
                else if (!raw.StartsWith('!')) Place(LinkTo(Shown(atom.Start, atom.End), () => Follow(target), look));
                else
                {
                    // Never construct a URI from Markdown. Only the Vault bridge may read bytes.
                    string kind = TargetType(target);
                    if (images.Count < 8 && InlineImages.Contains(kind))
                    {
                        var slot = new InlineUIContainer { Child = Label(raw) };
                        images.Add((target, slot));
                        Place(slot);
                    }
                    else if (kind is not ("" or "md"))
                    {
                        // PDF, audio, video and images beyond the inline budget open in the OS viewer.
                        Place(LinkTo("📎 " + TargetName(target),
                            () => IsSource(TargetName(target)) ? Follow(target) : OpenAttachment(target), look));
                    }
                    else
                    {
                        Place(LinkTo(LinkLabel(raw), () => Follow(target), look));
                        if (embeds.Count < 8)
                        {
                            var body = new Run { Foreground = Themed("MutedBrush") };
                            embeds.Add((target, body));
                            Place(body);
                        }
                    }
                }
                continue;
            }
            int soon = next < layout.Length ? layout[next].Start : text.Length;
            if (hidden < doc.Hidden.Length && doc.Hidden[hidden].Start <= at)
            {
                // Two delimiters can touch, with a link between their halves.
                at = Math.Min(doc.Hidden[hidden].End, soon);
                continue;
            }
            if (text[at] == '\n') { ++at; fresh = true; continue; }
            int end = text.IndexOf('\n', at);
            if (end < 0) end = text.Length;
            end = Math.Min(end, soon);
            foreach (var span in open) end = Math.Min(end, span.End);
            if (hidden < doc.Hidden.Length) end = Math.Min(end, doc.Hidden[hidden].Start);
            if (table < doc.Tables.Length && doc.Tables[table].Start > at) end = Math.Min(end, doc.Tables[table].Start);
            Write(text.AsSpan(at, end - at), look);
            at = end;
        }
        if (margin < 0) Begin(0);
        if (at < text.Length) { Flush(); style = default; Write(text.AsSpan(at), default); }
        Flush();
        FitPreview();
        var first = Preview.Blocks[0];
        // Decode sequentially and stop when the rendered document is no longer visible.
        bool Stale() => closed || serial != state.serial || previewState != state || Preview.Blocks.FirstOrDefault() != first;
        if (embeds.Count > 0 && current != null)
        {
            var targets = new JsonArray(embeds.Select(e => (JsonNode?)e.target).ToArray());
            var notes = await vault.Call<NoteEmbed[]>("noteEmbeds", new() { ["path"] = current.Path, ["targets"] = targets });
            if (Stale()) return;
            foreach (var (target, body) in embeds)
                if (notes.FirstOrDefault(n => n.Target == target) is { Text.Length: > 0 } note)
                    body.Text = "\n" + note.Text + (note.Truncated ? "…" : "") + "\n";
        }
        foreach (var (path, slot) in images)
        {
            if (Stale()) break;
            try
            {
                var result = await vault.Call<JsonElement>("image", new() { ["path"] = path });
                if (Stale()) break;
                double limit = Preview.ActualWidth > 0 ? Math.Clamp(Preview.ActualWidth - 8, 32, 480) : 280;
                ImageSource source;
                if (result.GetProperty("type").GetString() == "svg")
                {
                    // Direct2D draws static SVG only: no script, no external reference.
                    using var data = new MemoryStream(result.GetProperty("base64").GetBytesFromBase64(), writable: false);
                    using var input = data.AsRandomAccessStream();
                    var vector = new SvgImageSource { RasterizePixelWidth = limit * 2 };
                    if (await vector.SetSourceAsync(input) != SvgImageSourceLoadStatus.Success)
                        throw new InvalidDataException();
                    source = vector;
                }
                else
                {
                    using var bitmap = await Task.Run(() => DecodeThumbnail(result));
                    if (Stale()) break;
                    var raster = new SoftwareBitmapSource();
                    await raster.SetBitmapAsync(bitmap);
                    if (Stale()) { raster.Dispose(); break; }
                    source = raster;
                }
                if (Stale()) break;
                var picture = new Image { Source = source, Stretch = Stretch.Uniform, MaxHeight = 320, MaxWidth = limit };
                AutomationProperties.SetName(picture, path);
                slot.Child = picture;
            }
            catch (Exception e) when (e is not OutOfMemoryException)
            {
                if (Stale()) break;
                // Without a matching Windows codec, or above the inline size limit, the file
                // still opens in the OS viewer. A missing file keeps its original Markdown.
                try { await LocateAttachment(path); }
                catch (IOException) { continue; }
                if (Stale()) break;
                var link = new HyperlinkButton { Content = "📎 " + TargetName(path), Padding = new(2, 0, 2, 0) };
                link.Click += (_, _) => Guard(() => OpenAttachment(path));
                ToolTipService.SetToolTip(link, Tr("Open in default app"));
                slot.Child = link;
            }
        }
    }

    private Hyperlink LinkTo(string label, Func<Task> open, Look look)
    {
        var link = new Hyperlink { Foreground = Themed("JadeBrush") };
        link.Inlines.Add(Styled(label, look with { Accent = true }));
        link.Click += (_, _) => Guard(open);
        return link;
    }

    // Formats handed to a Windows decoder for inline display. HEIC, AVIF and WebP need
    // the matching Windows image extension; without it the attachment link remains.
    private static readonly HashSet<string> InlineImages = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif", "svg"];
    private static string TargetName(string target) => target.Split('|')[0].Split('#')[0].Split('/')[^1];
    private static string TargetType(string target)
    {
        string name = TargetName(target);
        int dot = name.LastIndexOf('.');
        return dot < 0 ? "" : name[(dot + 1)..].ToLowerInvariant();
    }

    // The core checks that the target is an attachment inside this Vault before
    // the OS opens it. Markdown never becomes a path or a URI on this side.
    private Task<AttachmentFile> LocateAttachment(string target) =>
        vault.Call<AttachmentFile>("attachmentFile", new() { ["path"] = target });
    private async Task OpenAttachment(string target)
    {
        var found = await LocateAttachment(target);
        var file = await Windows.Storage.StorageFile.GetFileFromPathAsync(found.File);
        if (!await Launcher.LaunchFileAsync(file))
            Message(Tr("No app can open “{0}”.", found.Path));
    }

    private static async Task<SoftwareBitmap> DecodeThumbnail(JsonElement result)
    {
        byte[] bytes = result.GetProperty("base64").GetBytesFromBase64();
        using var stream = new MemoryStream(bytes, writable: false);
        using var random = stream.AsRandomAccessStream();
        // The core matched the leading bytes with the extension. Windows picks the codec.
        var decoder = await BitmapDecoder.CreateAsync(random);
        uint width = decoder.PixelWidth, height = decoder.PixelHeight;
        if (width is 0 or > 8192 || height is 0 or > 8192 || (long)width * height > 16_000_000)
            throw new InvalidDataException();
        double factor = Math.Min(1, 960d / Math.Max(width, height));
        var scale = new BitmapTransform
        {
            ScaledWidth = Math.Max(1, (uint)(width * factor)),
            ScaledHeight = Math.Max(1, (uint)(height * factor))
        };
        return await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, scale,
            ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.DoNotColorManage);
    }

    private async Task Follow(string target)
    {
        var split = target.Split('|')[0].Split('#', 2);
        if (split[0] == "" && current != null) { await Open(current.Path, split.ElementAtOrDefault(1)); return; }
        var owner = vault;
        var options = await vault.Call<string[]>("resolve", new() { ["target"] = target });
        if (owner != vault) return;
        if (options.Length == 0)
        {
            // An HTML app or one of its source files opens in its own tab.
            if (await FollowSource(target)) return;
            // A link to a PDF, audio, video or image file opens in the OS viewer.
            if (TargetType(target) is not ("" or "md"))
            {
                try { await OpenAttachment(target); return; }
                catch (IOException) { }
            }
            var candidate = await owner.Call<System.Text.Json.JsonElement>("newLinkPath", new() { ["target"] = target });
            if (owner != vault) return;
            if (candidate.GetProperty("path").GetString() is { } pathToCreate)
            {
                await Navigate(async () =>
                {
                    if (!await Confirm(Tr("New note"), Label(Tr("Create “{0}”?", pathToCreate)), Tr("Create"))) return;
                    var note = await owner.Save(new Note(pathToCreate, "", ""));
                    RememberBack();
                    RevealFolder(ParentPath(pathToCreate));
                    LoadNote(note);
                    if (prefs.Mode == "read") ToggleReading();
                    await Refresh();
                    ScheduleSync();
                });
                return;
            }
            Message(Tr("Note not found: {0}", target));
            return;
        }
        string? path = options.Length == 1 ? options[0] : await Pick(Tr("Select a link target"), options);
        if (path is not null) await Open(path, split.ElementAtOrDefault(1));
    }

    private void CloseCompletions()
    {
        ++completionTicket;
        linkStart = -1;
        candidates = [];
        if (Completions != null) Completions.Visibility = Visibility.Collapsed;
    }
    // Start of the text typed after an open "[[", or -1 outside a link.
    private static int LinkQueryStart(string text, int caret)
    {
        if (caret < 2 || caret > text.Length) return -1;
        int bracket = text.LastIndexOf("[[", caret - 1, Math.Min(caret, 180), StringComparison.Ordinal);
        if (bracket < 0) return -1;
        return text.AsSpan(bracket + 2, caret - bracket - 2).IndexOfAny(['\n', ']', '[', '|']) >= 0 ? -1 : bracket + 2;
    }
    // The core ranks notes, aliases and headings of any note identically on every OS.
    private async Task<string[]> LinkCandidates(Vault owner, string text, int start, int caret)
    {
        var request = new JsonObject { ["query"] = text[start..caret], ["limit"] = 16 };
        if (current is { } note)
        {
            request["path"] = note.Path;
            // Headings of the edited note come from unsaved text. A very long note uses its saved copy.
            if (text.Length <= 200_000) request["text"] = text;
        }
        var found = await owner.Call<Candidate[]>("linkCandidates", request);
        return found.Select(c => c.Insert).ToArray();
    }
    private async void UpdateCompletions(string text, int caret)
    {
        int start = composing || Editor.FocusState == FocusState.Unfocused ? -1 : LinkQueryStart(text, caret);
        if (start < 0) { CloseCompletions(); return; }
        int ticket = ++completionTicket;
        var owner = vault;
        string[] found;
        try { found = await LinkCandidates(owner, text, start, caret); }
        catch (Exception e) when (e is IOException or InvalidOperationException) { found = []; }
        if (ticket != completionTicket || owner != vault || composing || closed) return;
        linkStart = start;
        candidates = found;
        var list = Completions ?? (ListView)FindName(nameof(Completions));
        list.ItemsSource = candidates;
        list.Visibility = Visible(candidates.Length > 0);
        if (candidates.Length > 0) list.SelectedIndex = 0;
    }
    private void Complete(string chosen)
    {
        int start = linkStart, end = Editor.TextDocument.Selection.StartPosition;
        CloseCompletions();
        var text = Source();
        if (start < 2 || end < start || text.Length < end || text[(start - 2)..start] != "[[") return;
        if (text.AsSpan(end).StartsWith("]]")) end += 2;
        Editor.TextDocument.Selection.SetRange(start, end);
        Insert(chosen + "]]");
    }
    private void CompleteLink(object sender, ItemClickEventArgs e) => Complete((string)e.ClickedItem);
    private void CompletionKey(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Escape) { CloseCompletions(); FocusEditor(); e.Handled = true; }
    }
    private int CharacterAt(Windows.Foundation.Point point)
    {
        var position = new Windows.Foundation.Point(point.X - Editor.Padding.Left,
            point.Y + (Scroller(Editor)?.VerticalOffset ?? 0) - Editor.Padding.Top);
        return Math.Clamp(Editor.TextDocument.GetRangeFromPoint(position, PointOptions.ClientCoordinates).StartPosition, 0, Snapshot().Length);
    }

    private void EditorPointer(object sender, PointerRoutedEventArgs e)
    {
        if (!CanEdit || !IsKeyDown(VirtualKey.Control) || parsedAt != serial || parsed == null) return;
        var point = e.GetCurrentPoint(Editor);
        if (!point.Properties.IsLeftButtonPressed) return;
        int at = CharacterAt(point.Position);
        if (parsed.Spans.FirstOrDefault(s => s.Kind == "tag" && s.Start <= at && at < s.End) is { } tag)
        {
            e.Handled = true;
            Find("tag:" + Snapshot()[tag.Start..tag.End]);
            return;
        }
        if (parsed.Links.FirstOrDefault(link => link.Start <= at && at < link.End) is not { } target) return;
        e.Handled = true;
        Guard(() => Follow(target.Target));
    }
    private void EditorKeys(object sender, KeyRoutedEventArgs e)
    {
        if (composing) return;
        if (candidates.Length > 0)
        {
            if (e.Key == VirtualKey.Escape) { CloseCompletions(); e.Handled = true; }
            if (e.Key is VirtualKey.Down or VirtualKey.Up)
            {
                Completions.SelectedIndex = (Completions.SelectedIndex + (e.Key == VirtualKey.Down ? 1 : -1) + candidates.Length) % candidates.Length;
                Completions.ScrollIntoView(Completions.SelectedItem);
                e.Handled = true;
            }
            if (e.Key is VirtualKey.Tab or VirtualKey.Enter && Completions.SelectedItem is string selected)
            { Complete(selected); e.Handled = true; }
        }
        else if (EditKey(e.Key)) e.Handled = true;
        else if (e.Key == VirtualKey.Enter && IsKeyDown(VirtualKey.Control) && parsedAt == serial && parsed != null)
        {
            int pos = Editor.TextDocument.Selection.StartPosition;
            if (parsed.Links.FirstOrDefault(l => l.Start <= pos && l.End >= pos) is { } link)
            { e.Handled = true; Guard(() => Follow(link.Target)); }
            else
            {
                var (first, last) = SelectedLines();
                if (parsed.Within(first, last).FirstOrDefault(s => s.Kind == "task") is { } task)
                {
                    e.Handled = true;
                    ToggleTask(task.Start, serial);
                }
            }
        }
    }

    private static bool IsKeyDown(VirtualKey key) =>
        (InputKeyboardSource.GetKeyStateForCurrentThread(key) & CoreVirtualKeyStates.Down) != 0;
}
