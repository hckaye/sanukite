using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private readonly Stack<string> recentlyClosed = [];
    private string? ActiveTab => sheetVisible ? sheet?.Path : current?.Path;
    private Task OpenTab(string path) => IsSource(path) ? OpenSheet(path) : Open(path);

    private Task CycleTab(int direction)
    {
        var tabs = session.Tabs;
        int index = tabs.FindIndex(path => path == ActiveTab);
        return index < 0 || tabs.Count < 2 ? Task.CompletedTask
            : OpenTab(tabs[(index + direction + tabs.Count) % tabs.Count]);
    }

    private async Task ReopenTab()
    {
        while (recentlyClosed.TryPop(out var path))
        {
            if (session.Tabs.Contains(path) || await vault.Lacks(path)) continue;
            await OpenTab(path);
            return;
        }
    }
    private void RemoveTab(string path)
    {
        if (!session.Tabs.Remove(path)) return;
        session.Pinned.Remove(path);
        if (current is not { Version.Length: 0 } || current.Path != path) recentlyClosed.Push(path);
    }

    private void SetTabMenu(StackPanel tab, string path)
    {
        var menu = new MenuFlyout();
        if (current?.Path != path || current.Version != "")
        {
            bool pinned = session.Pinned.Contains(path);
            MenuAction(menu, pinned ? Tr("Unpin tab") : Tr("Pin tab"), pinned ? "\uE77A" : "\uE718", () =>
            {
                if (!session.Pinned.Remove(path)) session.Pinned.Add(path);
                session.Tabs = session.Tabs.OrderByDescending(session.Pinned.Contains).ToList();
                UpdateTitle();
            });
            MenuAction(menu, Tr("Copy relative path"), "\uE8C8", () => Guard(() => CopyText(path)));
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        MenuAction(menu, Tr("Close tab"), "\uE711", () => Guard(() => CloseTab(path)), "Ctrl+W");
        MenuAction(menu, Tr("Close other tabs"), "\uE8BB", () => Guard(async () =>
        {
            await OpenTab(path);
            if (ActiveTab != path) return;
            await Navigate(async () =>
            {
                if (sheet != null && sheet.Path != path && !session.Pinned.Contains(sheet.Path) && !await LeaveSheet()) return;
                foreach (var other in session.Tabs.ToArray())
                    if (other != path && !session.Pinned.Contains(other) && (!IsSource(path) || current?.Path != other))
                        RemoveTab(other);
                UpdateTitle();
            });
        }));
        if (recentlyClosed.Count != 0)
            MenuAction(menu, Tr("Reopen closed tab"), "\uE7A7", () => Guard(ReopenTab), "Ctrl+Shift+T");
        tab.ContextFlyout = menu;
        tab.PointerPressed += (_, e) =>
        {
            if (!e.GetCurrentPoint(tab).Properties.IsMiddleButtonPressed) return;
            e.Handled = true;
            Guard(() => CloseTab(path));
        };
    }
}
