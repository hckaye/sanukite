using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Storage;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private string[] folders = [];
    // Remembered for each vault. Without a choice the order of an earlier version stays.
    private FileOrder Sorting => session.Order ?? prefs.Order;
    private static string[] SortLabels => [Tr("Name (A to Z)"), Tr("Name (Z to A)"), Tr("Latest change first")];
    private Row? dragged;
    private sealed record TreePress(Row Row, uint Pointer, Point Start)
    {
        public bool Moved(Point point) => Math.Abs(point.X - Start.X) >= 6 || Math.Abs(point.Y - Start.Y) >= 6;
    }
    private TreePress? treePress;
    private Grid? dropHighlight;
    private Brush? dropBackground;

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

    private void RevealFolder(string folder, bool refresh = true)
    {
        if (panelsReady && Query.Text.Length > 0) Query.Text = "";
        bool changed = false;
        for (; folder.Length > 0; folder = ParentPath(folder))
            changed |= session.Collapsed.Remove(folder);
        if (changed && refresh) RefreshTree();
    }

    private bool inTree, justDeleted;
    // The keyboard stays in the list after something was done to one of its rows. In the text the
    // next key would change the open note.
    private async Task FromTree(Func<Task> action)
    {
        inTree = true;
        var open = current;
        try { await action(); }
        finally
        {
            inTree = false;
            if (!closed && !dialogOpen)
            {
                // Where the last note went, the new one waits for its first words.
                if (current != open && current is { Version: "", Text: "" }) FocusText();
                else FocusTree();
            }
        }
    }
    // A note that was just made stands in the list before the vault is read again.
    private void ListNote(string path)
    {
        AddEntry(path);
        if (panelsReady) RefreshTree(path, reveal: true);
        Guard(Refresh);
    }
    private void FocusTree()
    {
        if (Rail.Visibility != Visibility.Visible) FocusEditor();
        else if (FileList.SelectedItem is { } row && FileList.ContainerFromItem(row) is ListViewItem item) item.Focus(FocusState.Programmatic);
        else FileList.Focus(FocusState.Programmatic);
    }

    private Row? RowAt(object? source)
    {
        for (var node = source as DependencyObject; node != null && node != FileList; node = VisualTreeHelper.GetParent(node))
            if (node is ListViewItem { Content: Row row } item && FileList.IndexFromContainer(item) >= 0) return row;
        return null;
    }

    private Row? FocusedRow() => RowAt(FocusManager.GetFocusedElement(XamlRoot)) ??
        (FileList.FocusState != FocusState.Unfocused ? FileList.SelectedItem as Row : null);

    private bool CanDragEntry => ready && !closed && !closing && !composing && !sourceComposing &&
        !composingQuery && !navigating && !dialogOpen && displayedQuery == Query.Text.Trim();

    private void ConfigureExplorer()
    {
        // Keep row coordinates stable during folder expansion, moves and search updates.
        FileList.ItemContainerTransitions = new();
        FileList.ItemsSource = visibleRows;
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
        TreeHeader.AllowDrop = FileList.AllowDrop = FileList.CanDragItems = true;
        FileList.ContainerContentChanging += (_, e) =>
        {
            var item = e.ItemContainer;
            item.AllowDrop = !e.InRecycleQueue && e.Item is Row { IsFolder: true };
            // The name of the row says whether a folder is open. How deep it stands is seen by its margin only.
            if (!e.InRecycleQueue && e.Item is Row row) AutomationProperties.SetLevel(item, row.Depth + 1);
            if (dropHighlight != null && item.ContentTemplateRoot == dropHighlight) HighlightDrop(null);
        };
        FileList.AddHandler(PointerPressedEvent, new PointerEventHandler((_, e) =>
        {
            justDeleted = false;
            if (dragged != null) return;
            EndDrag();
            if (!CanDragEntry || e.Pointer.PointerDeviceType != Microsoft.UI.Input.PointerDeviceType.Mouse ||
                RowAt(e.OriginalSource) is not { Editable: true } row) return;
            var point = e.GetCurrentPoint(FileList);
            if (point.Properties.IsLeftButtonPressed) treePress = new(row, e.Pointer.PointerId, point.Position);
        }), true);
        FileList.DragItemsStarting += (_, e) =>
        {
            if (!CanDragEntry || e.Items.FirstOrDefault() is not Row { Editable: true } row)
            {
                e.Cancel = true;
                EndDrag();
                return;
            }
            dragged = row;
            e.Data.SetData("application/x-sanukite-vault-item", "1");
            e.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Link;
        };
        FileList.DragItemsCompleted += (_, _) => { if (dragged != null) EndDrag(); };
        // A short mouse drag can end before WinUI sends DragItemsStarting or Drop.
        // Never infer a drop from the last hover, capture loss or a canceled drag.
        Shell.AddHandler(PointerMovedEvent, new PointerEventHandler(TrackTreeDrag), true);
        Shell.AddHandler(PointerReleasedEvent, new PointerEventHandler(FinishTreeDrag), true);
        Shell.AddHandler(PointerCanceledEvent, new PointerEventHandler((_, e) =>
        {
            if (treePress?.Pointer == e.Pointer.PointerId) CancelTreePress();
        }), true);
        Shell.AddHandler(PointerCaptureLostEvent, new PointerEventHandler((_, e) =>
        {
            if (dragged != null || treePress is not { } press || press.Pointer != e.Pointer.PointerId) return;
            // ListViewItem can release capture as PointerReleased bubbles up to the shell.
            DispatcherQueue.TryEnqueue(() =>
            {
                if (dragged == null && ReferenceEquals(treePress, press)) CancelTreePress();
            });
        }), true);
        Shell.AddHandler(KeyDownEvent, new KeyEventHandler((_, e) =>
        {
            if (e.Key != VirtualKey.Escape) return;
            bool dragging = dragged != null;
            EndDrag();
            if (!e.Handled && !dragging) e.Handled = StepBack();
        }), true);
        // Native item presenters can handle routed drag events before they reach the list.
        foreach (UIElement area in new UIElement[] { FileList, TreeHeader })
        {
            area.AddHandler(UIElement.DragEnterEvent, new DragEventHandler(PreviewMove), true);
            area.AddHandler(UIElement.DragOverEvent, new DragEventHandler(PreviewMove), true);
            area.AddHandler(UIElement.DragLeaveEvent, new DragEventHandler((_, _) => HighlightDrop(null)), true);
            area.AddHandler(UIElement.DropEvent, new DragEventHandler(DropEntry), true);
        }
        Editor.AddHandler(UIElement.DragOverEvent, new DragEventHandler((_, e) =>
        {
            HighlightDrop(null);
            e.Handled = true;
            bool files = CanEdit && dragged == null && Brings(e.DataView);
            if (!files && CanEdit && dragged == null && e.DataView.Contains(StandardDataFormats.Text)) { OverText(e); return; }
            e.AcceptedOperation = files ? DataPackageOperation.Copy
                : CanEdit && dragged is { IsFolder: false } ? DataPackageOperation.Link : DataPackageOperation.None;
            if (e.AcceptedOperation == DataPackageOperation.None) return;
            e.DragUIOverride.Caption = files ? Tr("Attach") : Tr("Insert link");
            MarkDrop(e);
        }), true);
        Editor.AddHandler(UIElement.DropEvent, new DragEventHandler((_, e) =>
        {
            e.Handled = true;
            if (CanEdit && dragged == null && Brings(e.DataView)) { DropFiles(e); return; }
            if (CanEdit && dragged == null && e.DataView.Contains(StandardDataFormats.Text)) { DropText(e); return; }
            if (!CanEdit || dragged is not { IsFolder: false } row) return;
            e.AcceptedOperation = DataPackageOperation.Link;
            DropLink(row, TakeMark(e));
        }), true);
    }

    private static bool Over(PointerRoutedEventArgs e, FrameworkElement element)
    {
        var p = e.GetCurrentPoint(element).Position;
        return element.Visibility == Visibility.Visible && p.X >= 0 && p.Y >= 0 &&
            p.X < element.ActualWidth && p.Y < element.ActualHeight;
    }
    private void TrackTreeDrag(object sender, PointerRoutedEventArgs e)
    {
        if (treePress is not { } press || press.Pointer != e.Pointer.PointerId) return;
        var point = e.GetCurrentPoint(FileList);
        if (!point.Properties.IsLeftButtonPressed) { CancelTreePress(); return; }
        if (dragged == null && !press.Moved(point.Position)) { HighlightDrop(null); return; }
        DropTarget(dragged ?? press.Row, Over(e, TreeHeader), point.Position, out _, out var zone);
        HighlightDrop(zone);
    }
    private void FinishTreeDrag(object sender, PointerRoutedEventArgs e)
    {
        if (treePress is not { } press || press.Pointer != e.Pointer.PointerId) return;
        var point = e.GetCurrentPoint(FileList);
        if (point.Properties.IsLeftButtonPressed) return;
        var row = dragged ?? press.Row;
        CancelTreePress();
        if (!CanDragEntry || (dragged == null && !press.Moved(point.Position))) return;
        if (CanEdit && !row.IsFolder && Over(e, Editor))
            DropLink(row, DropPlace(e.GetCurrentPoint(Editor).Position));
        else if (!DropMove(row, Over(e, TreeHeader), point.Position)) return;
        e.Handled = true;
    }
    private void CancelTreePress()
    {
        treePress = null;
        if (dragged == null) HighlightDrop(null);
    }
    private void DropLink(Row row, int at)
    {
        EndDrag();
        Editor.TextDocument.Selection.SetRange(at, at);
        PutLinks(LinkFor(row), at, at);
        FocusEditor();
    }
    private void EndDrag()
    {
        dragged = null;
        CancelTreePress();
    }
    private void HighlightDrop(Grid? zone)
    {
        if (dropHighlight == zone) return;
        if (dropHighlight != null) dropHighlight.Background = dropBackground;
        dropHighlight = zone;
        dropBackground = zone?.Background;
        if (zone != null) zone.Background = Toned("SidebarDropBrush", "Default");
    }
    // The original source can be the list's ScrollViewer, even over a folder.
    // Hit-test the full width of a realized row, including its indentation.
    private bool TryDropRow(Point point, out ListViewItem? hit)
    {
        hit = null;
        if (point.X < 0 || point.X >= FileList.ActualWidth || point.Y < 0 || point.Y >= FileList.ActualHeight ||
            FileList.ItemsPanelRoot is not { } panel) return false;
        // The panel's visible index range can lag the layout after a branch is folded.
        bool belowLast = false;
        foreach (var child in panel.Children)
        {
            if (child is not ListViewItem { Visibility: Visibility.Visible, ActualHeight: > 0 } item) continue;
            double y = item.TransformToVisual(FileList).TransformPoint(default).Y;
            if (point.Y < y) continue;
            int index = FileList.IndexFromContainer(item);
            if (index < 0 || index >= visibleRows.Count) continue;
            if (point.Y < y + item.ActualHeight) { hit = item; return true; }
            if (index == visibleRows.Count - 1) belowLast = true;
        }
        return belowLast;
    }
    private bool DropTarget(Row from, bool header, Point point, out string folder, out Grid? zone)
    {
        folder = "";
        zone = null;
        if (!from.Editable || !CanDragEntry) return false;
        ListViewItem? hit = null;
        if (!header && !TryDropRow(point, out hit)) return false;
        if (hit != null)
        {
            var target = visibleRows[FileList.IndexFromContainer(hit)];
            folder = target.IsFolder ? target.Path : ParentPath(target.Path);
            if (!target.IsFolder && folder != "")
            {
                string parent = folder;
                hit = FileList.ItemsPanelRoot.Children.OfType<ListViewItem>()
                    .FirstOrDefault(i => i.Content is Row { IsFolder: true } r && r.Path == parent) ?? hit;
            }
        }
        if (!CanMoveInto(from, folder)) return false;
        zone = folder == "" ? TreeHeader : hit?.ContentTemplateRoot as Grid;
        return true;
    }
    private void PreviewMove(object sender, DragEventArgs e)
    {
        if (dragged is not { } row) return;
        bool valid = DropTarget(row, ReferenceEquals(sender, TreeHeader), e.GetPosition(FileList), out var folder, out var zone);
        HighlightDrop(zone);
        e.AcceptedOperation = valid ? DataPackageOperation.Move : DataPackageOperation.None;
        if (valid) e.DragUIOverride.Caption = Tr("Move to {0}", folder == "" ? Tr("Vault root") : folder);
        e.Handled = true;
    }
    private void DropEntry(object sender, DragEventArgs e)
    {
        if (dragged is not { } row) return;
        e.Handled = true;
        e.AcceptedOperation = DropMove(row, ReferenceEquals(sender, TreeHeader), e.GetPosition(FileList))
            ? DataPackageOperation.Move : DataPackageOperation.None;
    }
    private bool DropMove(Row row, bool header, Point point)
    {
        if (!DropTarget(row, header, point, out var folder, out _)) return false;
        EndDrag();
        Guard(() => Navigate(() => MoveInto(Settled(row), folder), focusEditor: false));
        return true;
    }
    private static bool CanMoveInto(Row row, string folder) =>
        folder != ParentPath(row.Path) && (!row.IsFolder || !Within(folder, row.Path));

    private static void MenuAction(MenuFlyout menu, string title, string glyph, Action run, string shortcut = "")
    {
        var item = new MenuFlyoutItem { Text = title, KeyboardAcceleratorTextOverride = UiText.Shortcut(shortcut) };
        if (glyph.Length > 0) item.Icon = new FontIcon { Glyph = glyph };
        item.Click += (_, _) => run();
        menu.Items.Add(item);
    }
    private static string LinkFor(Row row) => row.Attachment ? "![[" + row.Path + "]]" : "[[./" + row.Path[..^3] + "]]";
    private MenuFlyout FileMenu(Row? row)
    {
        // The line for the attachments of a folder has the menu of that folder.
        if (row is { Unlisted: true }) row = visibleRows.FirstOrDefault(folder => folder.Path == ParentPath(row.Path));
        var menu = new MenuFlyout();
        void Command(string name, string glyph, Func<Task> action, string key = "") =>
            MenuAction(menu, name, glyph, () => Guard(action), key);
        if (row == null || row.IsFolder)
        {
            var folder = row?.Path ?? "";
            Command(Tr("New note"), "\uE8A5", () => CreateNote(folder));
            Command(Tr("New folder"), "\uE8F4", () => FromTree(() => NewFolder(folder)));
            if (row != null)
                MenuAction(menu, row.Closed ? Tr("Expand") : Tr("Collapse"), row.Closed ? "\uE70D" : "\uE70E", () => SelectRow(row));
            else
            {
                menu.Items.Add(new MenuFlyoutSeparator());
                Command(Tr("Open today’s note"), "\uE787", DailyNote);
                Command(Tr("Bookmarks"), "\uE734", ShowBookmarks);
                Command(Tr("Tags"), "\uE8EC", ShowTags);
                Command(Tr("Graph"), "\uE8AB", () => ShowGraph(false), "Ctrl+G");
                menu.Items.Add(new MenuFlyoutSeparator());
                AddSorting(menu);
                var attached = new ToggleMenuFlyoutItem { Text = Tr("Show attachments"), IsChecked = session.ShowAttachments };
                attached.Click += (_, _) => ShowAttachments(!session.ShowAttachments);
                menu.Items.Add(attached);
                MenuAction(menu, Tr("Collapse all"), "\uE70E", CollapseAll);
                MenuAction(menu, Tr("Expand all"), "\uE70D", ExpandAll);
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
                    Command(BookmarkLabel(row.Path), bookmarks.Contains(row.Path) ? "\uE735" : "\uE734", () => FromTree(() => ToggleBookmark(row.Path)));
                    Command(Tr("Duplicate"), "\uE8C8", () => Duplicate(row.Path));
                    Command(Tr("Export as PDF…"), "\uEA90", () => ExportPdf(row.Path));
                }
                Command(Tr("Copy link"), "\uE71B", () => CopyText(LinkFor(row)));
            }
        }
        if (row is { Editable: true })
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            Command(Tr("Rename…"), "\uE8AC", () => FromTree(() => RenameEntry(row)), "F2");
            Command(Tr("Move to…"), "\uE8DE", () => FromTree(() => ChooseDestination(row)));
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        if (row != null)
        {
            Command(Tr("Copy path"), "\uE8C8", () => CopyText(row.Path));
            Command(Tr("Copy full path"), "\uE943", () => CopyText(Path.GetFullPath(row.Path, vault.Root)));
        }
        Command(Tr("Show in File Explorer"), "\uE838", () => ShowInExplorer(row));
        if (row == null) Command(Tr("Export vault…"), "\uE898", ExportVault);
        if (row is { Editable: true })
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            Command(Tr("Delete…"), "\uE74D", () => FromTree(() => DeleteEntry(row)), "Del");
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
        foreach (var order in Enum.GetValues<FileOrder>())
        {
            var item = new ToggleMenuFlyoutItem { Text = SortLabels[(int)order], IsChecked = Sorting == order };
            item.Click += (_, _) => SortBy(order);
            sort.Items.Add(item);
        }
        menu.Items.Add(sort);
    }
    private void SortBy(FileOrder order)
    {
        session.Order = order;
        if (!IsSmoke) prefs.Persist();
        Guard(Refresh);
    }
    private void ExpandAll()
    {
        session.Collapsed.Clear();
        RefreshTree();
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
        RevealFolder(path, refresh: false);
        await Refresh();
        if (visibleRows.FirstOrDefault(r => r.Path == path) is { } row)
        {
            FileList.SelectedItem = row;
            FileList.ScrollIntoView(row);
        }
    });
    // What is wrong with a name stands below it while it is written, and the dialog stays until the
    // name can be used. from is the present path of an entry that gets another name.
    private async Task<string?> AskName(string title, string path, bool folder, string action, string? from = null, string[]? links = null)
    {
        var owner = vault;
        var parent = ParentPath(path);
        // A note is called without its ending. An attachment shows it and keeps it, whatever is typed.
        bool note = !folder && path.EndsWith(".md", StringComparison.OrdinalIgnoreCase);
        string ending = folder ? "" : note ? ".md" : Path.GetExtension(path);
        var input = new TextBox { Header = folder ? Tr("Folder name") : Tr("File name"),
            Text = note ? Path.GetFileNameWithoutExtension(path) : Path.GetFileName(path), IsSpellCheckEnabled = false };
        var problem = Label("");
        problem.Foreground = Themed("WarningBrush");
        problem.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(problem, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        string Place()
        {
            string name = input.Text.Trim();
            return JoinPath(parent, name.Length == 0 || name.EndsWith(ending, StringComparison.OrdinalIgnoreCase) ? name : name + ending);
        }
        int asked = 0;
        // Whether the name can be used. A late answer about an earlier name changes nothing, and is null.
        async Task<bool?> Fits(ContentDialog dialog)
        {
            int ticket = ++asked;
            bool empty = input.Text.Trim().Length == 0;
            string? reason = null;
            // The folder is changed by moving, so a slash is part of no name.
            if (input.Text.Contains('/')) reason = Tr("A name cannot contain “{0}”.", "/");
            else if (!empty)
            {
                try { reason = (await owner.Call<JsonElement>("checkName", new() { ["path"] = Place(), ["from"] = from })).GetString(); }
                catch (IOException error) { reason = error.Message; }
            }
            if (ticket != asked) return null;
            problem.Text = reason ?? "";
            problem.Visibility = Visible(reason != null);
            return dialog.IsPrimaryButtonEnabled = !empty && reason == null;
        }
        var box = Column(input, problem);
        if (links is { Length: >0 }) box.Children.Add(Label(Tr("Linking notes ({0})\n", links.Length) + string.Join("\n", links.Take(10).Select(PlainPath))));
        var result = await Ask(title, box, action, init: dialog =>
        {
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) => { input.Focus(FocusState.Keyboard); input.Select(0, input.Text.Length - (note ? 0 : ending.Length)); };
            dialog.IsPrimaryButtonEnabled = input.Text.Trim().Length > 0;
            input.TextChanged += (_, _) => Guard(() => Fits(dialog));
            dialog.PrimaryButtonClick += async (_, args) =>
            {
                // Enter can come before the answer about the last letter.
                var deferral = args.GetDeferral();
                try
                {
                    bool? fits;
                    do fits = await Fits(dialog); while (fits == null);
                    args.Cancel = fits == false;
                }
                finally { deferral.Complete(); }
            };
        });
        return result == ContentDialogResult.Primary ? Place() : null;
    }
    private Task Duplicate(string path) => Navigate(async () =>
    {
        path = Settled(path);
        var note = await EntryNote(path);
        var to = AvailableName(ParentPath(path), Tr("{0} copy", Path.GetFileNameWithoutExtension(path)), ".md");
        var copy = await vault.Call<Note>("duplicate", new() { ["path"] = path, ["to"] = to, ["version"] = note.Version });
        RememberBack();
        RevealFolder(ParentPath(to), refresh: false);
        LoadNote(copy);
        ListNote(copy.Path);
        ScheduleSync();
    });
    private Task<Note> EntryNote(string path) => current?.Path == path ? Task.FromResult(current) : vault.Read(path);
    private Task RenameEntry(Row row) => Navigate(async () =>
    {
        row = Settled(row);
        var note = row.IsFolder || row.Attachment ? null : await EntryNote(row.Path);
        var links = row.Attachment || note is { Version.Length: > 0 } ? await vault.Call<string[]>("backlinks", new() { ["path"] = row.Path }) : null;
        var to = await AskName(Tr("Rename"), row.Path, row.IsFolder, Tr("Save"), row.Path, links);
        if (to == null || to == row.Path) return;
        if (note != null) await RenameNote(note, to);
        else if (row.Attachment) await MoveAttachment(row.Path, to);
        else await MoveFolder(row.Path, to);
    });
    private Task ChooseDestination(Row row) => Navigate(async () =>
    {
        row = Settled(row);
        var parents = await vault.Call<string[]>("folders");
        var options = parents.Prepend("").Where(folder => CanMoveInto(row, folder)).Select(folder => "/" + folder).ToArray();
        if (await Pick(Tr("Move to…"), options, folder => (folder == "/" ? Tr("Vault root") : folder[1..], "")) is string target)
            await MoveInto(row, target[1..]);
    });
    private async Task MoveInto(Row row, string parent)
    {
        if (!CanMoveInto(row, parent)) return;
        string to = JoinPath(parent, Path.GetFileName(row.Path));
        if (row.IsFolder) await MoveFolder(row.Path, to);
        else if (row.Attachment) await MoveAttachment(row.Path, to);
        else await RenameNote(await EntryNote(row.Path), to);
    }

    // A note whose links were changed along with a move. The id takes the change back.
    internal sealed record Relinked(string Id, string Path, string Version);
    // The notes that were changed, those whose change waits for a decision, and those that stay as they are.
    internal sealed record LinkChanges(Proposal[] Proposals, string[] Skipped, Relinked[] Updated)
    {
        public string[] Ids => [.. Updated.Select(note => note.Id), .. Proposals.Select(item => item.Id)];
    }
    // The links change with the move. Taken are the changes of a move that goes back, and they go with it.
    // A folder has no version.
    private static (string Op, JsonObject Fields) Move(string path, string to, string? version, string[]? taken) =>
        (taken != null ? "undoMove" : version == null ? "moveFolder" : "rename", new()
        {
            ["path"] = path, ["to"] = to, ["version"] = version, ["folder"] = version == null,
            ["links"] = taken == null ? "update" : new JsonArray([.. taken.Select(id => (JsonNode?)id)])
        });
    private async Task MoveFolder(string path, string to, string[]? taken = null)
    {
        if (sheet != null && Within(sheet.Path, path) && !await LeaveSheet()) return;
        var (op, fields) = Move(path, to, null, taken);
        var links = await vault.Call<LinkChanges>(op, fields);
        RemapPaths(path, to);
        if (current != null && Within(current.Path, path))
        {
            current = current with { Path = to + current.Path[path.Length..] };
            if (current.Version.Length > 0) session.Active = current.Path;
        }
        await FinishMove(path, to, links, taken != null ? null : ids => MoveFolder(to, path, ids));
    }
    // What the core asks for before an attachment gets another name or goes.
    private async Task<string> FileVersion(string path) =>
        (await vault.Call<AttachmentFile>("attachmentFile", new() { ["path"] = "./" + path, ["version"] = true })).Version ?? "";
    private async Task MoveAttachment(string path, string to, string[]? taken = null)
    {
        var (op, fields) = Move(path, to, await FileVersion(path), taken);
        var result = await vault.Call<RenameResult>(op, fields);
        RemapPaths(path, to);
        await FinishMove(path, to, new(result.Proposals, result.Skipped, result.Updated), taken != null ? null : ids => MoveAttachment(to, path, ids));
    }
    private async Task RenameNote(Note source, string to, string[]? taken = null)
    {
        LinkChanges? links = null;
        Note saved;
        if (source.Version.Length == 0)
            saved = await vault.Save(source with { Path = to });
        else
        {
            var (op, fields) = Move(source.Path, to, source.Version, taken);
            var result = await vault.Call<RenameResult>(op, fields);
            saved = new(result.Path, result.Text, result.Version);
            links = new(result.Proposals, result.Skipped, result.Updated);
        }
        RemapPaths(source.Path, to);
        AddEntry(to);
        if (current?.Path == source.Path)
        {
            session.Active = saved.Path;
            current = current with { Path = saved.Path };
            // A link of the note to itself changes too, and then the page shows it.
            if (links != null && saved.Text != current.Text) LoadNote(saved, Here, reveal: false);
            else current = saved;
        }
        await FinishMove(source.Path, to, links, taken != null ? null : async ids => await RenameNote(await EntryNote(to), source.Path, ids));
    }
    // Back takes the move back together with these changes of links. A move that goes back has none.
    private async Task FinishMove(string from, string path, LinkChanges? changes, Func<string[], Task>? back)
    {
        // The core has committed the move. Show it now and coalesce the full scan
        // with the filesystem notifications, outside the navigation lock.
        scanTicket++;
        rescan = true;
        ScheduleCheck();
        RevealFolder(ParentPath(path), refresh: false);
        RefreshTree(path, reveal: true);
        UpdateTitle();
        if (!IsSmoke) prefs.Persist();
        Schedule(syntax, 1);
        ScheduleSync();
        // A new note only got its name.
        if (changes == null) return;
        await ReadAgain();
        Guard(CountSuggestions);
        string words = MoveWords(from, path, back == null ? 0 : changes.Updated.Length);
        if (changes.Skipped.Length > 0) words += "\n" + Tr("Could not update links in: ") + string.Join(", ", changes.Skipped.Select(PlainPath));
        var severity = changes.Skipped.Length == 0 ? InfoBarSeverity.Informational : InfoBarSeverity.Warning;
        (string, Action)? waiting = changes.Proposals.Length == 0 ? null : (Tr("Suggested changes"), () => Guard(Changes));
        if (back != null) OfferUndo(words, () => back(changes.Ids), severity, other: waiting);
        else Message(words, severity, other: waiting);
    }
    private static string MoveWords(string from, string path, int linking)
    {
        string parent = ParentPath(path), name = NoteTitle(path), count = linking.ToString("N0");
        bool renamed = parent == ParentPath(from);
        return linking switch
        {
            0 when renamed => Tr("Renamed to {0}.", name),
            0 => parent == "" ? Tr("Moved to the top of the vault.") : Tr("Moved to {0}.", parent),
            1 => renamed ? Tr("Renamed “{0}” and updated links in 1 note.", name) : Tr("Moved “{0}” and updated links in 1 note.", name),
            _ => renamed ? Tr("Renamed “{0}” and updated links in {1} notes.", name, count) : Tr("Moved “{0}” and updated links in {1} notes.", name, count)
        };
    }
    // The links of the open note can have changed with the move. It is read as after a change by another
    // program, so the caret, the page and the steps of Undo stay. Text that is not saved stays as it is.
    private async Task ReadAgain()
    {
        if (current is not { Version.Length: > 0 } note || dirty || composing || blockedReason != null) return;
        Note latest;
        try { latest = await vault.Read(note.Path); }
        // The check of the folder, which follows, tells what became of it.
        catch (IOException) { return; }
        if (ReferenceEquals(current, note) && latest.Version != note.Version) LoadNote(latest, Here, reveal: false);
    }
    // The path of a note as a person reads it. The top folder is the vault itself.
    private static string PlainPath(string path) => path.EndsWith(".md", StringComparison.OrdinalIgnoreCase) ? path[..^3] : path;
    private static (string Name, string Place) NoteRow(string path) => (NoteTitle(path), ParentPath(path));
    private static string NoteTitle(string path) =>
        path.EndsWith(".md", StringComparison.OrdinalIgnoreCase) ? Path.GetFileNameWithoutExtension(path) : Path.GetFileName(path);
    private void RemapPaths(string from, string to)
    {
        string Map(string name) => Within(name, from) ? to + name[from.Length..] : name;
        void MapKeys<T>(Dictionary<string,T> values)
        {
            foreach (var (path, value) in values.Where(p => Within(p.Key, from)).ToArray())
            {
                values.Remove(path);
                values[Map(path)] = value;
            }
        }
        SetEntries(entries.Select(Map));
        folders = folders.Select(Map).Distinct().ToArray();
        sources = sources.Select(Map).Distinct().ToArray();
        bookmarks = bookmarks.Select(Map).ToHashSet();
        MapKeys(session.Positions);
        for (int i = 0; i < pasts.Count; ++i) pasts[i] = pasts[i] with { Path = Map(pasts[i].Path) };
        for (int i = 0; i < seen.Count; ++i) seen[i] = seen[i] with { Path = Map(seen[i].Path) };
        session.Tabs = session.Tabs.Select(Map).Distinct().ToList();
        session.Collapsed = session.Collapsed.Select(Map).ToHashSet();
        session.Pinned = session.Pinned.Select(Map).ToHashSet();
        var closed = recentlyClosed.Reverse().Select(tab => (Map(tab.Path), tab.Index, tab.Pinned)).ToArray();
        recentlyClosed.Clear();
        foreach (var tab in closed) recentlyClosed.Push(tab);
        session.AttachmentFolder = Map(session.AttachmentFolder);
        if (previewNote != null) previewNote = Map(previewNote);
        foreach (var place in landings.Where(OfVault)) (place.Note, place.Folder) = (Map(place.Note), Map(place.Folder));
        foreach (var history in new[] { back, forward })
        {
            var entries = history.Reverse().ToArray();
            history.Clear();
            foreach (var entry in entries)
                history.Push(entry with { Path = Map(entry.Path), Result = entry.Result == null ? null : Map(entry.Result) });
        }
    }

    // What goes, where else it goes, what links to it and how it comes back.
    private async Task<string> DeletionQuestion(string path)
    {
        string name = NoteTitle(path);
        string question = session.Peer == null ? Tr("Delete “{0}”?", name)
            : Tr("Delete “{0}”? This also deletes it on synced devices.", name);
        int linking = (await vault.Call<string[]>("backlinks", new() { ["path"] = path })).Length;
        if (linking > 0) question += "\n" + (linking == 1 ? Tr("1 note links to it.") : Tr("{0} notes link to it.", linking.ToString("N0")));
        return question + "\n\n" + Tr("“Restore deleted notes” brings it back.");
    }
    private Task DeleteEntry(Row row) => Navigate(async () =>
    {
        row = Settled(row);
        Func<Task> back;
        if (row.IsFolder)
        {
            if (await DeleteFolder(row.Path) is not { } restore) return;
            back = restore;
        }
        else if (row.Attachment)
        {
            var version = await FileVersion(row.Path);
            if (!await Confirm(Tr("Delete attachment?"), Label(await DeletionQuestion(row.Path)), Tr("Delete"))) return;
            await vault.Run("delete", new() { ["path"] = row.Path, ["version"] = version });
            SetEntries(entries.Where(path => path != row.Path));
            back = async () =>
            {
                // A large file has another version while it is away.
                var gone = await vault.Call<Missing>("missingNote", new() { ["path"] = row.Path });
                await vault.Call<Missing>("restoreMissing", new() { ["path"] = row.Path, ["version"] = gone.Version });
                RevealFolder(ParentPath(row.Path), refresh: false);
                ListNote(row.Path);
                ScheduleSync();
            };
            ScheduleSync();
        }
        else
        {
            var note = await EntryNote(row.Path);
            if (note.Version.Length == 0) return;
            if (!await Confirm(Tr("Delete note"), Label(await DeletionQuestion(row.Path)), Tr("Delete"))) return;
            await vault.Run("delete", new() { ["path"] = row.Path, ["version"] = note.Version });
            var beside = current?.Path == row.Path ? await Neighbour(row.Path) : null;
            SetEntries(entries.Where(path => path != row.Path));
            session.Tabs.Remove(row.Path);
            bool pinned = session.Pinned.Remove(row.Path);
            session.Positions.Remove(row.Path, out var place);
            back = async () =>
            {
                var saved = await vault.Call<Note>("restoreMissing", new() { ["path"] = row.Path, ["version"] = note.Version });
                RememberBack();
                RevealFolder(ParentPath(saved.Path), refresh: false);
                LoadNote(saved, place);
                if (pinned) PinTab(saved.Path);
                ListNote(saved.Path);
                ScheduleSync();
            };
            if (beside != null) LoadNote(beside, reveal: false);
            else UpdateTitle();
            ScheduleSync();
        }
        justDeleted = inTree;
        // The row goes at once, and the vault is read again behind it.
        RefreshTree();
        Guard(Refresh);
        OfferUndo(Tr("Deleted “{0}”.", NoteTitle(row.Path)), back);
    });
}
