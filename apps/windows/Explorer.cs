using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private string[] folders = [];
    private Dictionary<string,DateTime> modified = [];
    private Row? dragged;

    private static bool IsValidName(string name) =>
        !string.IsNullOrWhiteSpace(name) && name == name.Trim() && !name.StartsWith('.') &&
        !name.EndsWith('.') && name.IndexOfAny(Path.GetInvalidFileNameChars()) < 0;

    private static string ParentPath(string path) => path.LastIndexOf('/') is int i && i >= 0 ? path[..i] : "";
    private static string JoinPath(string folder, string name) => folder.Length == 0 ? name : $"{folder}/{name}";
    private static bool Within(string path, string folder) => path == folder || path.StartsWith(folder + "/", StringComparison.Ordinal);
    private string AvailableName(string folder, string name, string suffix)
    {
        var used = new HashSet<string>(suffix == "" ? folders : files, StringComparer.OrdinalIgnoreCase);
        var stem = JoinPath(folder, name);
        var path = stem + suffix;
        for (int i = 1; used.Contains(path); i++) path = $"{stem} {i}{suffix}";
        return path;
    }

    private void RevealFolder(string folder)
    {
        if (panelsReady && Query.Text.Length > 0) Query.Text = "";
        bool changed = false;
        for (; folder.Length > 0; folder = ParentPath(folder))
            changed |= session.Collapsed.Remove(folder);
        if (changed) RefreshTree();
    }

    private Row? RowAt(object? source)
    {
        for (var node = source as DependencyObject; node != null && node != FileList; node = VisualTreeHelper.GetParent(node))
            if (node is ListViewItem { Content: Row row } item && FileList.IndexFromContainer(item) >= 0) return row;
        return null;
    }

    private Row? FocusedRow() => RowAt(FocusManager.GetFocusedElement(XamlRoot)) ??
        (FileList.FocusState != FocusState.Unfocused ? FileList.SelectedItem as Row : null);

    private void ConfigureExplorer()
    {
        FileList.ContextRequested += (_, e) =>
        {
            if (!ready || dialogOpen || composing || sourceComposing) return;
            bool pointer = e.TryGetPosition(FileList, out var point);
            var row = RowAt(e.OriginalSource) ?? (pointer ? null : FocusedRow() ?? FileList.SelectedItem as Row);
            e.Handled = true;
            var menu = FileMenu(row);
            if (pointer) menu.ShowAt(FileList, point);
            else menu.ShowAt(row != null && FileList.ContainerFromItem(row) is FrameworkElement item ? item : FileList);
        };
        FileList.AllowDrop = FileList.CanDragItems = true;
        FileList.DragItemsStarting += (_, e) =>
        {
            if (e.Items.FirstOrDefault() is not Row { Source: false } row || composing || sourceComposing ||
                navigating || displayedQuery != Query.Text.Trim()) { e.Cancel = true; return; }
            dragged = row;
            e.Data.SetData("application/x-sanukite-vault-item", "1");
            e.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Link;
        };
        FileList.DragItemsCompleted += (_, _) => dragged = null;
        Editor.DragOver += (_, e) =>
        {
            e.Handled = true;
            e.AcceptedOperation = CanEdit && dragged is { IsFolder: false } ? DataPackageOperation.Link : DataPackageOperation.None;
            if (e.AcceptedOperation == DataPackageOperation.Link) e.DragUIOverride.Caption = Tr("Insert link");
        };
        Editor.Drop += (_, e) =>
        {
            e.Handled = true;
            if (!CanEdit || dragged is not { IsFolder: false } row) return;
            e.AcceptedOperation = DataPackageOperation.Link;
            dragged = null;
            var doc = Editor.TextDocument;
            int at = CharacterAt(e.GetPosition(Editor));
            doc.Selection.SetRange(at, at);
            Insert(LinkFor(row));
        };
        FileList.DragOver += (_, e) =>
        {
            if (!DropTarget(e, out var folder)) return;
            e.AcceptedOperation = DataPackageOperation.Move;
            e.DragUIOverride.Caption = Tr("Move to {0}", folder == "" ? vault.Name : folder);
            e.Handled = true;
        };
        FileList.Drop += (_, e) =>
        {
            if (dragged is not { } row || !DropTarget(e, out var folder)) return;
            dragged = null;
            e.AcceptedOperation = DataPackageOperation.Move;
            e.Handled = true;
            Guard(() => Navigate(() => MoveInto(row, folder)));
        };
    }

    private bool DropTarget(DragEventArgs e, out string folder)
    {
        var target = RowAt(e.OriginalSource);
        folder = target == null ? "" : target.IsFolder ? target.Path : ParentPath(target.Path);
        return dragged is { Editable: true } from && target?.Path != from.Path && CanMoveInto(from, folder);
    }
    private static bool CanMoveInto(Row row, string folder) =>
        folder != ParentPath(row.Path) && (!row.IsFolder || !Within(folder, row.Path));

    private static void MenuAction(MenuFlyout menu, string title, string glyph, Action run, string shortcut = "")
    {
        var item = new MenuFlyoutItem { Text = title, Icon = new FontIcon { Glyph = glyph },
            KeyboardAcceleratorTextOverride = shortcut };
        item.Click += (_, _) => run();
        menu.Items.Add(item);
    }
    private static string LinkFor(Row row) => row.Attachment ? "![[" + row.Path + "]]" : "[[./" + row.Path[..^3] + "]]";
    private MenuFlyout FileMenu(Row? row)
    {
        var menu = new MenuFlyout();
        void Command(string name, string glyph, Func<Task> action, string key = "") =>
            MenuAction(menu, name, glyph, () => Guard(action), key);
        if (row == null || row.IsFolder)
        {
            var folder = row?.Path ?? "";
            Command(Tr("New note"), "\uE8A5", () => CreateNote(folder));
            Command(Tr("New folder"), "\uE8F4", () => NewFolder(folder));
            if (row != null)
                MenuAction(menu, row.Closed ? Tr("Expand") : Tr("Collapse"), row.Closed ? "\uE70D" : "\uE70E", () => SelectRow(row));
            else
            {
                menu.Items.Add(new MenuFlyoutSeparator());
                Command(Tr("Bookmarks"), "\uE734", ShowBookmarks);
                Command(Tr("Open today's note"), "\uE787", DailyNote);
                AddSorting(menu);
                MenuAction(menu, Tr("Collapse all"), "\uE70E", CollapseAll);
                Command(Tr("Refresh"), "\uE72C", Refresh);
            }
        }
        else
        {
            MenuAction(menu, Tr("Open"), "\uE8E5", () => SelectRow(row), "Enter");
            if (!row.Source)
            {
                if (!row.Attachment)
                {
                    Command(BookmarkLabel(row.Path), bookmarks.Contains(row.Path) ? "\uE735" : "\uE734", () => ToggleBookmark(row.Path));
                    Command(Tr("Duplicate"), "\uE8C8", () => Duplicate(row.Path));
                }
                Command(Tr("Copy link"), "\uE71B", () => CopyText(LinkFor(row)));
            }
        }
        if (row is { Editable: true })
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            Command(Tr("Rename"), "\uE8AC", () => RenameEntry(row), "F2");
            Command(Tr("Move to…"), "\uE8DE", () => ChooseDestination(row));
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        if (row != null)
        {
            Command(Tr("Copy relative path"), "\uE8C8", () => CopyText(row.Path));
            Command(Tr("Copy full path"), "\uE943", () => CopyText(Path.GetFullPath(row.Path, vault.Root)));
        }
        Command(Tr("Show in File Explorer"), "\uE838", () => ShowInExplorer(row));
        if (row is { Editable: true })
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            Command(row.IsFolder ? Tr("Delete empty folder…") : Tr("Delete…"), "\uE74D", () => DeleteEntry(row), "Del");
        }
        return menu;
    }

    private static Task CopyText(string text)
    {
        var data = new DataPackage();
        data.SetText(text);
        Clipboard.SetContent(data);
        return Task.CompletedTask;
    }
    private async Task ShowInExplorer(Row? row)
    {
        var folder = await StorageFolder.GetFolderFromPathAsync(row == null ? vault.Root : Path.GetFullPath(ParentPath(row.Path) is { Length: >0 } p ? p : ".", vault.Root));
        var options = new FolderLauncherOptions();
        if (row != null) options.ItemsToSelect.Add(await folder.GetItemAsync(Path.GetFileName(row.Path)));
        if (!await Launcher.LaunchFolderAsync(folder, options)) throw new IOException(Tr("Cannot open File Explorer."));
    }

    private void AddSorting(MenuFlyout menu)
    {
        var sort = new MenuFlyoutSubItem { Text = Tr("Sort by"), Icon = new FontIcon { Glyph = "\uE8CB" } };
        string[] labels = [Tr("Name (A–Z)"), Tr("Name (Z–A)"), Tr("Last modified")];
        foreach (var order in Enum.GetValues<FileOrder>())
        {
            var item = new ToggleMenuFlyoutItem { Text = labels[(int)order], IsChecked = prefs.Order == order };
            item.Click += (_, _) =>
            {
                prefs.Order = order;
                Guard(Refresh);
            };
            sort.Items.Add(item);
        }
        menu.Items.Add(sort);
    }
    private void CollapseAll()
    {
        session.Collapsed = [..folders];
        RefreshTree();
    }
    private void CollapseFolders(object sender, RoutedEventArgs e) => CollapseAll();
    private void FolderClick(object sender, RoutedEventArgs e) => Guard(() => NewFolder(""));
    private void FilesClick(object sender, RoutedEventArgs e) => FileMenu(null).ShowAt((FrameworkElement)sender);

    private Task NewFolder(string parent) => Navigate(async () =>
    {
        var path = await AskName(Tr("New folder"), AvailableName(parent, Tr("Untitled"), ""), true, Tr("Create"));
        if (path == null) return;
        await vault.Run("createFolder", new() { ["path"] = path });
        RevealFolder(path);
        await Refresh();
        if (FileList.ItemsSource is List<Row> rows && rows.FirstOrDefault(r => r.Path == path) is { } row)
        {
            FileList.SelectedItem = row;
            FileList.ScrollIntoView(row);
        }
    });
    private async Task<string?> AskName(string title, string path, bool folder, string action, string[]? links = null)
    {
        var parent = ParentPath(path);
        var input = new TextBox { Header = folder ? Tr("Folder name") : Tr("File name"),
            Text = folder ? Path.GetFileName(path) : Path.GetFileNameWithoutExtension(path), IsSpellCheckEnabled = false };
        var box = Column(input);
        if (links is { Length: >0 }) box.Children.Add(Label(Tr("Linking notes ({0})\n", links.Length) + string.Join("\n", links.Take(10))));
        var result = await Ask(title, box, action, init: dialog =>
        {
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) => { input.Focus(FocusState.Keyboard); input.SelectAll(); };
            input.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = IsValidName(input.Text.Trim());
        });
        if (result != ContentDialogResult.Primary) return null;
        var name = input.Text.Trim();
        if (!IsValidName(name)) return null;
        if (!folder && !name.EndsWith(".md", StringComparison.OrdinalIgnoreCase)) name += ".md";
        return JoinPath(parent, name);
    }
    private Task Duplicate(string path) => Navigate(async () =>
    {
        var note = await EntryNote(path);
        var to = AvailableName(ParentPath(path), Tr("{0} copy", Path.GetFileNameWithoutExtension(path)), ".md");
        var copy = await vault.Call<Note>("duplicate", new() { ["path"] = path, ["to"] = to, ["version"] = note.Version });
        RememberBack();
        RevealFolder(ParentPath(to));
        LoadNote(copy);
        await Refresh();
        ScheduleSync();
    });
    private Task<Note> EntryNote(string path) => current?.Path == path ? Task.FromResult(current) : vault.Read(path);
    private Task RenameEntry(Row row) => Navigate(async () =>
    {
        var note = row.IsFolder ? null : await EntryNote(row.Path);
        var links = note is { Version.Length: > 0 } ? await vault.Call<string[]>("backlinks", new() { ["path"] = row.Path }) : null;
        var to = await AskName(Tr("Rename"), row.Path, row.IsFolder, Tr("Save"), links);
        if (to == null || to == row.Path) return;
        if (note != null) await RenameNote(note, to);
        else await MoveFolder(row.Path, to);
    });
    private Task ChooseDestination(Row row) => Navigate(async () =>
    {
        var parents = await vault.Call<string[]>("folders");
        var options = parents.Prepend("").Where(folder => CanMoveInto(row, folder)).Select(folder => "/" + folder).ToArray();
        if (await Pick(Tr("Move to…"), options) is string target) await MoveInto(row, target[1..]);
    });
    private async Task MoveInto(Row row, string parent)
    {
        if (!CanMoveInto(row, parent)) return;
        string to = JoinPath(parent, Path.GetFileName(row.Path));
        if (row.IsFolder) await MoveFolder(row.Path, to);
        else await RenameNote(await EntryNote(row.Path), to);
    }

    internal sealed record LinkChanges(Proposal[] Proposals, string[] Skipped);
    private async Task MoveFolder(string path, string to)
    {
        if (sheet != null && Within(sheet.Path, path) && !await LeaveSheet()) return;
        var links = await vault.Call<LinkChanges>("moveFolder", new() { ["path"] = path, ["to"] = to });
        RemapPaths(path, to);
        if (current != null && Within(current.Path, path))
        {
            current = current with { Path = to + current.Path[path.Length..] };
            if (current.Version.Length > 0) session.Active = current.Path;
        }
        await FinishMove(to, links);
    }
    private async Task RenameNote(Note source, string to)
    {
        LinkChanges? links = null;
        Note saved;
        if (source.Version.Length == 0)
            saved = await vault.Save(source with { Path = to });
        else
        {
            var result = await vault.Call<RenameResult>("rename",
                new() { ["path"] = source.Path, ["to"] = to, ["version"] = source.Version, ["suggestLinks"] = true });
            saved = new(result.Path, result.Text, result.Version);
            links = new(result.Proposals, result.Skipped);
        }
        RemapPaths(source.Path, to);
        if (current?.Path == source.Path)
        {
            current = saved;
            session.Active = saved.Path;
        }
        await FinishMove(to, links);
    }
    private async Task FinishMove(string path, LinkChanges? changes)
    {
        RevealFolder(ParentPath(path));
        UpdateTitle();
        if (!IsSmoke) prefs.Persist();
        await Refresh();
        Schedule(syntax, 1);
        ScheduleSync();
        if (changes?.Proposals is { Length: >0 } proposals) await Review(proposals);
        if (changes?.Skipped is { Length: >0 } skipped)
            Message(Tr("Could not update links in: ") + string.Join(", ", skipped));
    }
    private void RemapPaths(string from, string to)
    {
        string Map(string name) => Within(name, from) ? to + name[from.Length..] : name;
        session.Tabs = session.Tabs.Select(Map).Distinct().ToList();
        foreach (var (path, position) in session.Positions.Where(p => Within(p.Key, from)).ToArray())
        {
            session.Positions.Remove(path);
            session.Positions[Map(path)] = position;
        }
        session.Collapsed = session.Collapsed.Select(Map).ToHashSet();
        session.Pinned = session.Pinned.Select(Map).ToHashSet();
        var closed = recentlyClosed.Reverse().Select(Map).ToArray();
        recentlyClosed.Clear();
        foreach (var name in closed) recentlyClosed.Push(name);
        session.AttachmentFolder = Map(session.AttachmentFolder);
        foreach (var history in new[] { back, forward })
        {
            var entries = history.Reverse().ToArray();
            history.Clear();
            foreach (var entry in entries)
                history.Push(entry with { Path = Map(entry.Path), Result = entry.Result == null ? null : Map(entry.Result) });
        }
    }

    private Task DeleteEntry(Row row) => Navigate(async () =>
    {
        if (row.IsFolder)
        {
            if (!await Confirm(Tr("Delete empty folder"), Label(Tr("Delete “{0}”?", row.Path)), Tr("Delete"))) return;
            await vault.Run("deleteFolder", new() { ["path"] = row.Path });
            session.Collapsed.Remove(row.Path);
        }
        else
        {
            var note = await EntryNote(row.Path);
            if (note.Version.Length == 0) return;
            string question = session.Peer == null ? Tr("Delete “{0}”?", row.Path)
                : Tr("Delete “{0}”? This also deletes it on synced devices.", row.Path);
            if (!await Confirm(Tr("Delete note"), Label(question), Tr("Delete"))) return;
            await vault.Run("delete", new() { ["path"] = row.Path, ["version"] = note.Version });
            session.Tabs.Remove(row.Path);
            session.Pinned.Remove(row.Path);
            session.Positions.Remove(row.Path);
            if (current?.Path == row.Path)
            {
                var next = session.Tabs.LastOrDefault(p => !IsSource(p) && files.Contains(p));
                LoadNote(next == null ? Blank() : await vault.Read(next), reveal: false);
            }
            else UpdateTitle();
            ScheduleSync();
        }
        await Refresh();
    });
}
