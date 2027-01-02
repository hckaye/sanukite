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

    private static Row SearchRow(Match match)
    {
        string folder = ParentPath(match.Path), lead = match.Lead.ReplaceLineEndings(" ");
        string found = match.Name.ReplaceLineEndings(" "), tail = match.Tail.ReplaceLineEndings(" ");
        // Keep the match visible even in a narrow rail. Cut at a text element
        // boundary so an emoji or a combining sequence cannot be split in two.
        if (found.Length > 0 && lead.Length > 6)
        {
            int[] starts = System.Globalization.StringInfo.ParseCombiningCharacters(lead);
            if (starts.Length > 4) lead = "…" + lead[starts[^4]..];
        }
        return new Row(match.Path, NoteTitle(match.Path), lead + found + tail)
        {
            SearchMatch = match, Place = folder == "" ? "" : "   " + folder, Lead = lead, Found = found, Tail = tail
        };
    }
    // The words around a match, with the match itself in bold.
    private static TextBlock Sentence(string lead, string found, string tail, int lines)
    {
        var words = new TextBlock { FontSize = 12, TextWrapping = TextWrapping.Wrap, MaxLines = lines, TextTrimming = TextTrimming.CharacterEllipsis };
        words.Inlines.Add(new Microsoft.UI.Xaml.Documents.Run { Text = lead });
        words.Inlines.Add(new Microsoft.UI.Xaml.Documents.Run { Text = found, FontWeight = Microsoft.UI.Text.FontWeights.Bold });
        words.Inlines.Add(new Microsoft.UI.Xaml.Documents.Run { Text = tail });
        return words;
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
            var found = page.Items.Select(SearchRow).ToArray();
            bool newPage = displayedQuery != q || !starts.SequenceEqual(pageStarts);
            if (displayedQuery == "") treeScroll = Scroller(FileList)?.VerticalOffset;
            pageStarts = starts;
            nextStart = page.Next;
            int first = (starts.Length - 1) * PageSize;
            bool paged = first > 0 || nextStart != null;
            TreeTitle.Text = Tr("Results ({0})", (first + found.Length).ToString("N0") + (nextStart == null ? "" : "+"));
            RefreshFiles.Visibility = Visible(!paged);
            SearchPages.Visibility = Visible(paged);
            TreeButtons.Visibility = Visibility.Collapsed;
            void Back() => Query.Focus(FocusState.Programmatic);
            Enable(PreviousPage, first > 0, Back);
            Enable(NextPage, nextStart != null, Back);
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
        // What the list leaves out is counted for each folder.
        var unlisted = new Dictionary<string, int>();
        foreach (var path in session.ShowAttachments ? entries : files) Add(path, false);
        foreach (var path in sources) Add(path, true);
        if (!session.ShowAttachments)
            foreach (var path in entries.Except(files)) unlisted[ParentPath(path)] = unlisted.GetValueOrDefault(ParentPath(path)) + 1;
        var rows = new List<Row>();
        void List(Branch branch, int depth)
        {
            // The core sorted each kind: folders, notes with the attachments, then the files of apps.
            foreach (var (path, name, folder, source) in branch.Items.OrderByDescending(item => item.Folder != null))
            {
                if (folder == null) { rows.Add(new(path, name, "", depth, Source: source, Bookmarked: bookmarks.Contains(path))); continue; }
                bool hidden = session.Collapsed.Contains(path);
                rows.Add(new(path, name, "", depth, true, hidden));
                if (!hidden && folder.Items.Count == 0 && unlisted.TryGetValue(path, out int count))
                    rows.Add(new(path + Row.UnlistedName, "", "", depth + 1) { Unlisted = true, Place = count == 1 ? Tr("1 attachment") : Tr("{0} attachments", count.ToString("N0")) });
                else if (!hidden) List(folder, depth + 1);
            }
        }
        List(root, 0);
        TreeButtons.Visibility = Visibility.Visible;
        TreeTitle.Text = Tr("Notes   {0}", (files.Length).ToString("N0"));
        ShowEmpty(rows.Count == 0 && listed ? Tr("Write on the right to make the first note of this vault.") : null, start: true);
        bool returning = displayedQuery.Length > 0;
        displayedQuery = "";
        bool moved = treeDocument != ActiveTab, keepSelection = !returning && !moved;
        treeDocument = ActiveTab;
        if (keepSelection && select == null) select = (FileList.SelectedItem as Row)?.Path;
        bool changed = UpdateRows(rows, keepScroll: !returning && !reveal);
        if (!changed && !reveal && keepSelection && select == (FileList.SelectedItem as Row)?.Path) return;
        int index = visibleRows.IndexOfPath(select);
        if (index < 0) index = visibleRows.IndexOfPath(treeDocument);
        if (FileList.SelectedIndex != index) FileList.SelectedIndex = index;
        if ((reveal || moved) && index >= 0)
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
        int index = visibleRows.IndexOfPath(treeDocument);
        FileList.SelectedIndex = index;
        if (index >= 0) FileList.ScrollIntoView(visibleRows[index]);
    }
    private void SelectRow(Row row)
    {
        if (searchToken != null || displayedQuery != Query.Text.Trim()) return;
        if (row.IsFolder)
        {
            bool opens = session.Collapsed.Remove(row.Path);
            if (!opens) session.Collapsed.Add(row.Path);
            RefreshTree(row.Path);
            Announce(FileList, opens ? Tr("Expanded folder") : Tr("Collapsed folder"));
        }
        else if (row.Source) Guard(() => OpenSheet(row.Path));
        else if (row.Unlisted) ShowAttachments(true, entries.FirstOrDefault(path => ParentPath(path) == ParentPath(row.Path)));
        else if (row.Attachment) Guard(() => OpenAttachment("./" + row.Path));
        else Guard(() => Open(row.Path, query: Query.Text.Trim(), hit: row.SearchMatch));
    }
    // The menu of the list, the settings and the line in a folder change the same choice.
    private void ShowAttachments(bool shown, string? select = null)
    {
        if (session.ShowAttachments == shown) return;
        session.ShowAttachments = shown;
        bool here = select != null && HasFocus(FileList);
        RefreshTree(select);
        if (here) FocusTree();
        if (!IsSmoke) prefs.Persist();
    }
    private void OpenItem(object sender, ItemClickEventArgs e) => SelectRow((Row)e.ClickedItem);
    private void QueryKey(object sender, KeyRoutedEventArgs e)
    {
        if (composingQuery) return;
        if (PageKey(e)) return;
        if (e.Key == VirtualKey.Escape)
        {
            Query.Text = "";
            if (!LeavePanel()) FocusText();
            e.Handled = true;
        }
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
        // The keyboard stays in the field, and Enter opens the row that the arrows chose.
        if (e.Key is VirtualKey.Down or VirtualKey.Up && PressedKey(e.Key).Modifiers == VirtualKeyModifiers.None)
        {
            StepResult(e.Key == VirtualKey.Down ? 1 : -1);
            e.Handled = true;
        }
    }
    private void StepResult(int direction)
    {
        int count = FileList.Items.Count, now = FileList.SelectedIndex;
        if (count == 0) return;
        FileList.SelectedIndex = now < 0 ? (direction > 0 ? 0 : count - 1) : Math.Clamp(now + direction, 0, count - 1);
        justDeleted = false;
        if (FileList.SelectedItem is not Row row) return;
        FileList.ScrollIntoView(row);
        // The keyboard is not on the row, so a screen reader is told.
        Announce(FileList, row.ToString());
    }
    private void ListKey(object sender, KeyRoutedEventArgs e)
    {
        if (PageKey(e)) return;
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

    private async Task Open(string path, string? heading = null, string? query = null, Match? hit = null)
    {
        if (await Show(path, heading, query, hit)) return;
        path = Settled(path);
        // Another program took it away, and the list or a tab still has it.
        var (owner, shown) = (vault, current?.Path);
        string? now = await LookForTab(path);
        if (closed || owner != vault || now != null && shown != current?.Path) return;
        if (now == null || !await Show(now, heading, query, hit)) DropLost(now ?? path);
    }
    // False when the file is not there.
    private async Task<bool> Show(string path, string? heading, string? query, Match? hit)
    {
        bool there = true;
        await Navigate(async () => there = await ShowNote(path, heading, query, hit));
        return there;
    }
    private async Task<bool> ShowNote(string path, string? heading, string? query, Match? hit)
    {
        // A new note can have got its name on the way here. Without one it has no file to read.
        path = Settled(path);
        if (current?.Path != path)
        {
            Note note;
            try { note = await WithLooks(await vault.Read(path)); }
            catch (IOException)
            {
                if (!await vault.Lacks(path)) throw;
                return false;
            }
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
        // The list shows all notes again. The way back brings the search with it.
        if (panelsReady && Query.Text.Length > 0)
        {
            returningTo = null;
            Query.Text = "";
        }
        RevealNotes();
        LeavePanel();
        if (!IsSmoke) prefs.Persist();
        return true;
    }
    private void GoBack(object? sender = null, RoutedEventArgs? e = null) => Guard(ReturnToPrevious);
    private void GoForward(object? sender = null, RoutedEventArgs? e = null) => Guard(() => Revisit(forward, back));
    private Task ReturnToPrevious() => Revisit(back, forward);
    private async Task Revisit(Stack<Visit> from, Stack<Visit> to)
    {
        bool restore = false;
        await Navigate(async () =>
        {
            if (from.Count == 0) return;
            Note? note = null;
            string? trouble = null;
            var unread = new Stack<Visit>();
            Visit? previous;
            while (from.TryPeek(out previous))
            {
                if (!await vault.Lacks(previous.Path))
                {
                    try { note = await vault.Read(previous.Path); break; }
                    catch (IOException problem)
                    {
                        // One note that cannot be read does not end the way to the others.
                        trouble ??= Unread(previous.Path, problem.Message);
                        unread.Push(previous);
                    }
                }
                from.Pop();
            }
            if (note == null || previous == null)
            {
                // With none that can be read, the whole folder may be away for a while.
                foreach (var visit in unread) from.Push(visit);
                UpdateTitle();
                if (trouble != null) Message(trouble, InfoBarSeverity.Error);
                else Message(Tr("The previous note was deleted."));
                return;
            }
            note = await WithLooks(note);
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
        string display = front ?? (current.Version == "" ? Tr("Untitled") : PlainPath(current.Path));
        window.Title = $"{display}   ·   {vault.Name}   /   Sanukite";
        Breadcrumb.Text = display.Replace("/", "  /  ");
        Enable(BackButton, back.Count > 0, FocusText);
        Enable(ForwardButton, forward.Count > 0, FocusText);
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
            var open = ToolButton(label, page || !active || current.Version != "" ? PlainPath(path) : label.Text, () => OpenTab(path));
            // The colours and the pin also stand in the name for a screen reader.
            string name = label.Text;
            if (session.Pinned.Contains(path)) name = Tr("{0}, pinned", name);
            AutomationProperties.SetName(open, active ? Tr("{0}, open now", name) : name);
            if (session.Pinned.Contains(path)) tab.Children.Add(new FontIcon { Glyph = "\uE718", FontSize = 11 });
            SetTabMenu(tab, path);
            EnableTabDrag(tab, open, path);
            if (active) open.Foreground = Themed("JadeBrush");
            tab.Children.Add(open);
            tab.Children.Add(ToolButton(new FontIcon { Glyph = "\uE711", FontSize = 10 }, Tr("Close {0}", label.Text), () => CloseTab(path)));
            Tabs.Children.Add(tab);
            if (!active) continue;
            shownTab = tab;
            tab.Loaded += (_, _) => ShowActiveTab();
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
        // Only the tab in front gives its place to another one. A page gives it to the note behind it.
        bool front = path == ActiveTab && (!IsSource(path) || Unwritten);
        var next = front ? await Beside(path) : null;
        string? page = next is { Note: null } ? next.Value.Path : null;
        if (IsSource(path))
        {
            var note = next?.Note is { } beside && beside.Path != current?.Path ? await WithLooks(beside) : null;
            if (sheet?.Path == path && !await LeaveSheet()) return;
            RemoveTab(path);
            if (note != null) LoadNote(note);
            else UpdateTitle();
        }
        else if (current?.Path == path)
        {
            var note = next?.Note is { } beside ? await WithLooks(beside) : await Neighbour(path);
            RemoveTab(path);
            LoadNote(note, reveal: front && page == null);
        }
        else
        {
            RemoveTab(path);
            UpdateTitle();
        }
        if (page != null && !await OpenPage(page)) DropLost(page);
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
        if (exporting) { Message(Tr("Export in progress.")); return; }
        var owner = vault;
        if (await PickFolder() is not { } folder || closed || vault != owner || exporting) return;
        bool saved = false;
        await Navigate(async () =>
        {
            if (sheetVisible && sheet is { Dirty: true } source)
            {
                await SaveSource();
                if (source.Dirty || source.Saving) return;
            }
            saved = true;
        });
        if (!saved || closed || vault != owner) return;
        // The copying needs nothing of the window, so reading and writing go on.
        exporting = true;
        string words = Tr("Exporting vault…");
        Message(words, stays: true);
        try
        {
            var result = await owner.Call<System.Text.Json.JsonElement>("exportVault", new() { ["directory"] = folder });
            if (!closed) Message(Tr("Exported to {0}", Path.Combine(folder, result.GetProperty("folder").GetString()!)), InfoBarSeverity.Success);
        }
        finally
        {
            exporting = false;
            if (!closed) CloseNotice(words);
        }
    }
    private bool exporting;
    private void NoteMenu(object sender, RoutedEventArgs e)
    {
        if (sheetVisible) { SheetMenu((FrameworkElement)sender); return; }
        var menu = new MenuFlyout();
        void Command(string title, string glyph, Func<Task> action, string key = "") => MenuAction(menu, title, glyph, () => Guard(action), key);
        void Line() => menu.Items.Add(new MenuFlyoutSeparator());
        MenuAction(menu, Tr("Find in note"), "\uE721", () => ShowFind(false), "Ctrl+F");
        MenuAction(menu, Tr("Replace"), "\uE8AB", () => ShowFind(true), "Ctrl+H");
        Line();
        MenuAction(menu, Tr("Rename…"), "\uE8AC", () => Rename(), "F2");
        if (current is { Version.Length: > 0 } note)
        {
            var row = new Row(note.Path, "");
            Command(Tr("Move to…"), "\uE8DE", () => ChooseDestination(row));
            Command(Tr("Duplicate"), "\uE8C8", () => Duplicate(row.Path));
            Command(BookmarkLabel(row.Path), bookmarks.Contains(row.Path) ? "\uE735" : "\uE734", () => ToggleBookmark(row.Path));
            Line();
            Command(Tr("Copy link"), "\uE71B", () => CopyText(LinkFor(row)));
            Command(Tr("Copy path"), "\uE8C8", () => CopyText(row.Path));
            Command(Tr("Show in File Explorer"), "\uE838", () => ShowInExplorer(row));
        }
        else Line();
        Command(Tr("Export as PDF…"), "\uEA90", () => ExportPdf());
        Line();
        Command(Tr("Properties"), "\uE946", EditProperties, "Ctrl+;");
        Command(Tr("Insert template…"), "\uE8A5", InsertTemplate);
        Line();
        Command(Tr("Drafts and history"), "\uE81C", Versions);
        Line();
        Command(Tr("Delete…"), "\uE74D", Delete);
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

    internal sealed record RenameResult(string Path, string Text, string Version, Proposal[] Proposals, string[] Skipped, Relinked[] Updated);

    private Task Delete() => current == null ? Task.CompletedTask : DeleteEntry(new Row(current.Path, ""));
}
