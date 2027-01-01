using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // With the places that they had in the strip.
    private readonly Stack<(string Path, int Index, bool Pinned)> recentlyClosed = [];
    private const string TabFormat = "app.sanukite.tab";
    private (Vault Owner, string Path)? draggingTab;
    private string? ActiveTab => sheetVisible ? sheet?.Path : current?.Path;
    private Task OpenTab(string path) => IsSource(path) ? OpenSheet(path) : Open(path);

    // Goes past a tab that cannot be read, and names it once.
    private async Task CycleTab(int direction)
    {
        string[] tabs = [.. session.Tabs];
        string? start = ActiveTab;
        int index = Array.IndexOf(tabs, start);
        if (index < 0) return;
        (string Path, string Reason)? unread = null;
        bool opened = false;
        for (int step = 1; step < tabs.Length && !opened; ++step)
        {
            string tab = tabs[(index + direction * step + tabs.Length) % tabs.Length];
            try
            {
                await OpenTab(tab);
                toldUnread.Remove(tab);
                opened = true;
            }
            catch (IOException problem) when (ActiveTab == start) { unread ??= (tab, problem.Message); }
        }
        if (unread is not var (path, reason) || !toldUnread.Add(path) && opened) return;
        // Text that is not saved matters more.
        if (Notice is not { IsOpen: true, Severity: InfoBarSeverity.Error }) Message(Unread(path, reason), InfoBarSeverity.Warning);
    }
    // The tabs that the keys went past, as long as they cannot be read.
    private readonly HashSet<string> toldUnread = [];
    private static string Unread(string path, string reason) => Tr("“{0}” couldn’t be opened. {1}", NoteTitle(path), reason);

    private Task SelectTab(int number)
    {
        var index = number == 9 ? session.Tabs.Count - 1 : number - 1;
        return index < 0 || index >= session.Tabs.Count ? Task.CompletedTask : OpenTab(session.Tabs[index]);
    }

    private void ReorderTab(string path, int index)
    {
        if (navigating || closing || closed) return;
        var tabs = session.Tabs;
        int old = tabs.IndexOf(path);
        if (old < 0) return;
        int pins = tabs.Count(session.Pinned.Contains);
        int next = session.Pinned.Contains(path) ? Math.Clamp(index, 0, pins - 1) : Math.Clamp(index, pins, tabs.Count - 1);
        if (old == next) return;
        tabs.RemoveAt(old);
        tabs.Insert(next, path);
        UpdateTitle();
        if (!IsSmoke) prefs.Persist();
    }

    private void MoveActiveTab(int offset)
    {
        if (ActiveTab is { } path) ReorderTab(path, session.Tabs.IndexOf(path) + offset);
    }

    private void EnableTabDrag(StackPanel tab, Button opener, string path)
    {
        tab.AllowDrop = true;
        opener.CanDrag = true;
        opener.DragStarting += (_, e) =>
        {
            if (closed || navigating || !session.Tabs.Contains(path)) { e.Cancel = true; return; }
            draggingTab = (vault, path);
            e.Data.RequestedOperation = DataPackageOperation.Move;
            e.Data.SetData(TabFormat, "");
        };
        opener.DropCompleted += (_, _) => draggingTab = null;
        bool Eligible(DragEventArgs e) => draggingTab is { } drag && drag.Owner == vault && drag.Path != path &&
            session.Pinned.Contains(drag.Path) == session.Pinned.Contains(path) && e.DataView.Contains(TabFormat);
        bool Before(DragEventArgs e) => e.GetPosition(tab).X < tab.ActualWidth / 2;
        void Clear() => tab.BorderThickness = new(0);
        tab.DragOver += (_, e) =>
        {
            if (!Eligible(e)) return;
            e.AcceptedOperation = DataPackageOperation.Move;
            e.DragUIOverride.IsCaptionVisible = false;
            e.Handled = true;
            tab.BorderBrush = Themed("JadeBrush");
            tab.BorderThickness = Before(e) ? new(2,0,0,0) : new(0,0,2,0);
        };
        tab.DragLeave += (_, _) => Clear();
        tab.Drop += (_, e) =>
        {
            Clear();
            if (!Eligible(e) || draggingTab is not { } drag) return;
            int source = session.Tabs.IndexOf(drag.Path), target = session.Tabs.IndexOf(path);
            if (source < 0 || target < 0) return;
            int index = target + (Before(e) ? 0 : 1) - (source < target ? 1 : 0);
            e.AcceptedOperation = DataPackageOperation.Move;
            e.Handled = true;
            draggingTab = null;
            ReorderTab(drag.Path, index);
        };
    }

    // The strip shows no scroll bar. The wheel moves it sideways, and a button lists what does not fit.
    private void ConfigureTabs()
    {
        TabScroller.AddHandler(PointerWheelChangedEvent, new PointerEventHandler((_, e) =>
        {
            int turn = e.GetCurrentPoint(TabScroller).Properties.MouseWheelDelta;
            if (TabScroller.ScrollableWidth <= 0 || turn == 0) return;
            e.Handled = true;
            TabScroller.ChangeView(TabScroller.HorizontalOffset - turn, null, null);
        }), true);
        // The width of the strip holds the button too, so showing it does not change the answer.
        void Fit() => TabList.Visibility = Visible(Tabs.ActualWidth > TabStrip.ActualWidth + 1);
        Tabs.SizeChanged += (_, _) => { Fit(); ShowActiveTab(); };
        TabStrip.SizeChanged += (_, _) => Fit();
        TabScroller.SizeChanged += (_, _) => ShowActiveTab();
    }

    private FrameworkElement? shownTab;
    // Scrolls the strip to the open tab once the tabs have their places.
    private void ShowActiveTab() => DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
    {
        if (closed || shownTab is not { ActualWidth: > 0 } tab || !Tabs.Children.Contains(tab)) return;
        double left = tab.TransformToVisual(Tabs).TransformPoint(default).X, right = left + tab.ActualWidth;
        double shown = TabScroller.HorizontalOffset, width = TabScroller.ViewportWidth;
        double wanted = left < shown || tab.ActualWidth > width ? left : right > shown + width ? right - width : shown;
        if (Math.Abs(wanted - shown) >= 1) TabScroller.ChangeView(wanted, null, null, true);
    });

    private void TabListClick(object sender, RoutedEventArgs e) => ListTabs();
    private MenuFlyout ListTabs()
    {
        var menu = new MenuFlyout();
        foreach (string path in session.Tabs)
        {
            bool shown = path == ActiveTab, unnamed = current is { Version.Length: 0 } && current.Path == path;
            string name = unnamed ? Tr("Untitled") : NoteTitle(path), folder = unnamed ? "" : ParentPath(path);
            var item = new RadioMenuFlyoutItem { Text = folder == "" ? name : $"{name}  ·  {folder}", IsChecked = shown, GroupName = "tabs" };
            if (session.Pinned.Contains(path)) item.Icon = new FontIcon { Glyph = "\uE718" };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(item,
                session.Pinned.Contains(path) ? Tr("{0}, pinned", item.Text) : item.Text);
            if (!shown) item.Click += (_, _) => Guard(() => OpenTab(path));
            menu.Items.Add(item);
        }
        menu.ShowAt(TabList.Visibility == Visibility.Visible ? TabList : TabStrip);
        return menu;
    }

    private async Task ReopenTab()
    {
        string? away = null;
        foreach (var tab in recentlyClosed.ToArray())
        {
            if (session.Tabs.Contains(tab.Path)) { Unclose(tab.Path); continue; }
            // Its file can come back, and then so can the tab.
            if (await vault.Lacks(tab.Path)) { away ??= tab.Path; continue; }
            Unclose(tab.Path);
            await OpenTab(tab.Path);
            if (ActiveTab != tab.Path) return;
            if (tab.Pinned) PinTab(tab.Path);
            ReorderTab(tab.Path, tab.Index);
            return;
        }
        if (away != null) Message(Tr("“{0}” was deleted.", NoteTitle(away)));
    }
    private void Unclose(string path)
    {
        var others = recentlyClosed.Where(tab => tab.Path != path).Reverse().ToArray();
        recentlyClosed.Clear();
        foreach (var tab in others) recentlyClosed.Push(tab);
    }
    // What opens in the place of a tab that goes: the nearest one after it, or else before it, that can be
    // read. Another one stays, and says why when somebody chooses it. An HTML page comes without a note.
    private async Task<(string Path, Note? Note)?> Beside(string path, bool notes = false)
    {
        var owner = vault;
        var tabs = session.Tabs.ToArray();
        int index = Array.IndexOf(tabs, path);
        if (index < 0) index = tabs.Length;
        foreach (string tab in tabs.Skip(index + 1).Concat(tabs.Take(index).Reverse()))
        {
            bool page = IsSource(tab);
            if (notes && page || current is { Version.Length: 0 } && current.Path == tab || await owner.Lacks(tab)) continue;
            try
            {
                if (!page) return (tab, await owner.Read(tab));
                if (sheet?.Path != tab) await owner.Run("sourceRead", new() { ["path"] = tab });
                return (tab, null);
            }
            catch (IOException) { }
        }
        return null;
    }
    // The same for the note, which stands behind an HTML page too. Without any it is a new one.
    private async Task<Note> Neighbour(string path) =>
        await Beside(path, notes: true) is { Note: { } note } ? await WithLooks(note) : Blank();
    private void RemoveTab(string path)
    {
        int index = session.Tabs.IndexOf(path);
        if (index < 0) return;
        session.Tabs.RemoveAt(index);
        bool pinned = session.Pinned.Remove(path);
        pasts.RemoveAll(past => past.Path == path);
        seen.RemoveAll(note => note.Path == path);
        if (current is not { Version.Length: 0 } || current.Path != path) recentlyClosed.Push((path, index, pinned));
    }

    private void PinTab(string path)
    {
        session.Pinned.Add(path);
        SortTabs();
    }
    private void SortTabs()
    {
        session.Tabs = session.Tabs.OrderByDescending(session.Pinned.Contains).ToList();
        UpdateTitle();
        if (!IsSmoke) prefs.Persist();
    }
    private string PinLabel(string path) => session.Pinned.Contains(path) ? Tr("Unpin tab") : Tr("Pin tab");
    private void TogglePin(string path)
    {
        if (session.Pinned.Remove(path)) SortTabs();
        else PinTab(path);
    }

    // Closes the tabs beside this one. Those with a fixed place stay.
    private async Task CloseOthers(string path)
    {
        await OpenTab(path);
        // A new note can have got its name by this.
        path = Settled(path);
        if (ActiveTab != path) return;
        await Navigate(async () =>
        {
            if (sheet != null && sheet.Path != path && !session.Pinned.Contains(sheet.Path) && !await LeaveSheet()) return;
            // Behind a page that stays alone waits a new note, which has no tab until it is shown.
            if (IsSource(path) && current is { Version.Length: > 0 } note && !session.Pinned.Contains(note.Path)) LoadNote(Blank(), reveal: false);
            foreach (var other in session.Tabs.ToArray())
                if (other != path && !session.Pinned.Contains(other)) RemoveTab(other);
            UpdateTitle();
        });
    }

    private void SetTabMenu(StackPanel tab, string path)
    {
        var menu = new MenuFlyout();
        MenuAction(menu, Tr("Close tab"), "\uE711", () => Guard(() => CloseTab(path)), "Ctrl+W");
        MenuAction(menu, Tr("Close other tabs"), "\uE8BB", () => Guard(() => CloseOthers(path)));
        if (recentlyClosed.Count != 0)
            MenuAction(menu, Tr("Reopen closed tab"), "\uE7A7", () => Guard(ReopenTab), "Ctrl+Shift+T");
        // A new note has no name to keep or to link to yet.
        if (current?.Path != path || current.Version != "")
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            bool pinned = session.Pinned.Contains(path);
            MenuAction(menu, PinLabel(path), pinned ? "\uE77A" : "\uE718", () => TogglePin(path));
            menu.Items.Add(new MenuFlyoutSeparator());
            if (!IsSource(path)) MenuAction(menu, Tr("Copy link"), "\uE71B", () => Guard(() => CopyText(LinkFor(new Row(path, "")))));
            MenuAction(menu, Tr("Copy path"), "\uE8C8", () => Guard(() => CopyText(path)));
            if (!IsSource(path)) MenuAction(menu, Tr("Rename…"), "\uE8AC", () => Guard(() => RenameEntry(new Row(path, ""))), "F2");
        }
        tab.ContextFlyout = menu;
        tab.PointerPressed += (_, e) =>
        {
            if (!e.GetCurrentPoint(tab).Properties.IsMiddleButtonPressed) return;
            e.Handled = true;
            Guard(() => CloseTab(path));
        };
    }
}
