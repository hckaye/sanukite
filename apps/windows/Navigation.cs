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
        if (e.Key is not (VirtualKey.PageDown or VirtualKey.PageUp) || !IsKeyDown(VirtualKey.Control)) return false;
        e.Handled = true;
        Guard(() => MovePage(e.Key == VirtualKey.PageDown));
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
        int at = detail.IndexOf(query, StringComparison.OrdinalIgnoreCase);
        // Keep the match visible even in a narrow rail. Cut at a text element
        // boundary so an emoji or a combining sequence cannot be split in two.
        if (at > 6)
        {
            int[] starts = System.Globalization.StringInfo.ParseCombiningCharacters(detail);
            int hit = Array.BinarySearch(starts, at);
            if (hit < 0) hit = ~hit - 1;
            if (hit > 4) detail = "…" + detail[starts[hit - 4]..];
        }
        return new Row(match.Path, title, detail);
    }

    private async Task SearchAt(string[]? requested)
    {
        lookup.Stop();
        if (composingQuery) return;
        searchToken?.Cancel();
        var owner = vault;
        var q = searchingFor = Query.Text.Trim();
        if (q == "") { displayedQuery = ""; returningTo = null; ResetPages(); RefreshTree(); return; }
        var starts = requested ?? (returningTo?.Query.Trim() == q ? returningTo.PageStarts :
            displayedQuery == q ? pageStarts : [""]);
        var id = Guid.NewGuid().ToString();
        using var cancel = searchToken = new();
        using var registration = cancel.Token.Register(() =>
            Guard(() => owner.Run("cancelSearch", new() { ["searchId"] = id })));
        try
        {
            var page = await owner.Call<MatchPage>("searchPage",
                new() { ["searchId"] = id, ["query"] = q, ["limit"] = PageSize, ["cursor"] = starts[^1] }, cancel.Token);
            if (closed || owner != vault || q != Query.Text.Trim() || cancel.IsCancellationRequested) return;
            var found = page.Items.Select(m => SearchRow(m, q)).ToArray();
            pageStarts = starts;
            nextStart = page.Next;
            int first = (starts.Length - 1) * PageSize;
            bool paged = first > 0 || nextStart != null;
            TreeTitle.Text = found.Length == 0 ? "該当なし" : paged ? $"{first+1:N0}–{first+found.Length:N0} 件" : $"検索結果   {found.Length} 件";
            RefreshFiles.Visibility = Visible(!paged);
            SearchPages.Visibility = Visible(paged);
            PreviousPage.IsEnabled = first > 0;
            NextPage.IsEnabled = nextStart != null;
            displayedQuery = q;
            FileList.ItemsSource = found;
            var previous = returningTo;
            returningTo = null;
            if (found.Length == 0) return;
            var selected = previous?.Query.Trim() == q ? Array.FindIndex(found, r => r.Path == previous.Result) : -1;
            FileList.SelectedIndex = Math.Max(0,selected);
            if (selected < 0) FileList.ScrollIntoView(found[0]);
            if (selected >= 0) DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            {
                if (FileList.ItemsSource == found && owner == vault)
                    Scroller(FileList)?.ChangeView(null, previous!.Scroll, null, true);
            });
        }
        catch (IOException) when (cancel.IsCancellationRequested) { }
        catch (OperationCanceledException) when (cancel.IsCancellationRequested) { }
        finally { if (searchToken == cancel) searchToken = null; }
    }

    // A folder lists its notes in the order of the Vault, then its HTML apps and their sources.
    private sealed class Branch
    {
        public readonly List<(string Path, string Name, Branch? Folder, bool Source)> Items = [];
        public readonly Dictionary<string, Branch> Folders = [];
    }
    private void RefreshTree()
    {
        if (!ready || Query.Text.Trim().Length > 0) return;
        var root = new Branch();
        void Add(string path, bool source)
        {
            var at = root;
            int start = 0;
            for (int slash = path.IndexOf('/'); slash >= 0; slash = path.IndexOf('/', start))
            {
                string prefix = path[..slash];
                if (!at.Folders.TryGetValue(prefix, out var next))
                {
                    at.Folders[prefix] = next = new();
                    at.Items.Add((prefix, path[start..slash], next, false));
                }
                at = next;
                start = slash + 1;
            }
            at.Items.Add((path, source ? path[start..] : Path.GetFileNameWithoutExtension(path), null, source));
        }
        foreach (var path in files) Add(path, false);
        foreach (var path in sources) Add(path, true);
        var rows = new List<Row>();
        void List(Branch branch, int depth)
        {
            foreach (var (path, name, folder, source) in branch.Items)
            {
                if (folder == null) { rows.Add(new(path, name, "", depth, Source: source)); continue; }
                bool hidden = session.Collapsed.Contains(path);
                rows.Add(new(path, name, "", depth, true, hidden));
                if (!hidden) List(folder, depth + 1);
            }
        }
        List(root, 0);
        TreeTitle.Text = files.Length == 0 ? "＋ から新規ノートを作成" : $"ノート   {files.Length:N0}";
        FileList.ItemsSource = rows;
        SelectCurrentFile();
    }
    private void SelectCurrentFile()
    {
        string? shown = sheetVisible ? sheet?.Path : current?.Path;
        if (Query.Text == "" && FileList.ItemsSource is List<Row> rows)
            FileList.SelectedIndex = rows.FindIndex(row => !row.IsFolder && row.Path == shown);
    }
    private void SelectRow(Row row)
    {
        if (searchToken != null || displayedQuery != Query.Text.Trim()) return;
        if (row.IsFolder)
        {
            if (!session.Collapsed.Remove(row.Path)) session.Collapsed.Add(row.Path);
            RefreshTree();
            FileList.SelectedIndex = ((List<Row>)FileList.ItemsSource).FindIndex(r => r.Path == row.Path);
        }
        else if (row.Source) Guard(() => OpenSheet(row.Path));
        else Guard(() => Open(row.Path, query: Query.Text.Trim()));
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
            e.Handled = true;
        }
    }
    private void ListKey(object sender, KeyRoutedEventArgs e)
    {
        if (PageKey(e)) return;
        if (e.Key == VirtualKey.Escape) { Query.Focus(FocusState.Keyboard); e.Handled = true; }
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
    private void Find()
    {
        if (Rail.Visibility != Visibility.Visible) ToggleLeft();
        Query.Focus(FocusState.Keyboard);
        Query.SelectAll();
    }

    private Task Open(string path, string? heading = null, string? query = null) => Navigate(async () =>
    {
        if (current?.Path != path)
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
            int p = current.Text.IndexOf(query, StringComparison.OrdinalIgnoreCase);
            if (p >= 0) Jump(p, query.Length);
        }
        if (!string.IsNullOrEmpty(heading) && current != null)
        {
            var parsed = await vault.Parse(current.Text, current.Path);
            var found = parsed.Headings.FirstOrDefault(h => h.Title.Equals(heading, StringComparison.OrdinalIgnoreCase));
            if (found != null) Jump(found.Start);
            else Message("見出しが見つかりません。");
        }
        RevealNotes();
        if (!IsSmoke) prefs.Persist();
    });
    private void GoBack(object? sender = null, RoutedEventArgs? e = null) => Guard(ReturnToPrevious);
    private async Task ReturnToPrevious()
    {
        bool restore = false;
        await Navigate(async () =>
        {
            if (back.Count == 0) return;
            // Another app or device may have deleted a note since.
            while (back.TryPeek(out var gone) && await vault.Lacks(gone.Path)) back.Pop();
            if (!back.TryPeek(out var previous))
            {
                UpdateTitle();
                Message("前に開いていたノートは削除されています。");
                return;
            }
            var note = await vault.Read(previous.Path);
            back.Pop();
            returningTo = previous;
            Query.Text = previous.Query;
            LoadNote(note, previous.Pos);
            restore = true;
        });
        if (restore) await Search();
    }

    private void UpdateTitle()
    {
        if (current == null) return;
        string? front = sheetVisible ? sheet?.Path : null;
        string display = front ?? (current.Version == "" ? "無題のメモ" : current.Path);
        window.Title = $"{display}   ·   {vault.Name}   /   Sanukite";
        Breadcrumb.Text = display.Replace("/", "  /  ");
        BackButton.IsEnabled = back.Count > 0;
        State.Text = dirty ? "編集中" : (current.Version == "" ? "入力すると自動保存" : syncLabel);
        Tabs.Children.Clear();
        SelectCurrentFile();
        foreach (string path in session.Tabs)
        {
            bool page = IsSource(path);
            bool active = path == (front ?? current.Path);
            var tab = new StackPanel { Orientation = Orientation.Horizontal, Padding = new(3,3,3,4),
                CornerRadius = new(8,8,0,0), Background = active ? Themed("CanvasBrush") : null };
            var label = new TextBlock {
                Text = page ? Path.GetFileName(path) : active && current.Version == "" ? "無題のメモ" : Path.GetFileNameWithoutExtension(path),
                FontSize = 13, MaxWidth = 154, TextTrimming = TextTrimming.CharacterEllipsis,
                FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal
            };
            var open = ToolButton(label, path, () => page ? OpenSheet(path) : Open(path));
            if (active) open.Foreground = Themed("JadeBrush");
            tab.Children.Add(open);
            tab.Children.Add(ToolButton(new FontIcon { Glyph = "\uE711", FontSize = 10 }, "タブを閉じる", () => CloseTab(path)));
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
        if (IsSource(path))
        {
            if (sheet?.Path == path && !await LeaveSheet()) return;
            session.Tabs.Remove(path);
            UpdateTitle();
        }
        else if (current?.Path == path)
        {
            string? next = null;
            foreach (string tab in session.Tabs.Where(p => p != path && !IsSource(p)).Reverse())
                if (!await vault.Lacks(tab)) { next = tab; break; }
            var note = next is null ? Blank() : await vault.Read(next);
            session.Tabs.Remove(path);
            LoadNote(note);
        }
        else
        {
            session.Tabs.Remove(path);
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
    private void VaultMenu(object sender, RoutedEventArgs e)
    {
        var menu = new MenuFlyout();
        Item(menu, "フォルダーを開く…", () => Guard(OpenVault));
        menu.Items.Add(new MenuFlyoutSeparator());
        foreach (var entry in prefs.Vaults)
            Item(menu, entry.Root, () => Guard(() => Navigate(() => Switch(entry.Root))));
        menu.ShowAt((FrameworkElement)sender);
    }

    private void NoteMenu(object sender, RoutedEventArgs e)
    {
        if (sheetVisible) { SheetMenu((FrameworkElement)sender); return; }
        var menu = new MenuFlyout();
        Item(menu, "新規ノート      Ctrl+N", () => NewNote());
        Item(menu, "保存                Ctrl+S", () => Guard(Save));
        Item(menu, "名前・場所を変更      F2", () => Rename());
        Item(menu, "過去の版", () => Guard(History));
        Item(menu, MissingTitle, () => Guard(MissingNotes));
        Item(menu, "下書きの復旧", () => Guard(Drafts));
        Item(menu, "削除…", () => Guard(Delete));
        menu.Items.Add(new MenuFlyoutSeparator());
        Item(menu, "コマンド      Ctrl+P", () => Guard(Palette));
        Item(menu, "Vault を開く…", () => Guard(OpenVault));
        Item(menu, "設定", () => Guard(Settings));
        menu.ShowAt((FrameworkElement)sender);
    }
    private void Rename(object? sender = null, RoutedEventArgs? e = null) => Guard(() => Navigate(async () =>
    {
        if (current == null || sheetVisible) return;
        var input = new TextBox { Text = current.Path[..^3], Header = "サブフォルダーは / で区切ります" };
        input.SelectAll();
        var box = new StackPanel { Spacing = 12 };
        box.Children.Add(input);
        if (current.Version.Length > 0)
        {
            var refs = await vault.Call<string[]>("backlinks", new() { ["path"] = current.Path });
            if (refs.Length > 0) box.Children.Add(Label("名前の変更後、更新できるリンクの差分を確認します。\n" + string.Join("\n", refs.Take(10))));
        }
        if (!await Confirm("名前・場所を変更", box, "保存")) return;
        var to = input.Text.Trim();
        if (to.Length == 0) return;
        if (!to.EndsWith(".md", StringComparison.OrdinalIgnoreCase)) to += ".md";
        if (to != current.Path) await RenameTo(to);
    }));
    private async Task RenameTo(string to)
    {
        if (current == null) return;
        RenameResult? outcome = null;
        if (current.Version != "")
            outcome = await vault.Call<RenameResult>("rename", new() { ["path"] = current.Path, ["version"] = current.Version, ["to"] = to, ["suggestLinks"] = true });
        var note = outcome == null ? await vault.Save(new Note(to, current.Text, ""))
            : new Note(outcome.Path, outcome.Text, outcome.Version);
        session.Tabs.Remove(current.Path);
        var visits = back.Reverse().Select(visit => visit with
        {
            Path = visit.Path == current.Path ? to : visit.Path,
            Result = visit.Result == current.Path ? to : visit.Result,
        }).ToArray();
        back.Clear();
        foreach (var visit in visits) back.Push(visit);
        LoadNote(note, Here);
        if (outcome?.Proposals is { Length: >0 } proposals) await Review(proposals);
        if (outcome?.Skipped is { Length: >0 } skipped) Message("リンクの再確認が必要です。 " + string.Join("、", skipped));
        Guard(Refresh);
        ScheduleSync();
    }

    internal sealed record RenameResult(string Path, string Text, string Version, Proposal[] Proposals, string[] Skipped);

    private Task Delete() => Navigate(async () =>
    {
        if (current is not { Version.Length: > 0 }) return;
        if (!await Confirm("ノートを削除", Label($"「{current.Path}」を削除します。接続中の他の端末にも削除が伝わります。"), "削除")) return;
        await vault.Run("delete", new() { ["path"] = current.Path, ["version"] = current.Version });
        session.Tabs.Remove(current.Path);
        back.Clear();
        LoadNote(Blank());
        Guard(Refresh);
        ScheduleSync();
    });

    private void Attach(object sender, RoutedEventArgs e) => Guard(async () =>
    {
        if (composing || current == null) return;
        var note = current;
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
        foreach (var ext in new[]{".png",".jpeg",".jpg",".gif",".pdf",".webp",".mp3",".mp4",".wav",".heic",".mov"})
            picker.FileTypeFilter.Add(ext);
        var file = await picker.PickSingleFileAsync();
        if (file is null || current?.Path != note.Path || composing) return;
        if ((await file.GetBasicPropertiesAsync()).Size > 50u*1024*1024)
            throw new IOException("50 MiB までの添付を選択してください。");
        var owner = vault;
        var path = "添付/" + file.Name;
        var base64 = await Task.Run(() => Convert.ToBase64String(File.ReadAllBytes(file.Path)));
        var result = await owner.Call<Attached>("attach", new() { ["path"] = path, ["base64"] = base64 });
        if (owner == vault && current?.Path == note.Path && !composing) Insert("![[" + result.Path + "]]");
    });
}
