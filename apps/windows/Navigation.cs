using System.Collections.ObjectModel;
using System.Collections.Specialized;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Storage.Pickers;
using Windows.System;
using WinRT.Interop;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private CancellationTokenSource? searchToken;
    private string displayedQuery = "", searchingFor = "";
    private bool composingQuery;
    private Task activeLookup = Task.CompletedTask;
    private Visit? returningTo;
    private const int PageSize = 50;
    private string[] pageStarts = [""];
    private string? nextStart;
    private readonly ExplorerRows visibleRows = [];
    private string? treeDocument;
    private double? treeScroll;
    private int listRevision;

    private sealed partial class ExplorerRows : ObservableCollection<Row>
    {
        public int IndexOfPath(string? path)
        {
            if (path != null)
                for (int i = 0; i < Count; i++)
                    if (this[i].Path == path) return i;
            return -1;
        }

        public void ResetTo(IReadOnlyList<Row> rows)
        {
            Items.Clear();
            foreach (var row in rows) Items.Add(row);
            OnPropertyChanged(new(nameof(Count)));
            OnPropertyChanged(new("Item[]"));
            OnCollectionChanged(new(NotifyCollectionChangedAction.Reset));
        }
    }

    private void ResetExplorer()
    {
        EndDrag();
        listRevision++;
        treeDocument = null;
        treeScroll = null;
        listed = false;
        ShowEmpty(null);
        visibleRows.Clear();
    }
    private bool UpdateRows(IReadOnlyList<Row> rows, bool keepScroll)
    {
        int start = 0;
        while (start < rows.Count && start < visibleRows.Count && rows[start] == visibleRows[start]) start++;
        if (start == rows.Count && start == visibleRows.Count) return false;
        listRevision++;
        int oldEnd = visibleRows.Count, newEnd = rows.Count;
        while (oldEnd > start && newEnd > start && visibleRows[oldEnd - 1] == rows[newEnd - 1])
        {
            oldEnd--;
            newEnd--;
        }
        // A large re-sort or view switch would otherwise raise one event per item.
        if (Math.Max(oldEnd, newEnd) - start > 128)
        {
            double? offset = keepScroll && visibleRows.Count > 0 ? Scroller(FileList)?.VerticalOffset : null;
            visibleRows.ResetTo(rows);
            if (offset.HasValue) RestoreListScroll(offset.Value);
            return true;
        }
        for (int i = start; i < Math.Min(oldEnd, newEnd); i++)
            if (visibleRows[i] != rows[i]) visibleRows[i] = rows[i];
        for (int i = oldEnd - 1; i >= newEnd; i--) visibleRows.RemoveAt(i);
        for (int i = oldEnd; i < newEnd; i++) visibleRows.Insert(i, rows[i]);
        return true;
    }
    private void RestoreListScroll(double scroll)
    {
        int revision = listRevision;
        DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
        {
            if (revision == listRevision && !closed) Scroller(FileList)?.ChangeView(null, scroll, null, true);
        });
    }

    private void ResetPages()
    {
        pageStarts = [""];
        nextStart = null;
        SearchPages.Visibility = Visibility.Collapsed;
        RefreshFiles.Visibility = Visibility.Visible;
    }

    private void TurnPage(object sender, RoutedEventArgs args) => Guard(() => MovePage(ReferenceEquals(sender, NextPage)));
    private async Task MovePage(bool forward)
    {
        if (searchToken != null || displayedQuery.Length == 0 || displayedQuery != Query.Text.Trim()) return;
        if (forward ? nextStart == null : pageStarts.Length == 1) return;
        await SearchAt(forward ? [..pageStarts, nextStart!] : pageStarts[..^1]);
    }
    private bool PageKey(KeyRoutedEventArgs e)
    {
        if (!shortcuts.TryGetValue(PressedKey(e.Key), out var action) ||
            action.Key is not (VirtualKey.PageDown or VirtualKey.PageUp) || action.Mods != VirtualKeyModifiers.Control) return false;
        e.Handled = true;
        action.Run();
        return true;
    }
    private Task Search() => activeLookup = SearchAt(null);
    // Enter can arrive before the asynchronous query has filled the list.
    // Reuse that exact request and never accept the previous query's selection.
    private Task CommitSearch()
    {
        lookup.Stop();
        string q = Query.Text.Trim();
        if (!ready || composingQuery || displayedQuery == q) return Task.CompletedTask;
        return NeedsLookup() ? Search() : activeLookup;
    }

    private static Row SearchRow(Match match, string query)
    {
        var title = Path.GetFileNameWithoutExtension(match.Path);
        int slash = match.Path.LastIndexOf('/');
        if (slash > 0) title += "  ·  " + match.Path[..slash];
        string detail = match.Snippet.ReplaceLineEndings(" ");
        int at = detail.IndexOf(match.MatchText ?? query, StringComparison.OrdinalIgnoreCase);
        // Keep the match visible even in a narrow rail. Cut at a text element
        // boundary so an emoji or a combining sequence cannot be split in two.
        if (at > 6)
        {
            int[] starts = System.Globalization.StringInfo.ParseCombiningCharacters(detail);
            int hit = Array.BinarySearch(starts, at);
            if (hit < 0) hit = ~hit - 1;
            if (hit > 4) detail = "…" + detail[starts[hit - 4]..];
        }
        return new Row(match.Path, title, detail) { SearchMatch = match };
    }

    private async Task<MatchPage> ReadMatches(Vault owner, string op, string value, string cursor, int limit, CancellationToken cancel)
    {
        var id = Guid.NewGuid().ToString();
        using var registration = cancel.Register(() =>
            Guard(() => owner.Run("cancelSearch", new() { ["searchId"] = id })));
        return await owner.Call<MatchPage>(op, new()
        {
            ["searchId"] = id, [op == "mentions" ? "path" : "query"] = value, ["limit"] = limit, ["cursor"] = cursor
        }, cancel);
    }

    private async Task SearchAt(string[]? requested)
    {
        lookup.Stop();
        if (composingQuery) return;
        searchToken?.Cancel();
        var owner = vault;
        var q = searchingFor = Query.Text.Trim();
        if (q == "") { returningTo = null; ResetPages(); RefreshTree(); return; }
        var starts = requested ?? (returningTo?.Query.Trim() == q ? returningTo.PageStarts :
            displayedQuery == q ? pageStarts : [""]);
        using var cancel = searchToken = new();
        try
        {
            var page = await ReadMatches(owner, "searchPage", q, starts[^1], PageSize, cancel.Token);
            if (closed || owner != vault || q != Query.Text.Trim() || cancel.IsCancellationRequested) return;
            var found = page.Items.Select(m => SearchRow(m, q)).ToArray();
            bool newPage = displayedQuery != q || !starts.SequenceEqual(pageStarts);
            if (displayedQuery == "") treeScroll = Scroller(FileList)?.VerticalOffset;
            pageStarts = starts;
            nextStart = page.Next;
            int first = (starts.Length - 1) * PageSize;
            bool paged = first > 0 || nextStart != null;
            TreeTitle.Text = found.Length == 0 ? Tr("No results") : paged ? Tr("{0}–{1}", (first+1).ToString("N0"), (first+found.Length).ToString("N0")) : Tr("Results   {0}", found.Length);
            RefreshFiles.Visibility = Visible(!paged);
            SearchPages.Visibility = Visible(paged);
            TreeButtons.Visibility = Visibility.Collapsed;
            PreviousPage.IsEnabled = first > 0;
            NextPage.IsEnabled = nextStart != null;
            displayedQuery = q;
            if (newPage && Query.FocusState != FocusState.Unfocused) Announce(TreeTitle, TreeTitle.Text);
            var previous = returningTo?.Query.Trim() == q ? returningTo : null;
            returningTo = null;
            string? path = previous?.Result ?? (newPage ? null : (FileList.SelectedItem as Row)?.Path);
            ShowEmpty(found.Length == 0 ? Tr("No note matches.") : null);
            bool changed = UpdateRows(found, keepScroll: !newPage && previous == null);
            if (found.Length == 0 || (!changed && !newPage && previous == null)) return;
            int selected = visibleRows.IndexOfPath(path);
            FileList.SelectedIndex = Math.Max(0, selected);
            if (selected < 0) FileList.ScrollIntoView(visibleRows[0]);
            else if (previous != null) RestoreListScroll(previous.Scroll);
        }
        catch (IOException) when (cancel.IsCancellationRequested) { }
        catch (OperationCanceledException) when (cancel.IsCancellationRequested) { }
        finally { if (searchToken == cancel) searchToken = null; }
    }

    private sealed class Branch
    {
        public readonly List<(string Path, string Name, Branch? Folder, bool Source)> Items = [];
        public readonly Dictionary<string, Branch> Folders = [];
    }
    private void RefreshTree(string? select = null, bool reveal = false)
    {
        if (!ready || Query.Text.Trim().Length > 0) return;
        var root = new Branch();
        Branch Folder(string path)
        {
            if (path == "") return root;
            var parent = Folder(ParentPath(path));
            if (parent.Folders.TryGetValue(path, out var existing)) return existing;
            var created = parent.Folders[path] = new Branch();
            parent.Items.Add((path, Path.GetFileName(path), created, false));
            return created;
        }
        void Add(string path, bool source) => Folder(ParentPath(path)).Items.Add(
            (path, source || !path.EndsWith(".md", StringComparison.OrdinalIgnoreCase) ? Path.GetFileName(path) : Path.GetFileNameWithoutExtension(path), null, source));
        foreach (var path in folders) Folder(path);
        foreach (var path in files) Add(path, false);
        foreach (var path in sources) Add(path, true);
        foreach (var path in attachments) Add(path, false);
        var rows = new List<Row>();
        void List(Branch branch, int depth)
        {
            var items = branch.Items.OrderByDescending(item => item.Folder != null);
            items = prefs.Order switch
            {
                FileOrder.Descending => items.ThenByDescending(item => item.Name, StringComparer.CurrentCultureIgnoreCase),
                FileOrder.Modified => items.ThenByDescending(item => modified.GetValueOrDefault(item.Path))
                    .ThenBy(item => item.Name, StringComparer.CurrentCultureIgnoreCase),
                _ => items.ThenBy(item => item.Name, StringComparer.CurrentCultureIgnoreCase)
            };
            foreach (var (path, name, folder, source) in items)
            {
                if (folder == null) { rows.Add(new(path, name, "", depth, Source: source, Bookmarked: bookmarks.Contains(path))); continue; }
                bool hidden = session.Collapsed.Contains(path);
                rows.Add(new(path, name, "", depth, true, hidden));
                if (!hidden) List(folder, depth + 1);
            }
        }
        List(root, 0);
        TreeButtons.Visibility = Visibility.Visible;
        TreeTitle.Text = Tr("Notes   {0}", (files.Length).ToString("N0"));
        ShowEmpty(rows.Count == 0 && listed ? Tr("Write on the right to make the first note of this vault.") : null, start: true);
        bool returning = displayedQuery.Length > 0;
        displayedQuery = "";
        bool keepSelection = !returning && treeDocument == ActiveTab;
        treeDocument = ActiveTab;
        if (keepSelection && select == null) select = (FileList.SelectedItem as Row)?.Path;
        bool changed = UpdateRows(rows, keepScroll: !returning && !reveal);
        if (!changed && !reveal && keepSelection && select == (FileList.SelectedItem as Row)?.Path) return;
        int index = visibleRows.IndexOfPath(select);
        if (index < 0) index = visibleRows.IndexOfPath(treeDocument);
        if (FileList.SelectedIndex != index) FileList.SelectedIndex = index;
        if (reveal && index >= 0)
        {
            listRevision++; // A pending search scroll must not undo the explicit reveal.
            FileList.ScrollIntoView(visibleRows[index]);
        }
        else if (returning && treeScroll is double offset) RestoreListScroll(offset);
    }
    private void SelectCurrentFile()
    {
        if (displayedQuery.Length > 0 || Query.Text.Trim().Length > 0 || treeDocument == ActiveTab) return;
        treeDocument = ActiveTab;
        FileList.SelectedIndex = visibleRows.IndexOfPath(treeDocument);
    }
    private void SelectRow(Row row)
    {
        if (searchToken != null || displayedQuery != Query.Text.Trim()) return;
        if (row.IsFolder)
        {
            if (!session.Collapsed.Remove(row.Path)) session.Collapsed.Add(row.Path);
            RefreshTree(row.Path);
        }
        else if (row.Source) Guard(() => OpenSheet(row.Path));
        else if (row.Attachment) Guard(() => OpenAttachment(row.Path));
        else Guard(() => Open(row.Path, query: Query.Text.Trim(), hit: row.SearchMatch));
    }
    private void OpenItem(object sender, ItemClickEventArgs e) => SelectRow((Row)e.ClickedItem);
    private void QueryKey(object sender, KeyRoutedEventArgs e)
    {
        if (composingQuery) return;
        if (PageKey(e)) return;
        if (e.Key == VirtualKey.Escape) { Query.Text = ""; FocusEditor(); e.Handled = true; }
        if (e.Key == VirtualKey.Enter)
        {
            e.Handled = true;
            var query = Query.Text.Trim();
            Guard(async () =>
            {
                await CommitSearch();
                if (!composingQuery && query == Query.Text.Trim() && FileList.SelectedItem is Row row) SelectRow(row);
            });
        }
        if (e.Key == VirtualKey.Down)
        {
            if (FileList.SelectedIndex < 0 && FileList.Items.Count > 0) FileList.SelectedIndex = 0;
            FileList.Focus(FocusState.Keyboard);
            justDeleted = false;
            e.Handled = true;
        }
    }
    private void ListKey(object sender, KeyRoutedEventArgs e)
    {
        if (PageKey(e)) return;
        if (e.Key == VirtualKey.Escape) { Query.Focus(FocusState.Keyboard); e.Handled = true; }
        if (e.Key != VirtualKey.Delete) justDeleted = false;
        var row = RowAt(e.OriginalSource) ?? FileList.SelectedItem as Row;
        if (row == null || displayedQuery != Query.Text.Trim()) return;
        if (row.Editable && shortcuts.TryGetValue(PressedKey(e.Key), out var action) && action.Key == VirtualKey.F2)
        {
            e.Handled = true;
            Guard(() => FromTree(() => RenameEntry(row)));
            return;
        }
        if (e.Key == VirtualKey.Delete && row.Editable)
        {
            e.Handled = true;
            // The list marks another row after a deletion. A second press does not mean that one.
            if (!justDeleted && !e.KeyStatus.WasKeyDown) Guard(() => FromTree(() => DeleteEntry(row)));
        }
        if (e.Key is VirtualKey.Left or VirtualKey.Right && PressedKey(e.Key).Modifiers == VirtualKeyModifiers.None)
        {
            e.Handled = true;
            bool right = e.Key == VirtualKey.Right;
            int index = FileList.Items.IndexOf(row);
            if (row.IsFolder && row.Closed == right) SelectRow(row);
            else if (right && row.IsFolder && index >= 0 &&
                index + 1 < FileList.Items.Count && FileList.Items[index + 1] is Row child && child.Depth > row.Depth)
                FileList.SelectedIndex = index + 1;
            else if (!right && row.Depth > 0)
                FileList.SelectedIndex = visibleRows.IndexOfPath(ParentPath(row.Path));
        }
    }
    private bool NeedsLookup()
    {
        string q = Query.Text.Trim();
        return displayedQuery != q &&
            (searchToken is not { IsCancellationRequested: false } || searchingFor != q);
    }
    private void ConfigureSearch()
    {
        Query.TextCompositionStarted += (_, _) =>
        {
            composingQuery = true;
            lookup.Stop();
            searchToken?.Cancel();
        };
        Query.TextCompositionEnded += (_, _) =>
        {
            composingQuery = false;
            RequestSearch();
        };
    }

    private void OnQuery(object sender, TextChangedEventArgs e) => RequestSearch();
    private void RequestSearch()
    {
        if (composingQuery) return;
        if (searchToken is { IsCancellationRequested: false } && searchingFor == Query.Text.Trim()) return;
        searchToken?.Cancel();
        if (returningTo?.Query.Trim() != Query.Text.Trim()) returningTo = null;
        if (!ready || !NeedsLookup() || returningTo != null) return;
        // Match SQLite trigram eligibility. Delay only short substring scans.
        string term = Query.Text.Trim();
        if (term.Length == 0 || term.EnumerateRunes().Take(3).Count() == 3) Guard(CommitSearch);
        else Schedule(lookup, 35);
    }
    private void SearchFilters(object sender, RoutedEventArgs e)
    {
        if (composingQuery) return;
        var menu = new MenuFlyout();
        void Add(string label, string prefix, string suffix = "")
        {
            Item(menu, label, () =>
            {
                var existing = Query.Text.Trim();
                var term = prefix + suffix;
                Find(existing.Length == 0 ? term : existing + " " + term);
                Query.Select(Query.Text.Length - suffix.Length, 0);
            });
        }
        Add(Tr("File name"), "file:");
        Add(Tr("Path"), "path:");
        Add(Tr("Note text"), "content:");
        Add(Tr("Tag"), "tag:#");
        Add(Tr("Property"), "[", "]");
        menu.Items.Add(new MenuFlyoutSeparator());
        Add(Tr("Open tasks"), "task-todo:");
        Add(Tr("Completed tasks"), "task-done:");
        menu.Items.Add(new MenuFlyoutSeparator());
        Add(Tr("Exact phrase"), "\"", "\"");
        Add(Tr("Regular expression"), "/", "/");
        Item(menu, Tr("Clear search"), () => Find(""));
        menu.ShowAt((FrameworkElement)sender);
    }
    private void SearchSelection()
    {
        string selected = "";
        if (!sheetVisible && current != null)
        {
            var range = Editor.TextDocument.Selection;
            if (prefs.Mode == "read") selected = Preview.SelectedText;
            else if (range.EndPosition > range.StartPosition)
            {
                var text = Snapshot();
                selected = text[Math.Min(range.StartPosition,text.Length)..Math.Min(range.EndPosition,text.Length)];
            }
        }
        selected = selected.Trim();
        if (selected.Length is > 0 and <= 1000 && !selected.Contains('\n'))
        {
            if (selected.Any(char.IsWhiteSpace) || selected.IndexOfAny([':', '"', '(', '[', '/', '\\']) >= 0 || selected.StartsWith('-'))
                selected = "\"" + selected.Replace("\\","\\\\").Replace("\"","\\\"") + "\"";
            Find(selected);
        }
        else Find();
    }
    private void Find(string? query = null)
    {
        if (Rail.Visibility != Visibility.Visible) ToggleLeft();
        if (query != null) Query.Text = query;
        Query.Focus(FocusState.Keyboard);
        Query.SelectAll();
    }

    private Task Open(string path, string? heading = null, string? query = null, Match? hit = null) => Navigate(async () =>
    {
        if (current?.Path != path || current.Version == "")
        {
            var note = await vault.Read(path);
            RememberBack(path);
            LoadNote(note);
        }
        else if (!string.IsNullOrEmpty(query) || !string.IsNullOrEmpty(heading))
        {
            RememberBack(path);
            BackButton.IsEnabled = back.Count > 0;
        }
        if (!string.IsNullOrEmpty(query) && current != null)
        {
            if (hit?.Selection(current.Text) is { } point) Jump(point.Start, point.Length);
            else if (hit == null && current.Text.IndexOf(query, StringComparison.OrdinalIgnoreCase) is int p && p >= 0)
                Jump(p, query.Length);
        }
        if (!string.IsNullOrEmpty(heading) && current != null)
        {
            var parsed = await vault.Parse(current.Text, current.Path);
            var found = parsed.Headings.FirstOrDefault(h => h.Title.Equals(heading, StringComparison.OrdinalIgnoreCase));
            if (found != null) Jump(found.Start);
            else Message(Tr("Heading not found."), InfoBarSeverity.Warning);
        }
        RevealNotes();
        if (!IsSmoke) prefs.Persist();
    });
    private void GoBack(object? sender = null, RoutedEventArgs? e = null) => Guard(ReturnToPrevious);
    private void GoForward(object? sender = null, RoutedEventArgs? e = null) => Guard(() => Revisit(forward, back));
    private Task ReturnToPrevious() => Revisit(back, forward);
    private async Task Revisit(Stack<Visit> from, Stack<Visit> to)
    {
        bool restore = false;
        await Navigate(async () =>
        {
            if (from.Count == 0) return;
            while (from.TryPeek(out var gone) && await vault.Lacks(gone.Path)) from.Pop();
            if (!from.TryPeek(out var previous))
            {
                UpdateTitle();
                Message(Tr("The previous note was deleted."));
                return;
            }
            var note = await vault.Read(previous.Path);
            if (current is { Version.Length: >0 }) to.Push(CurrentVisit());
            from.Pop();
            returningTo = previous;
            Query.Text = previous.Query;
            LoadNote(note, previous.Pos);
            restore = true;
        });
        if (restore) await Search();
    }

    private (string? Front, string? Draft, bool Reopen, ElementTheme Theme, string Language) tabState;
    private string[] tabPaths = [];
    private HashSet<string> tabPins = [];

    private void UpdateTitle()
    {
        if (current == null) return;
        string? front = sheetVisible ? sheet?.Path : null;
        string display = front ?? (current.Version == "" ? Tr("Untitled") : current.Path);
        window.Title = $"{display}   ·   {vault.Name}   /   Sanukite";
        Breadcrumb.Text = display.Replace("/", "  /  ");
        BackButton.IsEnabled = back.Count > 0;
        ForwardButton.IsEnabled = forward.Count > 0;
        State.Text = dirty ? Tr("Editing") : (current.Version == "" && session.Peer == null ? "" : syncLabel);
        SelectCurrentFile();
        var state = (front ?? current.Path, current.Version == "" ? current.Path : null,
            recentlyClosed.Count > 0, Shell.ActualTheme, UiText.Language);
        if (state == tabState && tabPaths.SequenceEqual(session.Tabs) && tabPins.SetEquals(session.Pinned)) return;
        tabState = state;
        tabPaths = [.. session.Tabs];
        tabPins = [.. session.Pinned];
        Tabs.Children.Clear();
        foreach (string path in session.Tabs)
        {
            bool page = IsSource(path);
            bool active = path == (front ?? current.Path);
            var tab = new StackPanel { Orientation = Orientation.Horizontal, Padding = new(3,3,3,4),
                CornerRadius = new(8,8,0,0), Background = active ? Themed("CanvasBrush") : null };
            var label = new TextBlock {
                Text = page ? Path.GetFileName(path) : active && current.Version == "" ? Tr("Untitled") : Path.GetFileNameWithoutExtension(path),
                FontSize = 13, MaxWidth = 154, TextTrimming = TextTrimming.CharacterEllipsis,
                FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal
            };
            var open = ToolButton(label, path, () => OpenTab(path));
            if (session.Pinned.Contains(path)) tab.Children.Add(new FontIcon { Glyph = "\uE718", FontSize = 11 });
            SetTabMenu(tab, path);
            EnableTabDrag(tab, open, path);
            if (active) open.Foreground = Themed("JadeBrush");
            tab.Children.Add(open);
            tab.Children.Add(ToolButton(new FontIcon { Glyph = "\uE711", FontSize = 10 }, Tr("Close tab"), () => CloseTab(path)));
            Tabs.Children.Add(tab);
            if (active) tab.Loaded += (_, _) => tab.StartBringIntoView();
        }
    }
    private Button ToolButton(object content, string hint, Func<Task> action)
    {
        var button = new Button { Content = content, Style = (Style)Shell.Resources["Tool"] };
        ToolTipService.SetToolTip(button, hint);
        AutomationProperties.SetName(button, hint);
        button.Click += (_, _) => Guard(action);
        return button;
    }

    private Task CloseTab(string path) => Navigate(async () =>
    {
        path = Settled(path);
        if (IsSource(path))
        {
            if (sheet?.Path == path && !await LeaveSheet()) return;
            RemoveTab(path);
            UpdateTitle();
        }
        else if (current?.Path == path)
        {
            string? next = null;
            foreach (string tab in session.Tabs.Where(p => p != path && !IsSource(p)).Reverse())
                if (!await vault.Lacks(tab)) { next = tab; break; }
            var note = next is null ? Blank() : await vault.Read(next);
            RemoveTab(path);
            LoadNote(note);
        }
        else
        {
            RemoveTab(path);
            UpdateTitle();
        }
    });

    private static void Item(MenuFlyout menu, string title, Action action)
    {
        var item = new MenuFlyoutItem { Text = title };
        item.Click += (_, _) => action();
        menu.Items.Add(item);
    }
    private async Task<string?> PickFolder()
    {
        var picker = new FolderPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
        picker.FileTypeFilter.Add("*");
        return (await picker.PickSingleFolderAsync())?.Path;
    }
    private async Task OpenVault()
    {
        if (await PickFolder() is { } root) await Navigate(() => Switch(root));
    }
    private async Task ExportVault()
    {
        var owner = vault;
        if (await PickFolder() is not { } folder || closed || vault != owner) return;
        await Navigate(async () =>
        {
            if (sheetVisible && sheet is { Dirty: true } source)
            {
                await SaveSource();
                if (source.Dirty || source.Saving) return;
            }
            Message(Tr("Exporting vault…"), stays: true);
            var result = await owner.Call<System.Text.Json.JsonElement>("exportVault", new() { ["directory"] = folder });
            if (!closed && owner == vault)
                Message(Tr("Exported to {0}", Path.Combine(folder, result.GetProperty("folder").GetString()!)), InfoBarSeverity.Success);
        });
    }
    private void NoteMenu(object sender, RoutedEventArgs e)
    {
        if (sheetVisible) { SheetMenu((FrameworkElement)sender); return; }
        var menu = new MenuFlyout();
        Item(menu, Tr("New note      Ctrl+N"), () => NewNote());
        Item(menu, Tr("Open today's note"), () => Guard(DailyNote));
        Item(menu, Tr("Save                Ctrl+S"), () => Guard(() => SaveOrTell(finished: true)));
        Item(menu, Tr("Insert template"), () => Guard(InsertTemplate));
        Item(menu, Tr("Properties"), () => Guard(EditProperties));
        Item(menu, Tr("Local graph"), () => Guard(() => ShowGraph(true)));
        Item(menu, Tr("Rename      F2"), () => Rename());
        if (current is { Version.Length: > 0 } note)
        {
            Item(menu, BookmarkLabel(note.Path), () => Guard(() => ToggleBookmark(note.Path)));
            Item(menu, Tr("Move to…"), () => Guard(() => ChooseDestination(new Row(note.Path, ""))));
            Item(menu, Tr("Duplicate"), () => Guard(() => Duplicate(note.Path)));
        }
        Item(menu, Tr("Export as PDF…"), () => Guard(() => ExportPdf()));
        menu.Items.Add(new MenuFlyoutSeparator());
        Item(menu, Tr("Find in note    Ctrl+F"), () => ShowFind(false));
        Item(menu, Tr("Replace    Ctrl+H"), () => ShowFind(true));
        menu.Items.Add(new MenuFlyoutSeparator());
        Item(menu, Tr("Version history"), () => Guard(History));
        Item(menu, MissingTitle, () => Guard(MissingNotes));
        Item(menu, Tr("Drafts"), () => Guard(Drafts));
        Item(menu, Tr("Delete…"), () => Guard(Delete));
        menu.Items.Add(new MenuFlyoutSeparator());
        Item(menu, Tr("Commands      Ctrl+P"), () => Guard(Palette));
        Item(menu, Tr("Open vault…"), () => Guard(OpenVault));
        Item(menu, Tr("Settings"), () => Guard(Settings));
        menu.ShowAt((FrameworkElement)sender);
    }
    private void Rename(object? sender = null, RoutedEventArgs? e = null)
    {
        if (FocusedRow() is { } row)
        {
            if (row.Editable) Guard(() => FromTree(() => RenameEntry(row)));
        }
        else if (!sheetVisible && current != null)
            Guard(() => RenameEntry(new Row(current.Path, "")));
    }
    private Task RenameTo(string to) => current == null ? Task.CompletedTask : RenameNote(current, to);

    internal sealed record RenameResult(string Path, string Text, string Version, Proposal[] Proposals, string[] Skipped);

    private Task Delete() => current == null ? Task.CompletedTask : DeleteEntry(new Row(current.Path, ""));

    private void Attach(object sender, RoutedEventArgs e) => Guard(async () =>
    {
        if (composing || current == null) return;
        var note = current;
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
        foreach (var ext in await vault.Call<string[]>("attachmentTypes"))
            picker.FileTypeFilter.Add("." + ext);
        var file = await picker.PickSingleFileAsync();
        if (file is null || current?.Path != note.Path || composing) return;
        if ((await file.GetBasicPropertiesAsync()).Size > 50u*1024*1024)
            throw new IOException(Tr("Attachments cannot exceed 50 MiB."));
        var owner = vault;
        var path = JoinPath(session.AttachmentFolder, file.Name);
        var base64 = await Task.Run(() => Convert.ToBase64String(File.ReadAllBytes(file.Path)));
        var result = await owner.Call<Attached>("attach", new() { ["path"] = path, ["base64"] = base64 });
        if (owner == vault && current?.Path == note.Path && !composing) Insert("![[" + result.Path + "]]");
    });
}
