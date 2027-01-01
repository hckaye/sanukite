using System.Diagnostics;
using System.Text;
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
    private Candidate[] candidates = [];
    private (int Caret, long Serial) candidatesAt;
    private void ToggleReading()
    {
        if (sheetVisible) { Guard(ToggleSheet); return; }
        SelectMode(prefs.Mode == "read" ? EditingMode : "read");
    }
    // The view for writing that was used last.
    private string EditingMode => prefs.LastEditingMode switch
    {
        "source" => "source",
        "split" when Shell.ActualWidth > 640 => "split",
        _ => "live"
    };
    // A note without a text is there to be written.
    private void StartWriting()
    {
        if (prefs.Mode != "read" || sheetVisible) return;
        // The first note opens before the panels, which take the view as it then is.
        if (panelsReady) SelectMode(EditingMode, focus: false);
        else prefs.Mode = EditingMode;
    }
    private void ModeMenu(object sender, RoutedEventArgs e)
    {
        var menu = new MenuFlyout();
        if (sheetVisible)
        {
            if (sheet is not { Html: true } page) return;
            Choice(Tr("Preview"), !page.ShowSource, () => { if (page == sheet && page.ShowSource) Guard(ToggleSheet); });
            Choice(Tr("Source"), page.ShowSource, () => { if (page == sheet && !page.ShowSource) Guard(ToggleSheet); });
        }
        else foreach (string mode in new[] { "live", "source", "split", "read" })
            Choice(ModeName(mode), prefs.Mode == mode, () => SelectMode(mode));
        menu.ShowAt(ModeButton);

        void Choice(string title, bool chosen, Action run)
        {
            var item = new RadioMenuFlyoutItem { Text = title, IsChecked = chosen, GroupName = "mode" };
            item.Click += (_, _) => run();
            menu.Items.Add(item);
        }
    }
    private static string ModeName(string mode) => mode switch
    {
        "read" => Tr("Reading view"), "live" => Tr("Live preview"), "split" => Tr("Split view"), _ => Tr("Source")
    };
    private void SelectMode(string mode, bool focus = true)
    {
        if (composing || sheetVisible) return;
        if (mode == "split" && ready && PageArea.ActualWidth <= 620)
        {
            if (Shell.ActualWidth > 640) focused = true;
            else { Message(Tr("Not enough space for split view.")); return; }
        }
        if (mode == "read" && prefs.Mode is "live" or "source" or "split")
            prefs.LastEditingMode = prefs.Mode;
        // The line that is being read or written stays at its height on the page.
        var place = mode == prefs.Mode || !ready ? null : PlaceNow(prefs.Mode == "read");
        if (mode == "read") HideFind();
        prefs.Mode = mode;
        ApplyMode();
        if (place != null)
        {
            ReleaseHolds();
            ShowPlace(place.At, Aim.Below, Math.Max(0, place.Below));
        }
        if (Finding) ReplaceToggle.IsEnabled = mode != "read";
        // Only live preview has to be told which pictures are missing.
        if (ready && mode == "live" && parsedAt == serial) Guard(CheckLinks);
        if (ready) DrawNow();
        if (ready && focus) FocusEditor();
    }
    private void ApplyMode()
    {
        ModeIcon.Glyph = prefs.Mode switch { "read" => "\uE8F1", "live" => "\uE8FD", "split" => "\uE8A7", _ => "\uE70F" };
        if (prefs.Mode == "live" && InlineStyles == null) ConfigureInline();
        if (prefs.Mode is "read" or "split" && PreviewBox == null)
        {
            FindName(nameof(PreviewBox));
            ConfigureReader();
        }
        if (InlineStyles != null)
        {
            ClearLive();
            liveTables.Clear();
            InlineStyles.Visibility = Visible(prefs.Mode == "live");
        }
        if (Preview != null)
        {
            Preview.Blocks.Clear();
            PreviewAreas.Children.Clear();
            previewMarks.Clear();
            previewState = default;
        }
        Layout();
    }
    private void AddLink(object? sender = null, RoutedEventArgs? e = null)
    {
        if (!CanEdit) return;
        if (prefs.Mode == "read") ToggleReading();
        var selection = Editor.TextDocument.Selection;
        var text = Snapshot();
        var (from, to, name) = Bracketed(text, Math.Min(selection.StartPosition, text.Length), Math.Min(selection.EndPosition, text.Length));
        undoing = false;
        quiet = (-1, null);
        if (from == to)
        {
            // In a link that is there already its name can be chosen again.
            if (LinkQueryStart(text, from) < 0) Insert("[[");
            suggests = true;
            Schedule(syntax, 1);
            return;
        }
        bool linked = name.Length < to - from;
        selection.SetRange(from, to);
        Insert(linked ? name : "[[" + name + "]]");
        // The name stays selected, so that a second press takes the brackets away again.
        int start = from + (linked ? 0 : 2);
        selection.SetRange(start, start + name.Length);
        suggests = false;
    }
    // The range that gets the brackets of a link or loses them, and the name between them.
    private static (int From, int To, string Name) Bracketed(string text, int from, int to)
    {
        string name = text[from..to];
        if (from == to) return (from, to, name);
        if (name.Length > 4 && name.AsSpan().StartsWith("[[") && name.AsSpan().EndsWith("]]") && name.IndexOf("]]", StringComparison.Ordinal) == name.Length - 2)
            return (from, to, name[2..^2]);
        return from >= 2 && text.AsSpan(0, from).EndsWith("[[") && text.AsSpan(to).StartsWith("]]") ? (from - 2, to + 2, name) : (from, to, name);
    }
    private void AddTask(object sender, RoutedEventArgs e) => Format("tasks");

    private void Insert(string value)
    {
        if (composing || navigating || !ready || sheetVisible) return;
        if (prefs.Mode == "read") ToggleReading();
        var selection = Editor.TextDocument.Selection;
        var end = selection.StartPosition + value.Length;
        selection.SetText(TextSetOptions.None, value);
        selection.SetRange(end, end);
        FocusEditor();
        Keep(false, new(0, Aim.Caret));
    }
    // Goes to a place of the note in the view that is open, and shows it near the top.
    private void Jump(int offset, int length = 0)
    {
        if (composing) return;
        if (PanelOver) showNarrowRail = showNarrowDetails = false;
        Layout();
        FocusEditor();
        Editor.TextDocument.Selection.SetRange(offset, offset + length);
        UnfoldSoon(offset);
        ShowPlace(offset, Aim.At, 0.12);
        if (prefs.Mode != "read") return;
        Preview?.Focus(FocusState.Programmatic);
        ShowReadSelection();
    }

    private static TextBlock Label(string text) => new()
    {
        Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, Margin = new(3, 4, 3, 4)
    };

    // A tooltip says only what is not on the screen.
    private static void HintWhenCut(TextBlock label, FrameworkElement on, string text)
    {
        ToolTipService.SetToolTip(on, null);
        label.IsTextTrimmedChanged += (_, _) => ToolTipService.SetToolTip(on, label.IsTextTrimmed ? text : null);
    }
    private void LinkButton(StackPanel area, string text, Func<Task> target, int indent = 0, string? hint = null)
    {
        var label = new TextBlock { Text = text, TextTrimming = TextTrimming.CharacterEllipsis, FontSize = 13 };
        var button = ToolButton(label, hint ?? text, target);
        if (hint == null || hint == text) HintWhenCut(label, button, text);
        button.HorizontalAlignment = HorizontalAlignment.Stretch;
        button.HorizontalContentAlignment = HorizontalAlignment.Left;
        button.Margin = new(indent, 0, 0, 0);
        area.Children.Add(button);
    }
    private int backlinksTicket;
    private (Vault? Vault, string? Path) referencesFor;
    private Match[] displayedBacklinks = [];
    private string? moreBacklinks;
    private async Task UpdateBacklinks()
    {
        var owner = vault;
        int ticket = ++backlinksTicket;
        string? path = current is { Version.Length: > 0 } ? current.Path : null;
        if (referencesFor != (owner, path))
        {
            referencesFor = (owner, path);
            displayedBacklinks = [];
            moreBacklinks = null;
            References.Children.Clear();
            ReferenceTitle.Text = Tr("Backlinks");
            ClearMentions();
        }
        if (path == null)
        {
            if (References.Children.Count == 0) ShowBacklinks(new([], null, 0));
            return;
        }
        if (Mentions.IsExpanded && Inspector.Visibility == Visibility.Visible) Guard(() => LoadMentions());
        // Pages that were already opened stay open when the index changes.
        var page = await LinkedMentions(owner, path, "", Math.Max(BacklinkPage, displayedBacklinks.Length));
        if (ticket != backlinksTicket || vault != owner || current?.Path != path) return;
        ReferenceTitle.Text = Tr("Backlinks ({0})", page.Notes);
        if (displayedBacklinks.SequenceEqual(page.Items) && moreBacklinks == page.Next && References.Children.Count > 0) return;
        References.Children.Clear();
        displayedBacklinks = [];
        ShowBacklinks(page);
    }

    private const int BacklinkPage = 30;
    private static Task<MentionPage> LinkedMentions(Vault owner, string path, string cursor, int limit) =>
        owner.Call<MentionPage>("linkedMentions", new() { ["path"] = path, ["cursor"] = cursor, ["limit"] = limit });

    // The sentences of one note follow its name.
    private void ShowBacklinks(MentionPage page)
    {
        string? note = displayedBacklinks.LastOrDefault()?.Path;
        foreach (var hit in page.Items)
        {
            if (hit.Path != note)
            {
                note = hit.Path;
                LinkButton(References, NoteTitle(hit.Path), () => Open(hit.Path), hint: PlainPath(hit.Path));
            }
            var words = Sentence(hit.Lead, hit.Name, hit.Tail, 4);
            var row = ToolButton(words, hit.Snippet, () => Open(hit.Path, query: hit.MatchText, hit: hit));
            HintWhenCut(words, row, hit.Snippet);
            row.HorizontalAlignment = HorizontalAlignment.Stretch;
            row.HorizontalContentAlignment = HorizontalAlignment.Left;
            row.Margin = new(10, 0, 0, 0);
            References.Children.Add(row);
        }
        displayedBacklinks = [.. displayedBacklinks, .. page.Items];
        moreBacklinks = page.Next;
        if (displayedBacklinks.Length == 0) References.Children.Add(EmptyHint(Tr("Notes that link to this one appear here.")));
        if (page.Next == null) return;
        Button more = null!;
        more = ToolButton(Tr("Show more"), Tr("Show more"), async () =>
        {
            var (owner, path, ticket) = (vault, current?.Path, backlinksTicket);
            if (path == null || moreBacklinks is not { } cursor) return;
            var next = await LinkedMentions(owner, path, cursor, BacklinkPage);
            if (ticket != backlinksTicket || owner != vault || current?.Path != path || cursor != moreBacklinks) return;
            References.Children.Remove(more);
            ShowBacklinks(next);
        });
        References.Children.Add(more);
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
            if (page.Items.Length == 0) MentionList.Children.Add(EmptyHint(Tr("Notes that name this one without a link appear here.")));
            foreach (var hit in page.Items)
            {
                var row = SearchRow(hit);
                var title = new TextBlock { FontSize = 13, TextTrimming = TextTrimming.CharacterEllipsis };
                title.Inlines.Add(new Run { Text = row.Title });
                title.Inlines.Add(new Run { Text = row.Place, FontSize = 12, Foreground = Themed("MutedBrush") });
                var words = Sentence(row.Lead, row.Found, row.Tail, 3);
                words.Foreground = Themed("MutedBrush");
                var body = new StackPanel { Spacing = 2 };
                body.Children.Add(title);
                body.Children.Add(words);
                var button = ToolButton(body, row.ToString(), () => Open(hit.Path, query: hit.MatchText, hit: hit));
                HintWhenCut(words, button, hit.Snippet);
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

    // The looks of the texts that were on the page, and of the one that comes next.
    private readonly List<(string Path, string Text, Parsed Looks)> knownLooks = [];
    private (string Path, string Text, Task<Parsed> Reading)? ahead;
    private const int MostLooks = 12, LongestLooks = 300_000, LooksWait = 150;
    private void KeepLooks(string path, string text, Parsed looks)
    {
        knownLooks.RemoveAll(known => known.Path == path);
        knownLooks.Add((path, text, looks));
        while (knownLooks.Count > MostLooks || knownLooks.Count > 1 && knownLooks.Sum(known => (long)known.Text.Length) > LongestLooks) knownLooks.RemoveAt(0);
    }
    private Parsed? KnownLooks(string path, string text) =>
        knownLooks.FindIndex(known => known.Path == path && known.Text == text) is >= 0 and var index ? knownLooks[index].Looks : null;
    // The page before stays until a note can come with its looks, but not for long.
    private async Task<Note> WithLooks(Note note)
    {
        if (!panelsReady || prefs.Mode == "source" || KnownLooks(note.Path, note.Text) != null) return note;
        var (owner, reading) = (vault, vault.Parse(note.Text, note.Path));
        ahead = (note.Path, note.Text, reading);
        if (await Task.WhenAny(reading, Task.Delay(LooksWait)) == reading && reading.IsCompletedSuccessfully && owner == vault)
        {
            KeepLooks(note.Path, note.Text, await reading);
            ahead = null;
        }
        return note;
    }
    // When the page got another text or another view.
    private long turnedAt = -10_000;
    private bool JustTurned => Environment.TickCount64 - turnedAt < 300;
    // Draws the looks at once where they are known, so that nobody sees the signs of Markdown first.
    private void DrawNow()
    {
        turnedAt = Environment.TickCount64;
        if (panelsReady && !composing && !sheetVisible && current is { } note && prefs.Mode != "source" &&
            (parsedAt == serial && parsed != null || KnownLooks(note.Path, Snapshot()) != null))
        {
            KeepHolds();
            Panes.UpdateLayout();
            Guard(Render);
            if (prefs.Mode != "live") { Panes.UpdateLayout(); KeepHolds(); }
        }
        Schedule(syntax, 5);
    }

    private async Task Render()
    {
        if (!ready || composing || current is null) return;
        EnsurePanels();
        long tick = serial;
        var text = Snapshot();
        int caret = Math.Clamp(Editor.TextDocument.Selection.StartPosition, 0, text.Length);
        CountSoon();
        if (Finding) Locate(0, select: false);
        Guard(() => UpdateCompletions(text, caret));
        if (parsedAt != tick || parsed == null)
        {
            var result = KnownLooks(current.Path, text) ?? await ParseNow(text, tick);
            if (result == null || tick != serial || parsedAt == tick || composing || closed) return;
            parsed = result;
            parsedAt = tick;
            // The looks know better than the text alone whether a name is written in code.
            caret = Math.Clamp(Editor.TextDocument.Selection.StartPosition, 0, text.Length);
            if (TypedStart(text, caret) is > 0 and var name && CodeAt(text, name - 1) != InCode(text, name - 1, tick))
                Guard(() => UpdateCompletions(text, caret));
            folds = FoldsOf(text, parsed);
            if (unfolding is { } hidden)
            {
                unfolding = null;
                if (hidden.Serial == tick) Unfold(hidden.Place);
            }
            ShowOutline(parsed.Headings);
            ShowLinks(parsed.Links);
        }
        long drawing = Stopwatch.GetTimestamp();
        if (prefs.Mode == "live")
        {
            DrawInline(text, parsed);
            lookTook = parseTook + Stopwatch.GetElapsedTime(drawing).TotalMilliseconds;
        }
        else if (prefs.Mode is "split" or "read") await DrawPreview(text, parsed);
        // What can be read is known only now.
        if (Finding && prefs.Mode == "read" && tick == serial) Locate(0, select: false);
        MarkFoundSoon();
    }

    // One parse at a time, away from the window. Whoever comes while an older text is read waits for
    // it and then asks for the text as it is now, if it is still the one on the screen.
    private async Task<Parsed?> ParseNow(string text, long tick)
    {
        while (parsing is { } older && parsingAt != tick)
        {
            // Its own caller tells what went wrong.
            try { await older; }
            catch (Exception) { }
            if (parsing == older) parsing = null;
            if (tick != serial || closed) return null;
        }
        if (parsing == null)
        {
            if (current is not { } note) return null;
            parsingAt = tick;
            parsingSince = Stopwatch.GetTimestamp();
            parsing = ahead is var (path, words, reading) && path == note.Path && words == text ? reading : vault.Parse(text, note.Path);
            ahead = null;
        }
        var mine = parsing;
        try
        {
            var result = await mine;
            if (parsingAt == tick) parseTook = Stopwatch.GetElapsedTime(parsingSince).TotalMilliseconds;
            return result;
        }
        finally { if (parsing == mine) parsing = null; }
    }
    // What the last parse took, and the same with the drawing of the lines.
    private double parseTook, lookTook;
    private long parsingSince;

    // How long the looks wait after a key. In a note of usual size, up to about 100 KB, they follow at
    // once. In a larger one the wait grows with the work, so that the writing has the computer for itself.
    private static int LookDelay(double took) => took < 120 ? 10 : (int)Math.Min(took * 2, 1000);
    private void LookSoon()
    {
        // The page of the split view is drawn as a whole, once the writing rests.
        if (prefs.Mode != "live" || sheetVisible) { Schedule(syntax, 180); return; }
        // Steady writing does not put them off.
        int wait = LookDelay(lookTook);
        if (!syntax.IsEnabled || syntax.Interval.TotalMilliseconds > wait) Schedule(syntax, wait);
    }

    // RichEditBox.CharacterFormat changes are undoable. Use the native document
    // solely for measurement and keep all display runs out of the edit history.
    private void ConfigureInline()
    {
        FindName(nameof(InlineStyles));
        void Invalidate(bool render)
        {
            if (prefs.Mode != "live") return;
            ClearLive();
            if (render && ready && !composing && !injecting) Schedule(syntax, JustTurned ? 1 : 70);
        }
        Editor.SizeChanged += (_, _) => Invalidate(true);
        if (Scroller(Editor) is { } view)
            view.ViewChanged += (_, args) =>
            {
                // While someone scrolls, the lines move before this is told. A page that moved at
                // once, as below the caret, takes its lines along.
                if (args.IsIntermediate) Invalidate(false);
                else if (prefs.Mode == "live")
                {
                    FollowScroll();
                    if (ready && !composing && !injecting) Schedule(syntax, JustTurned ? 1 : 70);
                }
                PlaceCompletions();
            };
        Editor.TextCompositionEnded += (_, _) => { if (prefs.Mode == "live" && ready) LookSoon(); };
        Editor.TextChanging += (_, args) =>
        {
            if (!args.IsContentChanging || prefs.Mode != "live") return;
            if (injecting) Invalidate(false);
            else FollowSoon();
        };
        Editor.SelectionChanged += (_, _) =>
        {
            CountSelection();
            if (prefs.Mode != "live" || injecting || composing || !ready) return;
            if (parsedAt != serial || parsed == null) { FollowSoon(); return; }
            // The marks appear at once where the caret goes. The rest of the line keeps its look.
            var active = SelectedLines();
            Reveal(active.start, active.end);
            ShowActive(active, parsed);
            Schedule(syntax, 65);
        };
        // The text under a click moves once its line shows the source, so the caret goes to
        // the character that was drawn there. A drag or a double click selects as usual.
        Editor.Tapped += (_, _) =>
        {
            if (landing is not { } at || prefs.Mode != "live" || composing || at.Serial != serial) return;
            landing = null;
            Editor.TextDocument.Selection.SetRange(at.Position, at.Position);
        };
    }
    private (int Position, long Serial)? landing;

    // Hidden lines keep their layout until the next drawing: a click still has to find its character.
    private void Reveal(int start, int end)
    {
        foreach (var child in InlineStyles.Children)
            if (child is Grid { Tag: DrawnLine line } && line.Start <= end && line.End >= start)
            {
                child.Opacity = 0;
                child.IsHitTestVisible = false;
            }
    }

    // What is drawn at a place of the text control, and the place inside it.
    private (DrawnLine Line, Windows.Foundation.Point Place)? DrawnAt(Windows.Foundation.Point point)
    {
        if (prefs.Mode != "live" || InlineStyles == null) return null;
        var at = Editor.TransformToVisual(InlineStyles).TransformPoint(point);
        foreach (var child in InlineStyles.Children)
        {
            if (child is not Grid { Tag: DrawnLine line } box) continue;
            double top = Canvas.GetTop(box);
            if (at.Y >= top && at.Y < top + box.Height) return (line, new(at.X - Canvas.GetLeft(box), at.Y - top));
        }
        return null;
    }
    private int? DrawnCharacterAt(Windows.Foundation.Point point) =>
        DrawnAt(point) is var (line, place) ? line.SourceAt(place) : null;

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
        ForgetActive();
        ClearArrows();
        List<LiveTable> known = [.. liveTables];
        liveTables.Clear();
        wantedFormulas.Clear();
        // Lines that look as before stay where they are, so a key costs only what it changed.
        keptLines.Clear();
        foreach (var box in InlineStyles.Children.OfType<Grid>().ToArray())
        {
            if (box is not { Tag: DrawnWords { Look.Length: > 0 } words }) { InlineStyles.Children.Remove(box); continue; }
            if (!keptLines.TryGetValue(words.Look, out var alike)) keptLines[words.Look] = alike = new();
            alike.Enqueue(box);
        }
        try { DrawLines(text, parsed, known); }
        finally
        {
            foreach (var box in keptLines.Values.SelectMany(alike => alike)) InlineStyles.Children.Remove(box);
            keptLines.Clear();
        }
    }
    private readonly Dictionary<string, Queue<Grid>> keptLines = [];
    // What every line on the page has in common.
    private string pageLook = "";

    private void DrawLines(string text, Parsed parsed, List<LiveTable> known)
    {
        if (composing || text.Length == 0 || Editor.ActualWidth < 40 || Editor.ActualHeight < 20) { ClearFrames(); return; }
        var doc = Editor.TextDocument;
        var active = SelectedLines();
        var page = LivePage();
        if (page.Height <= 0 || page.Width <= 0) { ClearFrames(); return; }
        pageLook = string.Join('\n', prefs.Font, prefs.CodeFont, Editor.FontSize, prefs.LineSpacing, prefs.WrapLines, page.Width,
            Shell.ActualTheme, new Windows.UI.ViewManagement.AccessibilitySettings().HighContrast);
        const PointOptions client = PointOptions.ClientCoordinates;
        int first = doc.GetRangeFromPoint(new(0, page.Scroll), client).StartPosition;
        int last = Math.Min(text.Length, doc.GetRangeFromPoint(new(page.Width, page.Scroll + page.Height), client).EndPosition);
        if (last <= first || first < 0) { ClearFrames(); return; }
        InlineStyles.Clip = new() { Rect = new(page.Origin.X - Editor.Padding.Left, page.Origin.Y - Editor.Padding.Top, Editor.ActualWidth, Editor.ActualHeight) };
        first = LineStart(text, first);
        var near = parsed with
        {
            Links = parsed.Links.Where(l => l.Start < last && l.End > first).ToArray(),
            Layout = parsed.Layout.Where(s => s.Start < last && s.End > first).ToArray(),
            Hidden = parsed.Hidden.Where(h => h.Start < last && h.End > first).ToArray(),
            Tables = parsed.Tables.Where(t => t.Start < last && t.End > first).ToArray(),
            Math = parsed.Math.Where(m => m.Start < last && m.End > first).ToArray(),
            Embeds = parsed.Embeds.Where(e => e.Start < last && e.End > first).ToArray(),
            Entities = parsed.Entities.Where(e => e.Start < last && e.End > first).ToArray()
        };
        liveClosed = [.. folds.Where(fold => IsClosed(fold, reading: false))];
        DrawFrames(text, near, page);
        int refused = -1, drawn = 0;
        for (int start = first, end; start < last && drawn < 120; start = end + 1)
        {
            end = LineEnd(text, start);
            if (end == start) continue;
            if (ClosedAt(start) is { } fold && fold.Start != refused)
            {
                if (CoverFold(text, near, fold, first, page)) { end = fold.Last; ++drawn; continue; }
                refused = fold.Start;
            }
            // A block that holds what someone searches for shows its source, where it is marked.
            if (BlockAt(text, near, start, end) is { } block && block.Start != refused && (block.Start > active.end || block.End < active.start) &&
                !Found(block.Start, block.End))
            {
                if (DrawBlock(text, near, block, first, page, known)) { end = block.End; ++drawn; continue; }
                refused = block.Start;
            }
            if (end - start <= 8000 && (start > active.end || end < active.start) && DrawWords(text, near, start, end, page)) ++drawn;
        }
        ShowActive(active, parsed);
        DrawArrows(first, last, page);
        AskFormulas(page.Width);
    }
    // What makes a drawn line look as it does, or nothing where a picture of a formula is in it.
    private string LineLook(string words, int start, List<Piece> pieces, IEnumerable<Span> spans, Link[] links, params double[] places)
    {
        if (pieces.Any(p => p.Math != null)) return "";
        var look = new StringBuilder(words, words.Length * 2 + 200).Append('\n').Append(pageLook);
        foreach (double place in places) look.Append('\n').Append(Math.Round(place, 1));
        foreach (var span in spans) if (IsCallout(span) || span.Kind == "block") look.Append('\n').Append(span.Kind);
        foreach (var piece in pieces)
        {
            look.Append('\n').Append(piece.Start - start).Append(' ').Append(piece.Look.Signs).Append(piece.Look.Tone);
            if (piece.Added) look.Append('+');
            if (piece.Link && links.FirstOrDefault(l => l.Start <= piece.Start && piece.Start < l.End) is { } link && missing.Contains(link.Target)) look.Append('-');
        }
        return look.ToString();
    }

    private bool DrawWords(string text, Parsed near, int start, int end, LiveSheet page)
    {
        var doc = Editor.TextDocument;
        double width = page.Width;
        var pieces = LivePieces(text, near, start, end, formula => FittingFormula(formula, width, page) != null, absent);
        if (pieces.Count == 0 || pieces.Any(piece => LongLines.Data(text, piece.Start + piece.Skip, Math.Min(end, piece.Start + piece.Skip + piece.Text.Length)) != null)) return false;
        doc.GetRange(start, start + 1).GetRect(OnPage, out var top, out _);
        doc.GetRange(end - 1, end).GetRect(OnPage, out var bottom, out _);
        doc.GetRange(pieces[0].Start, pieces[0].Start + 1).GetRect(OnPage, out var head, out _);
        double tall = bottom.Bottom - top.Y;
        if (top.Height <= 0 || tall < top.Height - 1 || Math.Abs(head.Y - top.Y) > top.Height / 2) return false;
        var spans = near.Layout.Where(s => s.Start < end && s.End > start).ToList();
        string looks = LineLook(text[start..end], start, pieces, spans, near.Links, tall, head.X, prefs.WrapLines ? 0 : bottom.Right);
        if (keptLines.TryGetValue(looks, out var alike) && alike.TryDequeue(out var kept))
        {
            var same = (DrawnLine)kept.Tag;
            (same.Start, same.Top) = (start, top.Y);
            kept.Opacity = 1;
            kept.IsHitTestVisible = true;
            Canvas.SetLeft(kept, page.Origin.X - page.Aside);
            Canvas.SetTop(kept, page.Origin.Y + top.Y - page.Scroll);
            return true;
        }
        // The whole line is drawn as one text, so nothing is left where a delimiter was.
        var view = new RichTextBlock
        {
            FontFamily = Editor.FontFamily, FontSize = Editor.FontSize, Foreground = Editor.Foreground,
            IsTextSelectionEnabled = false, IsHitTestVisible = false, TextWrapping = Editor.TextWrapping
        };
        if (prefs.WrapLines) view.Width = width;
        var line = new DrawnWords(start, text[start..end], top.Y, view) { Look = looks };
        var rich = new Paragraph
        {
            TextIndent = Math.Max(0, head.X), LineStackingStrategy = LineStackingStrategy.BlockLineHeight,
            LineHeight = tall / Math.Max(1, Math.Round(tall / top.Height))
        };
        var marks = new List<(Inline First, Inline Last)>();
        bool marked = false;
        foreach (var piece in pieces)
        {
            var item = LiveItem(piece, near.Links, page);
            line.Parts.Add((item, piece.Start - start + piece.Skip, piece.Added ? 0 : piece.Source > 0 ? piece.Source : piece.Text.Length > 0 ? piece.Text.Length : end - start));
            rich.Inlines.Add(item);
            if (piece.Look.Mark) AddMark(marks, item, marked);
            marked = piece.Look.Mark;
        }
        view.Blocks.Add(rich);
        // Bold and code can be wider than their source. Close up the letters a little before
        // giving up. A line that needs more rows than its source stays as it is written.
        bool Fits(int spacing)
        {
            view.CharacterSpacing = spacing;
            view.Measure(new(prefs.WrapLines ? width : double.PositiveInfinity, double.PositiveInfinity));
            return view.DesiredSize.Height <= tall + 1;
        }
        if (!Fits(0) && !Fits(-15) && !Fits(-30))
        {
            if (!spans.Any(s => s.Kind == "block")) return false;
            // A line of code keeps at least its colours, in the font of its source.
            foreach (var (item, _, _) in line.Parts) if (item is Run) item.FontFamily = Editor.FontFamily;
            if (!Fits(0) && !Fits(-15)) return false;
        }
        // A line that does not wrap is as wide as its text, and its source stays hidden behind it.
        double across = prefs.WrapLines ? width : Math.Max(width, Math.Max(bottom.Right, view.DesiredSize.Width));
        line.Shift = Settle(view, start, top.Y);
        AutomationProperties.SetAccessibilityView(view, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        var box = new Grid { Width = across, Height = tall };
        AddGround(box, spans);
        if (marks.Count > 0) box.Children.Add(MarkArea(view, marks).Area);
        box.Children.Add(new Border { Child = view, IsHitTestVisible = false });
        if (pieces.FirstOrDefault(p => p.Task) is { } task)
        {
            int marker = text.IndexOf('[', task.Start) - start;
            var hit = TaskHit(() => parsedAt == serial ? line.Start + marker : -1, rich.LineHeight);
            hit.Margin = new(Math.Max(0, head.X), 0, 0, 0);
            box.Children.Add(hit);
        }
        PutLine(box, line, page);
        return true;
    }

    // The place of a box that a tap ticks. `marker` tells where the box stands in the text now, or -1.
    private Border TaskHit(Func<int> marker, double height)
    {
        var hit = new Border
        {
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top,
            Width = Editor.FontSize * 1.5, Height = height
        };
        hit.Tapped += (_, e) =>
        {
            e.Handled = true;
            if (marker() is >= 0 and var at) ToggleTask(at, serial);
        };
        ToolTipService.SetToolTip(hit, Tr("Toggle task") + "   Ctrl+Enter");
        return hit;
    }

    // Skip counts the signs before the words, as those of an embedded picture. Added words stand
    // nowhere in the note. Source is how many letters the words take there, where that is not their own number.
    private sealed record Piece(int Start, string Text, Look Look, bool Link, bool Task, Formula? Math = null, int Skip = 0, bool Added = false, int Source = 0);

    // The styles that change how a line of live preview looks.
    private static bool Shown(Span span) => Parsed.Inline(span) || span.Kind is "block" or "bullet" or "footnote" or "callout-title" or "properties" or "property" ||
        span.Kind.StartsWith("code-");

    // What live preview draws for one line. Empty when the line looks the same as its source.
    // The delimiters of a table stay visible. `fits` tells whether a formula between words can be
    // drawn. The others stay as they are written.
    private static List<Piece> LivePieces(string text, Parsed parsed, int start, int end, Func<Formula, bool>? fits = null, HashSet<string>? absent = null)
    {
        var pieces = new List<Piece>();
        var spans = parsed.Layout.Where(s => s.Start < end && s.End > start).ToList();
        bool table = parsed.Tables.Any(t => t.Start < end && t.End > start);
        bool block = spans.Any(s => s.Kind == "block"), title = spans.Any(s => s.Kind == "callout-title"), quote = spans.Any(s => s.Kind == "quote"),
            properties = spans.Any(s => s.Kind == "properties");
        Formula[] math = fits == null || table || block ? [] : [.. parsed.Math.Where(m => !m.Alone && m.Start >= start && m.End <= end && fits(m))];
        var styles = spans.Where(s => Shown(s) || IsCallout(s)).ToList();
        // The backslash before a sign that stands for itself.
        bool Escapes(Part part, int from) => part.End - Math.Max(from, part.Start) == 1 && text[part.End - 1] == '\\';
        Entity[] signs = table ? [] : [.. parsed.Entities.Where(e => e.Start >= start && e.End <= end)];
        if (styles.Count == 0 && math.Length == 0 && signs.Length == 0 && (table || !parsed.Hidden.Any(h => h.Start >= start && h.End <= end && Escapes(h, start)))) return pieces;
        int at = start;
        // The spaces of code have the width of its letters.
        while (at < end && (block ? quote && " >".Contains(text[at]) : " \t>".Contains(text[at]))) ++at;
        if (quote)
        {
            // The space that the marks took stays free and sets the quote off.
            int marks = text.AsSpan(start, at - start).LastIndexOf('>') + 1;
            if (marks > 0) at = Math.Min(at, start + marks + 1);
        }
        // Delimiters that touch are one part, also with the marks of a quote in front of them.
        bool Inside(int place) => styles.Any(s => s.Kind is not ("quote" or "task" or "bullet") && !IsCallout(s) && s.Start <= place && place < s.End);
        var hidden = table ? [] : parsed.Hidden.Where(h => h.Start < end && h.End > at &&
            (block || title || properties || Escapes(h, at) || Inside(Math.Max(at, h.Start)) && Inside(h.End - 1))).ToArray();
        while (at < end)
        {
            if (hidden.FirstOrDefault(h => h.Start <= at && h.End > at) is { } gone) { at = gone.End; continue; }
            if (math.FirstOrDefault(m => m.Start == at) is { } formula)
            {
                var around = new Look() with { Mark = styles.Any(s => s.Kind == "mark" && s.Start <= at && s.End > at) };
                pieces.Add(new(at, text[at..formula.End], around, false, false, formula));
                at = formula.End;
                continue;
            }
            var open = styles.Where(s => s.Start <= at && s.End > at).ToList();
            var task = styles.FirstOrDefault(s => s.Kind == "task" && MarkerStart(text, s.Start) == at);
            if (task != null)
            {
                pieces.Add(new(at, text[task.Start..task.End], default, false, true));
                at = task.End;
                continue;
            }
            var look = Look.Of(open);
            if (open.FirstOrDefault(s => s.Kind == "bullet" && s.Start == at) is { } bullet)
            {
                pieces.Add(new(at, "•", look, false, false));
                at = bullet.End;
                continue;
            }
            bool link = open.Any(s => s.Kind == "link");
            if (link || open.Any(s => s.Kind == "tag")) look = look with { Accent = true };
            if (signs.FirstOrDefault(e => e.Start == at) is { } sign)
            {
                pieces.Add(new(at, sign.Text, look, link, false, Source: sign.End - at));
                at = sign.End;
                continue;
            }
            // An embedded note or picture stands as its name.
            if (!table && parsed.Embeds.FirstOrDefault(e => e.Start == at && e.End <= end) is { } embed)
            {
                pieces.Add(new(at, EmbedName(text, embed, parsed), look with { Accent = true }, true, false, Skip: embed.Name.Start - at,
                    Source: embed.Name.End - embed.Name.Start));
                if (absent != null && parsed.Links.FirstOrDefault(l => l.Start == at) is { } lost && absent.Contains(lost.Target))
                    pieces.Add(new(embed.End, "  " + Tr("Image not found."), new Look() with { Muted = true }, false, false, Added: true));
                at = embed.End;
                continue;
            }
            int next = end;
            foreach (var span in styles)
            {
                int from = span.Kind == "task" ? MarkerStart(text, span.Start) : span.Start;
                if (from > at) next = Math.Min(next, from);
                if (span.End > at) next = Math.Min(next, span.End);
            }
            foreach (var part in hidden) if (part.Start > at) next = Math.Min(next, part.Start);
            foreach (var part in math) if (part.Start > at) next = Math.Min(next, part.Start);
            foreach (var part in signs) if (part.Start > at) next = Math.Min(next, part.Start);
            string words = text[at..next];
            pieces.Add(new(at, open.Any(s => s.Kind == "titlecase" && s.Start == at) ? Capital(words) : words, look, link, false));
            at = next;
        }
        // The marks of a quote and the fences of code are hidden also where nothing else stands.
        if (pieces.Count == 0 && (quote || block || properties)) pieces.Add(new(start, "", default, false, false));
        return properties && hidden.Length == 0 && pieces.All(p => p.Look == default && p.Text != "•") ? [] : pieces;
    }

    // A picture that is written into the note itself has no file. Its kind is its name.
    private static string EmbedName(string text, Embed embed, Parsed doc)
    {
        int address = text.IndexOf("](data:", embed.Start, embed.End - embed.Start, StringComparison.OrdinalIgnoreCase) + 7;
        if (address < 7 || embed.Name.Start < address) return Spelled(text, doc.Entities, embed.Name.Start, embed.Name.End);
        int kind = text.AsSpan(address, embed.End - address).IndexOfAny(";,)");
        return kind > 0 ? text[address..(address + Math.Min(kind, 60))] : "data";
    }

    // A part of the source with the characters in place of their names.
    private static string Spelled(string text, ReadOnlySpan<Entity> names, int from, int to)
    {
        var words = new StringBuilder();
        foreach (var name in names)
        {
            if (name.Start < from) continue;
            if (name.End > to) break;
            words.Append(text, from, name.Start - from).Append(name.Text);
            from = name.End;
        }
        return words.Append(text, from, to - from).ToString();
    }

    private Run LiveRun(Piece piece, Link[] links)
    {
        var run = Styled(piece.Text, piece.Look);
        // A heading has to fit the height of its source line.
        if (piece.Look.Heading > 0)
        {
            run.FontSize = Editor.FontSize * (piece.Look.Heading == 1 ? 1.13 : 1.04);
            run.FontWeight = FontWeights.Bold;
        }
        return piece.Link ? AsLink(run, links.FirstOrDefault(l => l.Start <= piece.Start && piece.Start < l.End)?.Target) : run;
    }
    private Run LinkRun(string text, Look look, string? target) => AsLink(Styled(text, look), target);
    private Run AsLink(Run run, string? target)
    {
        run.TextDecorations |= Windows.UI.Text.TextDecorations.Underline;
        if (target != null && missing.Contains(target)) run.Foreground = Themed("MutedBrush");
        return run;
    }

    private void ToggleTask(int marker, long tick)
    {
        if (composing || navigating || Editor.IsReadOnly || tick != serial) return;
        var doc = Editor.TextDocument;
        doc.GetRange(marker, marker + 3).GetText(TextGetOptions.None, out string raw);
        if (raw is not ("[x]" or "[X]" or "[ ]")) return;
        doc.GetRange(marker + 1, marker + 2).SetText(TextSetOptions.None, raw == "[ ]" ? "x" : " ");
        // The reading view hides the text control, which may then not tell that it changed.
        if (tick == serial) Edited();
        FocusEditor();
    }
    // A box of the reading view changes in place. The text keeps its length, so the rest of the
    // page still fits, and the page does not jump.
    private void TickPreview(Run mark, int marker)
    {
        long tick = serial;
        if (previewState.Serial != tick) return;
        bool finished = previewDone == previewState;
        ToggleTask(marker, tick);
        if (tick == serial || !finished) return;
        mark.Text = TaskMark(mark.Text == TaskMark("[ ]").Text ? "[x]" : "[ ]").Text;
        previewDone = previewState = previewState with { Serial = serial };
    }
    private Hyperlink TaskBox(string raw, int marker)
    {
        var mark = TaskMark(raw);
        var box = new Hyperlink { Foreground = Themed("JadeBrush"), UnderlineStyle = UnderlineStyle.None };
        box.Inlines.Add(mark);
        void Say() => AutomationProperties.SetName(box, mark.Text == TaskMark("[ ]").Text ? Tr("Task to do") : Tr("Task done"));
        Say();
        box.Click += (_, _) => { TickPreview(mark, marker); Say(); };
        return box;
    }

    // The box of a task takes the place of the list marker too.
    private static int MarkerStart(string text, int start) =>
        start >= 2 && text[start-1] == ' ' && "-*+".Contains(text[start-2]) ? start - 2 : start;

    private Run TaskMark(string raw) => new()
    {
        Text = raw.Contains(' ') ? "☐" : "☑\uFE0E", FontFamily = new FontFamily("Segoe UI Symbol"), Foreground = Themed("JadeBrush")
    };

    private static bool IsCallout(Span span) => span.Kind.StartsWith("callout-") && span.Kind != "callout-title";

    // How a piece of text looks when every span around it is taken together.
    private readonly record struct Look(int Heading, bool Bold, bool Italic, bool Strike, bool Code, bool Accent, bool Muted, bool Small, string? Tone, bool Mark, bool Underline)
    {
        // All of it but the tone, as one number.
        public int Signs => Heading | (Bold ? 8 : 0) | (Italic ? 16 : 0) | (Strike ? 32 : 0) | (Code ? 64 : 0) |
            (Accent ? 128 : 0) | (Muted ? 256 : 0) | (Small ? 512 : 0) | (Mark ? 1024 : 0) | (Underline ? 2048 : 0);

        public static Look Of(List<Span> open)
        {
            var look = new Look();
            bool block = false, title = false;
            string? callout = null;
            foreach (var span in open)
                look = span.Kind switch
                {
                    "strong" => look with { Bold = true },
                    "italic" => look with { Italic = true },
                    "strike" => look with { Strike = true },
                    "code" => look with { Code = true },
                    "quote" or "property" or "comment" => look with { Muted = true },
                    "mark" => look with { Mark = true },
                    "underline" => look with { Underline = true },
                    "footnote" => look with { Small = true, Accent = true },
                    "callout-title" => look with { Bold = true },
                    _ when span.Kind.StartsWith("code-") => look with { Tone = span.Kind },
                    _ when span.Kind.StartsWith("heading") => look with { Heading = span.Kind[^1] - '0' },
                    _ => look
                };
            foreach (var span in open)
            {
                block |= span.Kind == "block";
                title |= span.Kind == "callout-title";
                if (IsCallout(span)) callout = span.Kind;
            }
            // The words of a callout are no quotation. Its title has the colour of its kind.
            bool comment = open.Any(span => span.Kind == "comment");
            if (callout != null) look = look with { Muted = comment, Tone = title && !comment ? callout : look.Tone };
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
        if (look.Underline) run.TextDecorations |= Windows.UI.Text.TextDecorations.Underline;
        if (look.Code) run.FontFamily = new FontFamily(prefs.CodeFont);
        if (look.Tone is { } tone && ToneBrush(tone) is { } key) run.Foreground = Themed(key);
        else if (look.Accent) run.Foreground = Themed("JadeBrush");
        else if (look.Muted) run.Foreground = Themed("MutedBrush");
        return run;
    }

    // A list item, a quote and a code block stand to the right of the text around them.
    private static double LineMargin(List<Span> open)
    {
        double depth = 0, quotes = 0, callouts = 0, extra = 0;
        bool code = false;
        foreach (var span in open)
        {
            if (span.Kind.StartsWith("item")) depth = Math.Max(depth, span.Kind[^1] - '0');
            else if (span.Kind == "quote") ++quotes;
            else if (IsCallout(span)) ++callouts;
            else if (span.Kind == "continued") extra = 14;
            else if (span.Kind == "block") code = true;
        }
        return depth * 20 + Math.Max(quotes, callouts) * 16 + (code ? 10 : extra);
    }

    private readonly List<FrameworkElement> previewRules = [];
    // Least: the room for the formulas of each column, in a table that has any.
    private readonly List<(ScrollViewer Area, Grid Grid, double[] Wanted, double[]? Least, double Left)> previewTables = [];
    private bool previewSized;
    private double PreviewWidth => Preview.ActualWidth > 0 ? Math.Max(80, Preview.ActualWidth - 8) : 480;
    private void FitPreview()
    {
        double width = PreviewWidth;
        foreach (var rule in previewRules) rule.Width = Math.Max(20, width - (double)rule.Tag);
        foreach (var (area, grid, wanted, least, left) in previewTables)
        {
            // The widest columns of a table that does not fit wrap first, but no formula is cut.
            double limit = wanted.Max(), room = Math.Max(80, width - left);
            double Width(double own, int column) => Math.Max(Math.Min(own, limit), least?[column] ?? 0);
            while (limit > 84 && wanted.Select(Width).Sum() > room) limit -= 4;
            for (int i = 0; i < wanted.Length; ++i)
                grid.ColumnDefinitions[i].Width = new(Width(wanted[i], i));
            area.MaxWidth = room;
        }
    }

    private ScrollViewer TableView(Table table, double left)
    {
        var wanted = new double[Math.Max(1, table.Align.Length)];
        var grid = TableGrid(table, wanted);
        var area = new ScrollViewer
        {
            Content = grid, HorizontalScrollMode = ScrollMode.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollMode = ScrollMode.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled
        };
        var least = table.Rows.Any(row => row.Any(HasFormula)) ? new double[wanted.Length] : null;
        if (least != null) MeasureCells(grid, wanted, least);
        previewTables.Add((area, grid, wanted, least, left));
        return area;
    }
    private static void MeasureCells(Grid grid, double[] wanted, double[] least)
    {
        Array.Clear(wanted);
        Array.Clear(least);
        foreach (var box in grid.Children.OfType<Border>())
        {
            int column = Grid.GetColumn(box);
            MeasureCell(box, ref wanted[column]);
            var words = box.Child is Grid pair ? pair.Children[^1] : box.Child;
            if (words is not RichTextBlock { Blocks: [Paragraph line] }) continue;
            foreach (var item in line.Inlines)
                if (item is InlineUIContainer { Child: Image picture })
                    least[column] = Math.Max(least[column], Math.Ceiling(picture.Width + box.Padding.Left + box.Padding.Right) + 2);
        }
        grid.InvalidateMeasure();
    }
    private static void MeasureCell(Border box, ref double wanted)
    {
        box.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        wanted = Math.Max(wanted, Math.Ceiling(box.DesiredSize.Width) + 1);
    }

    // The view for the words of a cell. Only a RichTextBlock can hold pictures between them.
    private (FrameworkElement View, InlineCollection Words) CellText(bool pictures, bool heading, bool reading = false, string? align = null, double line = 0)
    {
        var (weight, wrapping) = (heading ? FontWeights.SemiBold : FontWeights.Normal, reading ? TextWrapping.Wrap : TextWrapping.NoWrap);
        var side = align switch { "center" => TextAlignment.Center, "right" => TextAlignment.Right, _ => TextAlignment.Left };
        var stacking = line > 0 ? LineStackingStrategy.BlockLineHeight : LineStackingStrategy.MaxHeight;
        if (!pictures)
        {
            var label = new TextBlock
            {
                FontFamily = Editor.FontFamily, FontSize = Editor.FontSize, FontWeight = weight, TextAlignment = side,
                TextWrapping = wrapping, IsTextSelectionEnabled = reading, LineStackingStrategy = stacking, LineHeight = line
            };
            return (label, label.Inlines);
        }
        var words = new Paragraph();
        var rich = new RichTextBlock
        {
            FontFamily = Editor.FontFamily, FontSize = Editor.FontSize, FontWeight = weight, TextAlignment = side,
            TextWrapping = wrapping, IsTextSelectionEnabled = reading, LineStackingStrategy = stacking, LineHeight = line
        };
        rich.Blocks.Add(words);
        return (rich, words.Inlines);
    }

    // The cells of a table. In the reading view they take the room they need, which goes into
    // `wanted`. In live preview the rows and the columns have their sizes already.
    private Grid TableGrid(Table table, double[] wanted, LiveRows? live = null, CellPictures? pictures = null)
    {
        var grid = new Grid { BorderBrush = Themed("RuleBrush"), BorderThickness = new(1, 1, 0, 0) };
        foreach (double width in wanted) grid.ColumnDefinitions.Add(live is null ? new() : new() { Width = new(width) });
        int first = live?.First ?? 0, last = live?.Last ?? table.Rows.Length - 1;
        for (int y = first; y <= last; ++y)
        {
            grid.RowDefinitions.Add(new() { Height = live is { } rows ? new(rows.Height) : GridLength.Auto });
            for (int x = 0; x < Math.Min(wanted.Length, table.Rows[y].Length); ++x)
            {
                var cell = table.Rows[y][x];
                var (label, line) = CellText(HasFormula(cell), y == 0, live is null, table.Align[x], live?.Line ?? 0);
                var marks = new List<(Inline First, Inline Last)>();
                FillCell(line, cell, live is not null, marks, pictures);
                if (live is null && label is RichTextBlock { Blocks: [Paragraph rich] })
                    for (int i = 0; i < cell.Pieces!.Length; ++i)
                        if (IsFormula(cell.Pieces[i])) PlaceFormula(new(CellFormula(cell.Pieces[i].Text), rich, line[i], marks));
                var words = label;
                if (marks.Count > 0)
                {
                    var pair = new Grid();
                    var (area, draw) = MarkArea(label, marks);
                    if (live is null && HasFormula(cell)) markedCells.Add(draw);
                    pair.Children.Add(area);
                    pair.Children.Add(label);
                    words = pair;
                }
                var box = new Border
                {
                    Child = words, Padding = new(10, 5, 10, 5),
                    BorderBrush = Themed("RuleBrush"), BorderThickness = new(0, 0, 1, 1)
                };
                if (live is { } drawn)
                {
                    box.Padding = new(drawn.Pad, 0, drawn.Pad, 0);
                    label.VerticalAlignment = VerticalAlignment.Center;
                    AutomationProperties.SetAccessibilityView(label, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
                }
                else MeasureCell(box, ref wanted[x]);
                Grid.SetRow(box, y - first);
                Grid.SetColumn(box, x);
                grid.Children.Add(box);
            }
        }
        return grid;
    }

    // The words of a cell, one item for each piece. Only what is linked is a link, and bold words stay bold.
    private void FillCell(InlineCollection line, Cell cell, bool live, List<(Inline First, Inline Last)>? marks = null, CellPictures? pictures = null)
    {
        if (cell.Pieces is not { Length: > 0 } pieces) { line.Add(new Run { Text = cell.Text.Trim() }); return; }
        bool marked = false;
        foreach (var piece in pieces)
        {
            bool Has(string look) => piece.Look.Contains(look);
            var look = new Look() with { Bold = Has("strong"), Italic = Has("italic"), Strike = Has("strike"), Code = Has("code"), Mark = Has("mark"), Underline = Has("underline") };
            if (IsFormula(piece) && pictures?.TryGetValue(piece.Text, out var known) == true) line.Add(LivePicture(known.Picture, known.Scale));
            else if (piece.Target == null && piece.Web == null) line.Add(Styled(piece.Text, look with { Accent = look.Code }));
            // The text control below live preview takes the clicks.
            else if (live) line.Add(LinkRun(piece.Text, look with { Accent = true }, piece.Target));
            else if (piece.Target is { } target) line.Add(LinkTo(piece.Text, () => Follow(target), look, target: target));
            else line.Add(LinkTo(piece.Text, () => OpenWeb(piece.Web!), look, piece.Web));
            if (look.Mark && marks != null) AddMark(marks, line[^1], marked);
            marked = look.Mark;
        }
    }
    // Neighbouring words that are marked stand on one ground.
    private static void AddMark(List<(Inline First, Inline Last)> marks, Inline item, bool goesOn)
    {
        if (goesOn && marks.Count > 0) marks[^1] = marks[^1] with { Last = item };
        else marks.Add((item, item));
    }

    private (long Serial, ElementTheme Theme, double Size) previewState, previewDone;
    private async Task DrawPreview(string text, Parsed doc)
    {
        var state = (serial, Shell.ActualTheme, Editor.FontSize);
        if (previewState == state) return;
        previewState = state;
        if (!previewSized)
        {
            previewSized = true;
            Preview.SizeChanged += (_, args) =>
            {
                if (args.NewSize.Width != args.PreviousSize.Width) { FitPreview(); FitFormulas(); }
                DrawAreas();
            };
        }
        // The line that is being read stays although the page is drawn again.
        if (holds[1] == null && previewNote == current?.Path && PlaceNow(true) is { } before)
            Keep(true, new(Moved(previewText, text, before.At), Aim.Below, before.Below));
        (previewNote, previewText) = (current?.Path, text);
        Preview.Blocks.Clear();
        previewMarks.Clear();
        previewLinks.Clear();
        previewRules.Clear();
        previewTables.Clear();
        markedCells.Clear();
        previewCells.Clear();
        previewFormulas.Clear();
        previewAreas.Clear();
        previewMarked.Clear();
        PreviewAreas.Children.Clear();
        Preview.FontSize = Editor.FontSize;
        Preview.FontFamily = Editor.FontFamily;
        Preview.MaxWidth = Editor.MaxWidth;
        var images = new List<(string Path, string Name, InlineUIContainer Slot)>();
        var embeds = new List<(string Target, Paragraph Line)>();
        foreach (var paragraph in WritePage(text, doc, images, embeds)) Preview.Blocks.Add(paragraph);
        FitPreview();
        ShowReadSelection();
        void DrawAgain()
        {
            if (previewAreas.Count + previewMarked.Count == 0) return;
            Preview.UpdateLayout();
            DrawAreas();
        }
        DrawAgain();
        var first = Preview.Blocks[0];
        // Decode sequentially and stop when the rendered document is no longer visible.
        bool Stale() => closed || serial != state.serial || previewState != state || Preview.Blocks.FirstOrDefault() != first;
        if (previewFormulas.Count > 0)
        {
            await DrawFormulas(Stale);
            if (Stale()) return;
            DrawAgain();
        }
        if (embeds.Count > 0 && current != null)
        {
            var targets = new JsonArray(embeds.Select(e => (JsonNode?)e.Target).ToArray());
            var notes = await vault.Call<NoteEmbed[]>("noteEmbeds", new() { ["path"] = current.Path, ["targets"] = targets });
            if (Stale()) return;
            // Notes that stand on the same line follow each other.
            var ends = new Dictionary<Paragraph, Paragraph>();
            foreach (var (target, line) in embeds)
            {
                if (notes.FirstOrDefault(n => n.Target == target) is not { Text.Length: > 0 } note) continue;
                string words = note.Text.Trim('\n') + (note.Truncated ? "\n\n…" : "");
                var parts = await vault.Parse(words, note.Path);
                if (Stale()) return;
                var page = WritePage(words, parts, images, null, line.Margin.Left + 14);
                int at = Preview.Blocks.IndexOf(ends.GetValueOrDefault(line, line));
                foreach (var paragraph in page) Preview.Blocks.Insert(++at, paragraph);
                ends[line] = page[^1];
                previewAreas.Add(new("embed", page[0], page[^1], line.Margin.Left));
            }
            FitPreview();
            await DrawFormulas(Stale);
            if (Stale()) return;
            DrawAgain();
            Guard(CheckLinks);
        }
        foreach (var (path, name, slot) in images)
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
                // still opens in the OS viewer. A missing one is named, and the words after it say so.
                try { await LocateAttachment(path); }
                catch (IOException)
                {
                    if (Stale()) break;
                    slot.Child = Unshown(name, lost: true);
                    continue;
                }
                if (Stale()) break;
                var link = new HyperlinkButton { Content = name, Foreground = Themed("JadeBrush"), Padding = new(2, 0, 2, 0) };
                link.Click += (_, _) => Guard(() => OpenAttachment(path));
                ToolTipService.SetToolTip(link, Tr("Open in default app"));
                slot.Child = link;
            }
        }
        if (Stale()) return;
        previewDone = state;
        MarkHeading();
    }

    // Writes a text in the looks of the reading view. Without `embeds` it is a note inside the open
    // one: a note inside of that stays a link, and its boxes tick nothing.
    private List<Paragraph> WritePage(string text, Parsed doc, List<(string Path, string Name, InlineUIContainer Slot)> images,
        List<(string Target, Paragraph Line)>? embeds, double inset = 0)
    {
        var page = new List<Paragraph>();
        var accent = Themed("JadeBrush");
        var links = doc.Links.DistinctBy(l => l.Start).ToDictionary(l => l.Start, l => l.Target);
        var web = doc.Web.DistinctBy(l => l.Start).ToDictionary(l => l.Start, l => l.Address);
        var names = doc.Embeds.DistinctBy(e => e.Start).ToDictionary(e => e.Start, e => EmbedName(text, e, doc));
        // Comments and the lines of closed callouts are left out. Every callout of an embedded note is open.
        var titles = embeds == null ? [] : FoldsOf(text, doc);
        if (embeds != null) previewFolds = titles;
        var shut = titles.Where(fold => IsClosed(fold, reading: true)).ToArray();
        Part[] gone = [.. doc.Comments.Concat(shut.Select(fold => new Part(fold.Start, fold.End))).OrderBy(part => part.Start)];
        var rich = new Paragraph();
        double margin = -1;
        void Begin(double left)
        {
            margin = left;
            rich = new Paragraph { LineHeight = Editor.FontSize * 1.7 * prefs.LineSpacing / Preferences.DefaultLineSpacing, Margin = new(left, 0, 0, 0) };
            page.Add(rich);
        }
        // Marked pieces that touch stand on one ground.
        bool marking = false;
        void Marked(bool mark)
        {
            if (!mark) return;
            int index = rich.Inlines.Count - 1;
            if (previewMarked.Count > 0 && previewMarked[^1] is var (line, first, last) && line == rich && last == index - 1)
                previewMarked[^1] = (line, first, index);
            else previewMarked.Add((rich, index, index));
        }
        // Neighbouring pieces with the same look become one run.
        var waiting = new System.Text.StringBuilder();
        Look style = default;
        void Flush()
        {
            if (waiting.Length > 0)
            {
                rich.Inlines.Add(Styled(waiting.ToString(), style));
                Marked(style.Mark);
            }
            waiting.Clear();
        }
        // Remembers where the next character of the page comes from.
        void Trace(int source, int length, int character)
        {
            if (embeds != null) previewMarks.Add(new(source, length, rich, rich.Inlines.Count, character));
        }
        void Write(int source, ReadOnlySpan<char> value, Look look)
        {
            if (look != style) Flush();
            style = look;
            Trace(source, value.Length, waiting.Length);
            waiting.Append(value);
        }
        // The text of a link begins one step inside it.
        void Place(int source, Inline item, int length = 0)
        {
            Flush();
            Trace(source, length, length > 0 ? 1 : 0);
            rich.Inlines.Add(item);
            Marked(marking);
        }
        var layout = doc.Layout;
        var open = new List<Span>();
        int at = 0, next = 0, hidden = 0, table = 0, math = 0, pieces = 0, cells = 0, skipped = 0, sign = 0;
        var callouts = new Dictionary<Span, int>();
        string Shown(int from, int to)
        {
            var result = new System.Text.StringBuilder();
            foreach (var part in doc.Hidden.AsSpan(hidden))
            {
                if (part.End <= from) continue;
                if (part.Start >= to) break;
                if (part.Start > from) result.Append(Spelled(text, doc.Entities.AsSpan(sign), from, part.Start));
                from = part.End;
            }
            if (from < to) result.Append(Spelled(text, doc.Entities.AsSpan(sign), from, to));
            return result.ToString();
        }

        // Words without looks, and without the letters of a picture among them.
        void Plain(int from, int to, Look look)
        {
            foreach (var (start, end, cut) in LongLines.Parts(text, from, to))
            {
                Write(start, text.AsSpan(start, end - start), look);
                if (cut) Write(end, "…", look);
            }
        }

        bool fresh = true, divided = false;
        while (at < text.Length && pieces++ < 20_000)
        {
            while (next < layout.Length && layout[next].Start <= at) open.Add(layout[next++]);
            open.RemoveAll(s => s.End <= at);
            while (hidden < doc.Hidden.Length && doc.Hidden[hidden].End <= at) ++hidden;
            while (table < doc.Tables.Length && doc.Tables[table].End <= at) ++table;
            while (math < doc.Math.Length && doc.Math[math].End <= at) ++math;
            while (sign < doc.Entities.Length && doc.Entities[sign].End <= at) ++sign;
            while (skipped < gone.Length && gone[skipped].End <= at) ++skipped;
            if (skipped < gone.Length && gone[skipped].Start <= at)
            {
                at = gone[skipped].End;
                continue;
            }
            bool begins = fresh;
            if (fresh)
            {
                // Code begins behind the indentation and the marks of a quote, and its first line is one of it.
                int words = at;
                while (words < text.Length && " \t>".Contains(text[words])) ++words;
                List<Span> here = words == at ? open : [.. open, .. layout.Skip(next).TakeWhile(s => s.Start <= words).Where(s => s.Kind == "block")];
                double left = inset + LineMargin(here);
                if (left != margin || divided) { Flush(); Begin(left); }
                else waiting.Append('\n');
                Trace(at, 0, waiting.Length);
                fresh = divided = false;
                foreach (var span in here.Where(s => IsCallout(s) || s.Kind == "block"))
                {
                    if (callouts.TryAdd(span, previewAreas.Count)) previewAreas.Add(new(span.Kind, rich, rich, Math.Max(0, left - (span.Kind == "block" ? 10 : 14))));
                    else previewAreas[callouts[span]] = previewAreas[callouts[span]] with { Last = rich };
                }
            }
            if (begins && LineEnd(text, at) is var stop && stop - at > LongLines.Most)
            {
                Plain(at, stop, default);
                at = stop;
                continue;
            }
            var look = Look.Of(open);
            marking = look.Mark;
            if (table < doc.Tables.Length && doc.Tables[table] is var found && found.Start <= at &&
                !found.Rows.Any(row => row.Any(cell => cell.Text.Length > LongLines.Most)) &&
                (cells += found.Rows.Length * found.Align.Length) <= 3000)
            {
                Place(at, new InlineUIContainer { Child = TableView(found, margin) });
                if (embeds != null) previewCells.Add((found, previewTables[^1].Grid));
                at = found.End;
                continue;
            }
            if (math < doc.Math.Length && doc.Math[math] is var formula && formula.Start <= at)
            {
                Flush();
                Trace(at, 0, 0);
                PlaceFormula(formula, text[formula.Start..formula.End], rich);
                Marked(marking);
                at = formula.End;
                continue;
            }
            int position = at;
            var atom = open.FirstOrDefault(s => s.Start == position && s.Kind is "link" or "tag" or "task" or "bullet" or "rule");
            if (atom != null && atom.Start == at)
            {
                at = atom.End;
                var raw = text[atom.Start..atom.End];
                if (atom.Kind == "bullet") Write(position, "•", look);
                else if (atom.Kind == "task") Place(position, embeds == null ? TaskMark(raw) : TaskBox(raw, text.IndexOf('[', atom.Start)));
                else if (atom.Kind == "rule")
                {
                    var rule = new Border { Height = 1, Background = Themed("RuleBrush"), Margin = new(0, 8, 0, 8), Tag = margin };
                    previewRules.Add(rule);
                    Place(position, new InlineUIContainer { Child = rule });
                }
                else if (atom.Kind == "tag")
                {
                    var tag = new Hyperlink { Foreground = accent };
                    tag.Inlines.Add(new Run { Text = raw });
                    tag.Click += (_, _) => Find("tag:" + raw);
                    Place(position, tag, raw.Length);
                }
                else if (!links.TryGetValue(atom.Start, out var target))
                {
                    // A picture of the web is never loaded. Its name leads to it.
                    string shown = names.GetValueOrDefault(atom.Start) ?? Shown(atom.Start, atom.End);
                    if (web.TryGetValue(atom.Start, out var address)) Place(position, LinkTo(shown, () => OpenWeb(address), look, address), shown.Length);
                    else Write(position, shown, look);
                }
                else if (!raw.StartsWith('!'))
                {
                    string shown = Shown(atom.Start, atom.End);
                    Place(position, LinkTo(shown, () => Follow(target), look, target: target), shown.Length);
                }
                else
                {
                    // Never construct a URI from Markdown. Only the Vault bridge may read bytes.
                    string kind = TargetType(target), name = names.GetValueOrDefault(atom.Start, TargetName(target));
                    if (images.Count < 8 && InlineImages.Contains(kind))
                    {
                        var slot = new InlineUIContainer { Child = Unshown(name) };
                        images.Add((target, name, slot));
                        Place(position, slot);
                    }
                    else if (kind is not ("" or "md"))
                    {
                        // PDF, audio, video and images beyond the inline budget open in the OS viewer.
                        Place(position, LinkTo(name,
                            () => IsSource(TargetName(target)) ? Follow(target) : OpenAttachment(target), look));
                    }
                    else
                    {
                        Place(position, LinkTo(name, () => Follow(target), look, target: target));
                        // Its text follows the line, so the next line begins a paragraph of its own.
                        if (embeds is { Count: < 8 })
                        {
                            embeds.Add((target, rich));
                            divided = true;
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
            // The name of a character stands as the character.
            if (sign < doc.Entities.Length && doc.Entities[sign] is var named && named.Start == at)
            {
                Write(at, named.Text, look);
                at = named.End;
                continue;
            }
            if (text[at] == '\n')
            {
                if (titles.FirstOrDefault(fold => fold.Start - 1 == position) is { } turning)
                    Place(at, new InlineUIContainer { Child = FoldArrow(turning, shut.Contains(turning), reading: true) });
                // Nothing stands above the properties of a note, and no line is left where the fences of code are hidden.
                fresh = !open.Any(s => s.Kind == "properties" && text.IndexOf('\n', s.Start) == position ||
                    s.Kind == "block" && callouts.ContainsKey(s) && Fences(text, s, position));
                ++at;
                continue;
            }
            int end = text.IndexOf('\n', at);
            if (end < 0) end = text.Length;
            end = Math.Min(end, soon);
            foreach (var span in open) end = Math.Min(end, span.End);
            if (hidden < doc.Hidden.Length) end = Math.Min(end, doc.Hidden[hidden].Start);
            if (table < doc.Tables.Length && doc.Tables[table].Start > at) end = Math.Min(end, doc.Tables[table].Start);
            if (math < doc.Math.Length) end = Math.Min(end, doc.Math[math].Start);
            if (sign < doc.Entities.Length && doc.Entities[sign].Start > at) end = Math.Min(end, doc.Entities[sign].Start);
            if (skipped < gone.Length) end = Math.Min(end, gone[skipped].Start);
            // The name of a kind that stands as a title.
            bool capital = open.Any(s => s.Kind == "titlecase" && s.Start == position);
            if (capital) Write(at, Capital(text[at..end]), look);
            else Plain(at, end, look);
            at = end;
        }
        if (margin < 0) Begin(inset);
        if (at < text.Length) { Flush(); style = default; Plain(at, text.Length, default); }
        Flush();
        return page;
    }

    // Whether the break at this place stands behind the first fence of a block of code or before the last one.
    private static bool Fences(string text, Span block, int at) => text[block.Start] is '`' or '~' &&
        (text.IndexOf('\n', block.Start) == at || text.LastIndexOf('\n', block.End - 1) == at && text.AsSpan(at + 1, block.End - at - 1).Trim(" \t>`~").IsEmpty);

    // A picture that is not there yet or cannot be shown stands as its name.
    private TextBlock Unshown(string name, bool lost = false)
    {
        var label = new TextBlock { TextWrapping = TextWrapping.Wrap, FontFamily = Editor.FontFamily, FontSize = Editor.FontSize };
        label.Inlines.Add(new Run { Text = name, Foreground = Themed("JadeBrush") });
        if (lost) label.Inlines.Add(new Run { Text = "  " + Tr("Image not found."), Foreground = Themed("MutedBrush") });
        return label;
    }

    private Hyperlink LinkTo(string label, Func<Task> open, Look look, string? hint = null, string? target = null)
    {
        var words = Styled(label, look with { Accent = true });
        var link = new Hyperlink();
        link.Inlines.Add(words);
        link.Click += (_, _) => Guard(open);
        if (hint != null) ToolTipService.SetToolTip(link, hint);
        if (target != null) previewLinks.Add((target, link, words));
        PaintLink(target, link, words);
        return link;
    }

    // The links of the reading view that lead into the vault.
    private readonly List<(string Target, Hyperlink Link, Run Words)> previewLinks = [];
    private void PaintLink(string? target, Hyperlink link, Run words) =>
        link.Foreground = words.Foreground = Themed(target != null && missing.Contains(target) ? "MutedBrush" : "JadeBrush");

    // The targets that nothing in the vault answers to yet. A click still offers to make the note.
    private HashSet<string> missing = [];
    // The pictures of live preview that are not there.
    private HashSet<string> absent = [];
    private int linksTicket;
    private async Task CheckLinks()
    {
        // The next parse asks where this one cannot.
        if (parsed is not { } doc || parsedAt != serial) { askedTargets = null; return; }
        var (owner, ticket) = (vault, ++linksTicket);
        // Those of the notes inside the reading view too.
        var targets = doc.Links.Select(l => l.Target).Concat(prefs.Mode == "live" ? [] : previewLinks.Select(l => l.Target))
            .Distinct().Select(t => (JsonNode?)t).ToArray();
        string[] found = [];
        // The look of a link is a courtesy.
        try { if (targets.Length > 0) found = await owner.Call<string[]>("missingLinks", new() { ["targets"] = new JsonArray(targets) }); }
        catch (IOException) { askedTargets = null; return; }
        var gone = new HashSet<string>();
        // The reading view finds out by itself when it draws them.
        var pictures = prefs.Mode != "live" ? [] : doc.Embeds.Select(e => doc.Links.FirstOrDefault(l => l.Start == e.Start)?.Target).OfType<string>()
            .Where(target => InlineImages.Contains(TargetType(target))).Distinct().Take(50).ToArray();
        foreach (var target in pictures)
        {
            try { await owner.Call<AttachmentFile>("attachmentFile", new() { ["path"] = target }); }
            catch (IOException) { gone.Add(target); }
            if (closed || ticket != linksTicket || owner != vault) return;
        }
        // The answer is about names, so it stays true while someone goes on writing.
        if (closed || ticket != linksTicket || owner != vault || missing.SetEquals(found) && absent.SetEquals(gone)) return;
        missing = [.. found];
        absent = gone;
        foreach (var (target, link, words) in previewLinks) PaintLink(target, link, words);
        if (prefs.Mode == "live") Schedule(syntax, 1);
    }

    private string? launched;
    // The core names only addresses of the web and of mail. They open after a click and are never
    // loaded before.
    private async Task OpenWeb(string address)
    {
        if (!Uri.TryCreate(address, UriKind.Absolute, out var url) || url.Scheme is not ("http" or "https" or "mailto")) return;
        launched = address;
        if (!IsSmoke && !await Launcher.LaunchUriAsync(url)) throw new IOException(Tr("Cannot open browser."));
    }

    // What a click or Ctrl+Enter at this place opens.
    private Func<Task>? LinkAt(int at, bool behind = false)
    {
        bool Here(int start, int end) => start <= at && (at < end || behind && at == end);
        if (parsed == null || parsedAt != serial) return null;
        if (parsed.Links.FirstOrDefault(l => Here(l.Start, l.End)) is { } link) return () => Follow(link.Target);
        return parsed.Web.FirstOrDefault(l => Here(l.Start, l.End)) is { } site ? () => OpenWeb(site.Address) : null;
    }

    // Follows the link at the caret, ticks the task of its line, or folds the callout that has its
    // title there.
    private bool ActivateLine()
    {
        if (!CanEdit) return false;
        if (parsedAt != serial || parsed == null)
        {
            // The key can come before the parse of the last letter.
            Guard(async () => { await Render(); if (parsedAt == serial && parsed != null) ActivateLine(); });
            return true;
        }
        if (LinkAt(Editor.TextDocument.Selection.StartPosition, behind: true) is { } open) { Guard(open); return true; }
        var (first, last) = SelectedLines();
        if (prefs.Mode == "live" && folds.FirstOrDefault(fold => fold.Title == first) is { } fold) { TurnFold(fold, reading: false); return true; }
        return TickLine();
    }
    // Ticks the task in the line of the caret, also where a link stands at the caret.
    private bool TickLine()
    {
        if (!CanEdit) return false;
        if (parsedAt != serial || parsed == null)
        {
            Guard(async () => { await Render(); if (parsedAt == serial && parsed != null) TickLine(); });
            return true;
        }
        var (first, last) = SelectedLines();
        if (parsed.Within(first, last).FirstOrDefault(s => s.Kind == "task") is not { } task) return false;
        ToggleTask(task.Start, serial);
        return true;
    }

    // Formats handed to a Windows decoder for inline display. HEIC, AVIF and WebP need
    // the matching Windows image extension; without it the attachment link remains.
    private static readonly HashSet<string> InlineImages = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif", "svg"];
    internal static bool IsPicture(string path) => InlineImages.Contains(TargetType(path));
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
            Message(Tr("No app can open “{0}”.", found.Path), InfoBarSeverity.Warning);
    }

    private static async Task<SoftwareBitmap> DecodeThumbnail(JsonElement result)
    {
        byte[] bytes = result.GetProperty("base64").GetBytesFromBase64();
        using var stream = new MemoryStream(bytes, writable: false);
        using var random = stream.AsRandomAccessStream();
        // The core matched the leading bytes with the extension. Windows picks the codec.
        var decoder = await BitmapDecoder.CreateAsync(random);
        uint width = decoder.PixelWidth, height = decoder.PixelHeight;
        // The photos of phones have up to 200 million pixels. The JPEG decoder reads a small
        // version of them. Other decoders hold every pixel at once.
        long most = decoder.DecoderInformation.CodecId == BitmapDecoder.JpegDecoderId ? 200_000_000 : 50_000_000;
        if (width == 0 || height == 0 || (long)width * height > most)
            throw new InvalidDataException();
        double factor = Math.Min(1, 960d / Math.Max(width, height));
        var scale = new BitmapTransform
        {
            ScaledWidth = Math.Max(1, (uint)(width * factor)),
            ScaledHeight = Math.Max(1, (uint)(height * factor))
        };
        return await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, scale,
            ExifOrientationMode.RespectExifOrientation, ColorManagementMode.DoNotColorManage);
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
            string? problem = null;
            // An HTML app or one of its source files opens in its own tab.
            if (await FollowSource(target)) return;
            // A link to a PDF, audio, video or image file opens in the OS viewer.
            if (TargetType(target) is not ("" or "md"))
            {
                try { await OpenAttachment(target); return; }
                catch (IOException error) { problem = error.Message; }
            }
            if (owner != vault) return;
            await CreateLinked(target, ask: true, problem);
            return;
        }
        string? path = options.Length == 1 ? options[0] : await Pick(Tr("Choose link destination"), options, NoteRow);
        if (path is not null) await Open(path, split.ElementAtOrDefault(1));
    }

    // Makes the note that a link or a typed name asks for, in the place that the core gives it.
    private async Task CreateLinked(string target, bool ask = false, string? problem = null)
    {
        var owner = vault;
        var candidate = await owner.Call<System.Text.Json.JsonElement>("newLinkPath", new() { ["target"] = target });
        if (owner != vault) return;
        if (candidate.GetProperty("path").GetString() is not { } path)
        {
            Message(problem ?? Tr("Note not found: {0}", target), InfoBarSeverity.Warning);
            return;
        }
        await Navigate(async () =>
        {
            if (ask && !await Confirm(Tr("New note"), Label(Tr("Create “{0}”?", PlainPath(path))), Tr("Create"))) return;
            var note = await owner.Save(new Note(path, "", ""));
            RememberBack();
            RevealFolder(ParentPath(path));
            LoadNote(note);
            StartWriting();
            ListNote(note.Path);
            ScheduleSync();
        });
    }

    private void CloseCompletions()
    {
        ++completionTicket;
        linkStart = -1;
        candidates = [];
        if (CompletionBox != null) CompletionBox.IsOpen = false;
    }
    // Below the brackets, so that the list stays in place while the name is typed. Above the
    // line when the pane has no room left under it.
    private void PlaceCompletions()
    {
        if (CompletionBox is not { IsOpen: true } box || candidates.Length == 0) return;
        const PointOptions anywhere = PointOptions.ClientCoordinates | PointOptions.AllowOffClient;
        var doc = Editor.TextDocument;
        doc.GetRange(linkStart, linkStart).GetRect(anywhere, out var name, out _);
        doc.GetRange(candidatesAt.Caret, candidatesAt.Caret).GetRect(anywhere, out var caret, out _);
        double height = Editor.ActualHeight, scroll = Scroller(Editor)?.VerticalOffset ?? 0, aside = Scroller(Editor)?.HorizontalOffset ?? 0;
        double top = Editor.Padding.Top + caret.Y - scroll, bottom = top + caret.Height;
        if (bottom < 0 || top > height) { CloseCompletions(); return; }
        var list = (FrameworkElement)box.Child;
        list.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        // A name that wrapped continues at the start of the next line.
        double left = Editor.Padding.Left + (Math.Abs(name.Y - caret.Y) < 1 ? name.X : caret.X) - aside;
        left = Math.Max(0, Math.Min(left, Panes.ActualWidth - list.DesiredSize.Width));
        double below = bottom + 4;
        if (below + list.DesiredSize.Height > height && top - 4 - list.DesiredSize.Height >= 0)
            below = top - 4 - list.DesiredSize.Height;
        var place = Editor.TransformToVisual(Panes).TransformPoint(new(left, below));
        box.HorizontalOffset = place.X;
        box.VerticalOffset = place.Y;
    }
    private Grid CandidateRow(Candidate candidate)
    {
        var row = new Grid { ColumnSpacing = 14, Tag = candidate.Insert };
        row.ColumnDefinitions.Add(new() { Width = new(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        row.Children.Add(new TextBlock { Text = candidate.Label, FontSize = 13, MaxWidth = 260,
            HorizontalAlignment = HorizontalAlignment.Left, TextTrimming = TextTrimming.CharacterEllipsis });
        // The folder or the note tells candidates of the same name apart.
        var place = new TextBlock { Text = candidate.Detail, FontSize = 12, MaxWidth = 150,
            Foreground = Themed("MutedBrush"), TextTrimming = TextTrimming.CharacterEllipsis };
        Grid.SetColumn(place, 1);
        row.Children.Add(place);
        AutomationProperties.SetName(row, candidate.Kind is "new" or "tag" ? candidate.Label : candidate.Insert);
        return row;
    }
    // Start of the text typed after an open "[[", or -1 outside a link.
    private static int LinkQueryStart(string text, int caret)
    {
        if (caret < 2 || caret > text.Length) return -1;
        int bracket = text.LastIndexOf("[[", caret - 1, Math.Min(caret, 180), StringComparison.Ordinal);
        if (bracket < 0) return -1;
        return text.AsSpan(bracket + 2, caret - bracket - 2).IndexOfAny(['\n', ']', '[', '|']) >= 0 ? -1 : bracket + 2;
    }
    // Start of the tag that is typed, behind its "#", or -1. The core says whether it is one.
    private static int TagStart(string text, int caret)
    {
        if (caret < 2 || caret > text.Length) return -1;
        int hash = text.LastIndexOf('#', caret - 1, Math.Min(caret, 180));
        return hash < 0 || hash == caret - 1 || text.AsSpan(hash + 1, caret - hash - 1).IndexOfAny(" \t\n\u3000") >= 0 ? -1 : hash + 1;
    }
    // Start of the name or the tag that gets a list. Behind "[[note#" stand the headings of the note.
    private static int TypedStart(string text, int caret) => LinkQueryStart(text, caret) is >= 0 and var name ? name : TagStart(text, caret);
    private static bool IsTag(string text, int start) => text[start - 1] == '#';
    // Brackets in code begin no link, and "#" no tag. Right after a letter was typed its looks are not
    // known yet, and the text tells it.
    private bool InCode(string text, int at, long tick) => parsedAt == tick && parsed != null
        ? parsed.Spans.Any(span => span.Kind == "code" && span.Start <= at && at < span.End) : CodeAt(text, at);
    // Whether this place is behind an open fence or between backticks in its line.
    private static bool CodeAt(string text, int at)
    {
        int first = LineStart(text, at), open = 0;
        char fence = ' ';
        for (int start = TextChange.BodyStart(text); start < first; start = LineEnd(text, start) + 1)
        {
            var line = text.AsSpan(start, LineEnd(text, start) - start).TrimStart(" \t>");
            // A fence can also begin in the first line of an item.
            if (open == 0) line = line.TrimStart(" \t>-+*0123456789.)");
            if (line.IsEmpty || line[0] is not ('`' or '~') || open > 0 && line[0] != fence) continue;
            var rest = line.TrimStart(line[0]);
            int run = line.Length - rest.Length;
            if (open > 0) { if (run >= open && rest.IsWhiteSpace()) open = 0; }
            else if (run >= 3 && (line[0] == '~' || !rest.Contains('`'))) (fence, open) = (line[0], run);
        }
        if (open > 0) return true;
        int end = LineEnd(text, at);
        int Ticks(int from)
        {
            int to = from;
            while (to < end && text[to] == '`') ++to;
            return to - from;
        }
        for (int i = first; i < at; ++i)
        {
            int run = Ticks(i);
            if (run == 0) continue;
            int close = i + run;
            while (close < end && Ticks(close) is var other && other != run) close += Math.Max(1, other);
            if (close < end && at < close) return true;
            // Without another end these are only signs.
            i = (close < end ? close + run : i + run) - 1;
        }
        return false;
    }
    // Whether the line of this place begins as a row of a table, also in a quote.
    private static bool InRow(string text, int at) => text.AsSpan(LineStart(text, at)).TrimStart(" \t>") is ['|', ..];
    // A row can also begin without a bar. Then the table around it tells.
    private bool OnRow(string text, int at)
    {
        int first = LineStart(text, at), last = LineEnd(text, at);
        if (InRow(text, at) || !text.AsSpan(first, last - first).Contains('|')) return InRow(text, at);
        return parsedAt == serial && parsed != null ? parsed.Tables.Any(t => t.Start < last && t.End > first) : InTable();
    }
    // The core ranks notes, aliases and headings of any note identically on every OS.
    private async Task<Candidate[]> LinkCandidates(Vault owner, string text, int start, int caret)
    {
        var request = new JsonObject { ["query"] = text[start..caret], ["limit"] = 8, ["table"] = OnRow(text, caret) };
        if (current is { } note)
        {
            request["path"] = note.Path;
            // Headings of the edited note come from unsaved text. A very long note uses its saved copy.
            if (text.Length <= 200_000) request["text"] = text;
        }
        return await owner.Call<Candidate[]>("linkCandidates", request);
    }
    private async Task<Candidate[]> TagCandidates(Vault owner, string text, int caret)
    {
        var request = new JsonObject { ["line"] = text[LineStart(text, caret)..caret], ["limit"] = 8 };
        if (current is { } note) request["path"] = note.Path;
        if (text.Length <= 200_000) request["text"] = text;
        return [.. (await owner.Call<TagOffer>("tagCandidates", request)).Tags.Select(tag => new Candidate(tag.Tag, "#" + tag.Tag, $"{tag.Count:N0}", "tag"))];
    }
    private async Task<Candidate[]> NamesFor(Vault owner, string text, int start, int caret)
    {
        string typed = text[start..caret].Trim();
        try
        {
            if (IsTag(text, start)) return await TagCandidates(owner, text, caret);
            var found = await LinkCandidates(owner, text, start, caret);
            // A link can come before its note. A click on it makes the note.
            return found.Length > 0 || typed.Length == 0 || typed.Contains('#') ? found
                : [new(typed, Tr("Link to a new note: {0}", typed), "", "new")];
        }
        catch (Exception e) when (e is IOException or InvalidOperationException) { return []; }
    }
    // Whether the names in the list are those for the letters before the caret.
    private bool NamesFit => Editor.TextDocument.Selection is var caret && candidatesAt == (caret.StartPosition, serial) &&
        caret.EndPosition == caret.StartPosition;
    // Whether the caret still stands in the name or the tag that the list belongs to.
    private bool InName()
    {
        int caret = Editor.TextDocument.Selection.StartPosition;
        string ends = candidates is [{ Kind: "tag" }, ..] ? " \t\n\u3000#" : "\n][|";
        return linkStart >= 0 && caret >= linkStart && caret - linkStart < 180 && Words(linkStart, caret).AsSpan().IndexOfAny(ends) < 0;
    }
    // The letters came faster than their names. The key takes the first of those that belong to them,
    // or does what it does without a list. What is written before the answer stays behind it.
    private async Task CompleteNewest(VirtualKey key)
    {
        int caret = Editor.TextDocument.Selection.StartPosition;
        // A second key in the same place belongs behind the name that the first one brings.
        if (finishing is { } first && first.Serial == serial && first.Caret == caret) { first.Keys.Add(key); return; }
        var mine = finishing = new(serial, caret, [key]);
        var (owner, note, text) = (vault, current!, Snapshot());
        int start = TypedStart(text, caret);
        if (start >= 0 && InCode(text, start - 1, serial)) start = -1;
        Candidate[] found;
        try { found = start < 0 ? [] : await NamesFor(owner, text, start, caret); }
        finally { if (finishing == mine) finishing = null; }
        // An input method ends its word first.
        while (!closed && owner == vault && (composing || navigating || dialogOpen)) await Task.Delay(30);
        if (owner != vault || current?.Path != Settled(note.Path) || !CanEdit) return;
        string now = Snapshot();
        int place = Editor.TextDocument.Selection.StartPosition;
        if (found.Length > 0 && Finish(text, now, start, caret, place, found[0].Insert) is var (from, to, words, behind, next))
        {
            CloseCompletions();
            var doc = Editor.TextDocument;
            long tick = serial;
            doc.GetRange(from, to).SetText(TextSetOptions.None, words);
            doc.Selection.SetRange(next, next);
            if (tick == serial) Edited();
            FocusEditor();
            Keep(false, new(0, Aim.Caret));
            suggests = false;
            quiet = (from, behind);
            (place, caret, mine.Keys[0]) = (next, behind, VirtualKey.None);
        }
        else
        {
            if (place == caret && now == text) CloseCompletions();
            caret = TextChange.Moved(TextChange.Parts(text, now), caret, first: true);
        }
        foreach (var later in mine.Keys.Where(one => one != VirtualKey.None))
        {
            var selection = Editor.TextDocument.Selection;
            selection.SetRange(caret, caret);
            if (!EditKey(later)) Insert(later == VirtualKey.Tab ? "\t" : "\n");
            (int old, caret) = (caret, selection.EndPosition);
            place = place >= old ? place + caret - old : place;
            selection.SetRange(place, place);
        }
    }
    private sealed record Finishing(long Serial, int Caret, List<VirtualKey> Keys);
    private Finishing? finishing;
    // Brings a chosen name into a text that went on since the key was pressed: the range that it takes,
    // the words for it, where the name ends, and the place of the caret. Null where the letters of the
    // name are others now.
    private static (int From, int To, string Words, int Behind, int Caret)? Finish(string text, string now, int start, int caret, int place, string chosen)
    {
        var parts = TextChange.Parts(text, now);
        int end = TextChange.Moved(parts, caret, first: true), from = end - (caret - start), behind = TextChange.Moved(parts, caret);
        // The brackets or the "#" belong to it.
        int signs = IsTag(text, start) ? 1 : 2;
        if (from < signs || now[(from - signs)..end] != text[(start - signs)..caret]) return null;
        var (stop, words) = Completion(text, caret, chosen, signs == 1);
        // What stood behind the caret goes with the name, if it is still there.
        int to = Math.Min(behind + stop - caret, now.Length);
        if (now[behind..to] != text[caret..stop]) return null;
        int name = from + words.Length;
        words += now[end..behind];
        return (from, to, words, name, place <= from ? place : place >= to ? place + from + words.Length - to : name + Math.Clamp(place - end, 0, behind - end));
    }
    // Names are offered to someone who writes one. A caret that only passes a link, or Undo, asks for none.
    private bool suggests, undoing;
    // The name whose list was closed with Escape gets no other one while it is typed on, and a tag that
    // was chosen gets none before its next letter.
    private (int Start, int? Caret) quiet = (-1, null);
    private async Task UpdateCompletions(string text, int caret)
    {
        int typed = TypedStart(text, caret);
        if (typed != quiet.Start || quiet.Caret is { } settled && settled != caret) quiet = (-1, null);
        int start = quiet.Start >= 0 || !suggests || composing || Editor.FocusState == FocusState.Unfocused ||
            Editor.TextDocument.Selection.EndPosition != Editor.TextDocument.Selection.StartPosition ? -1 : typed;
        long tick = serial;
        if (start < 0 || InCode(text, start - 1, tick)) { CloseCompletions(); return; }
        int ticket = ++completionTicket;
        var owner = vault;
        var found = await NamesFor(owner, text, start, caret);
        if (ticket != completionTicket || owner != vault || composing || closed) return;
        if (found.Length == 0 || InCode(text, start - 1, tick)) { CloseCompletions(); return; }
        linkStart = start;
        candidatesAt = (caret, tick);
        candidates = found;
        var box = CompletionBox ?? (Microsoft.UI.Xaml.Controls.Primitives.Popup)FindName(nameof(CompletionBox));
        AutomationProperties.SetName(Completions, IsTag(text, start) ? Tr("Tags") : Tr("Link suggestions"));
        Completions.Items.Clear();
        foreach (var candidate in found) Completions.Items.Add(CandidateRow(candidate));
        Completions.SelectedIndex = 0;
        box.IsOpen = true;
        PlaceCompletions();
    }
    private void Complete(string chosen)
    {
        int start = linkStart, end = Editor.TextDocument.Selection.StartPosition;
        CloseCompletions();
        var text = Source();
        if (start < 1 || TypedStart(text, end) != start) return;
        var (stop, words) = Completion(text, end, chosen, IsTag(text, start));
        Editor.TextDocument.Selection.SetRange(start, stop);
        Insert(words);
        suggests = false;
        quiet = (start, start + words.Length);
    }
    // A chosen name takes the place of the whole target, also of what stands behind the caret. Another
    // name for the link stays, unless the chosen one brings its own. A tag takes the place of its letters.
    private static (int End, string Words) Completion(string text, int caret, string chosen, bool tag = false)
    {
        if (tag) return (caret, chosen);
        int close = text.IndexOf("]]", caret, StringComparison.Ordinal);
        if (close < 0 || text.AsSpan(caret, close - caret).IndexOfAny('\n', '[') >= 0) return (caret, chosen + "]]");
        int bar = text.IndexOf('|', caret, close - caret);
        // In a row of a table a backslash belongs to the bar.
        if (bar > caret && text[bar - 1] == '\\') --bar;
        return (close + 2, chosen + (bar < 0 || chosen.Contains('|') ? "" : text[bar..close]) + "]]");
    }
    private void Dismiss()
    {
        quiet = (linkStart, null);
        suggests = false;
        CloseCompletions();
    }
    private void CompleteLink(object sender, ItemClickEventArgs e) => Complete((string)((FrameworkElement)e.ClickedItem).Tag);
    private int CharacterAt(Windows.Foundation.Point point)
    {
        if (DrawnCharacterAt(point) is { } drawn) return Math.Min(drawn, Snapshot().Length);
        var position = new Windows.Foundation.Point(point.X + (Scroller(Editor)?.HorizontalOffset ?? 0) - Editor.Padding.Left,
            point.Y + (Scroller(Editor)?.VerticalOffset ?? 0) - Editor.Padding.Top);
        return Math.Clamp(Editor.TextDocument.GetRangeFromPoint(position, PointOptions.ClientCoordinates).StartPosition, 0, Snapshot().Length);
    }

    private void EditorPointer(object sender, PointerRoutedEventArgs e)
    {
        landing = null;
        suggests = false;
        var point = e.GetCurrentPoint(Editor);
        // The menu of the text is about the place where it opens.
        if (point.Properties.IsRightButtonPressed && CanEdit && CharacterAt(point.Position) is var place &&
            Editor.TextDocument.Selection is var chosen && (place < chosen.StartPosition || place > chosen.EndPosition)) chosen.SetRange(place, place);
        if (!CanEdit || parsedAt != serial || parsed == null) return;
        if (!point.Properties.IsLeftButtonPressed) return;
        if (!IsKeyDown(VirtualKey.Control))
        {
            if (!IsKeyDown(VirtualKey.Shift) && DrawnCharacterAt(point.Position) is { } drawn) landing = (drawn, serial);
            return;
        }
        if (DrawnAt(point.Position) is { Line: DrawnTable table } cell)
        {
            if (WayIn(table, cell.Place) is not { } way) return;
            e.Handled = true;
            Guard(way);
            return;
        }
        int at = CharacterAt(point.Position);
        if (parsed.Spans.FirstOrDefault(s => s.Kind == "tag" && s.Start <= at && at < s.End) is { } tag)
        {
            e.Handled = true;
            Find("tag:" + Snapshot()[tag.Start..tag.End]);
            return;
        }
        if (LinkAt(at) is not { } open) return;
        e.Handled = true;
        Guard(open);
    }
    private void EditorKeys(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key is not (VirtualKey.Control or VirtualKey.Shift or VirtualKey.Menu)) KeyPressed();
        if (composing) return;
        if (e.Key is VirtualKey.Left or VirtualKey.Right or VirtualKey.Home or VirtualKey.End or VirtualKey.PageUp or VirtualKey.PageDown ||
            candidates.Length == 0 && e.Key is VirtualKey.Up or VirtualKey.Down) suggests = false;
        undoing = e.Key is VirtualKey.Z or VirtualKey.Y && IsKeyDown(VirtualKey.Control);
        if (candidates.Length > 0 && !NamesFit && !InName()) CloseCompletions();
        // Ctrl+Enter follows the link, whatever is offered for it. On a line with nothing to open or to
        // tick it does nothing: the text control would put in a break of its own.
        if (e.Key == VirtualKey.Enter && IsKeyDown(VirtualKey.Control))
        {
            CloseCompletions();
            e.Handled = true;
            ActivateLine();
        }
        else if (candidates.Length > 0)
        {
            if (e.Key == VirtualKey.Escape) { Dismiss(); e.Handled = true; }
            if (e.Key is VirtualKey.Down or VirtualKey.Up)
            {
                Completions.SelectedIndex = (Completions.SelectedIndex + (e.Key == VirtualKey.Down ? 1 : -1) + candidates.Length) % candidates.Length;
                Completions.ScrollIntoView(Completions.SelectedItem);
                // The keyboard stays in the text, so a screen reader is told.
                if (Completions.SelectedItem is FrameworkElement row) Announce(Completions, AutomationProperties.GetName(row));
                e.Handled = true;
            }
            if (e.Key is VirtualKey.Tab or VirtualKey.Enter)
            {
                e.Handled = true;
                if (NamesFit && candidates.ElementAtOrDefault(Completions.SelectedIndex) is { } selected) Complete(selected.Insert);
                else Guard(() => CompleteNewest(e.Key));
            }
            if (!e.Handled) e.Handled = EditKey(e.Key);
        }
        else if (e.Key == VirtualKey.Escape) e.Handled = StepBack();
        else if (EditKey(e.Key)) e.Handled = true;
    }

    private static bool IsKeyDown(VirtualKey key) =>
        (InputKeyboardSource.GetKeyStateForCurrentThread(key) & CoreVirtualKeyStates.Down) != 0;
}
