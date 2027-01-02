using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

internal record FolderContents(int Notes, int Files, int Folders);
// A folder that can come back with the files that went with it. Deleted is the Unix time in seconds.
internal record DeletedFolder(string Id, string Path, int Files, long Deleted);
internal record RestoredFolder(string Path, int Restored, string[] Skipped);

// A folder goes with everything in it, and comes back with it.
public sealed partial class Workspace
{
    // What goes along. The files of the core are all of them, the notes included.
    private static string FolderQuestion(FolderContents inside)
    {
        var parts = new List<string>();
        void Add(int count, string one, string many)
        {
            if (count > 0) parts.Add(count == 1 ? Tr(one) : Tr(many, count.ToString("N0")));
        }
        Add(inside.Notes, "1 note", "{0} notes");
        Add(inside.Files - inside.Notes, "1 other file", "{0} other files");
        Add(inside.Folders, "1 folder", "{0} folders");
        string all = parts switch
        {
            [var a, var b, var c] => Tr("{0}, {1} and {2}", a, b, c),
            [var a, var b] => Tr("{0} and {1}", a, b),
            _ => parts[0]
        };
        return inside.Files + inside.Folders == 1
            ? Tr("{0} inside goes with it. You can bring it back with “Restore deleted notes”.", all)
            : Tr("{0} inside go with it. You can bring it back with “Restore deleted notes”.", all);
    }

    // Asks first. Returns what brings the folder back, or null when it stays.
    private async Task<Func<Task>?> DeleteFolder(string path)
    {
        string name = Path.GetFileName(path);
        var inside = await vault.Call<FolderContents>("folderContents", new() { ["path"] = path });
        bool plain = inside is { Files: 0, Folders: 0 };
        if (!(plain ? await Confirm(Tr("Delete empty folder"), Label(Tr("Delete “{0}”?", path)), Tr("Delete"))
            : await Confirm(Tr("Delete “{0}”?", name), Label(FolderQuestion(inside)), Tr("Delete")))) return null;
        string? front = ActiveTab;
        if (sheet != null && Within(sheet.Path, path) && !await LeaveSheet()) return null;
        // Names that begin with a dot are not counted, but they are there.
        string? id = null;
        if (plain && await Task.Run(() => !Directory.EnumerateFileSystemEntries(Path.Combine(vault.Root, path)).Any()))
            await vault.Run("deleteFolder", new() { ["path"] = path });
        else id = (await vault.Call<ResourceId>("deleteFolder", new() { ["path"] = path, ["contents"] = true })).Id;

        // A new note without words has no file that could come back.
        bool Goes(string file) => Within(file, path);
        var tabs = session.Tabs.Select((tab, index) => (Path: tab, Index: index, Pinned: session.Pinned.Contains(tab), Place: session.Positions.GetValueOrDefault(tab)))
            .Where(tab => Goes(tab.Path) && !(current is { Version.Length: 0 } && current.Path == tab.Path)).ToArray();
        bool left = current != null && Goes(current.Path);
        var beside = !left ? null : current!.Version.Length == 0 ? Blank() : await Neighbour(current.Path);
        SetEntries(entries.Where(file => !Goes(file)));
        sources = [.. sources.Where(file => !Goes(file))];
        folders = [.. folders.Where(folder => !Goes(folder))];
        bookmarks.RemoveWhere(Goes);
        session.Collapsed.RemoveWhere(Goes);
        session.Tabs.RemoveAll(Goes);
        session.Pinned.RemoveWhere(Goes);
        foreach (var tab in tabs) session.Positions.Remove(tab.Path);
        if (beside != null) LoadNote(beside, reveal: false);
        else UpdateTitle();
        ScheduleSync();
        return async () =>
        {
            if (id == null) await vault.Run("createFolder", new() { ["path"] = path });
            else
            {
                var restored = await vault.Call<RestoredFolder>("restoreFolder", new() { ["id"] = id });
                await ReturnTabs(tabs, front);
                ScheduleSync();
                TellSkipped(restored);
            }
            ShowFolder(path);
        };
    }
    // The tabs of files that are there again. The one that was in front comes to the front.
    private async Task ReturnTabs((string Path, int Index, bool Pinned, Position? Place)[] tabs, string? front)
    {
        var absent = await vault.Lacking([.. tabs.Select(tab => tab.Path)]);
        foreach (var (path, index, pinned, place) in tabs)
        {
            if (absent.Contains(path) || session.Tabs.Contains(path)) continue;
            session.Tabs.Insert(Math.Min(index, session.Tabs.Count), path);
            if (pinned) session.Pinned.Add(path);
            if (place != null) session.Positions[path] = place;
        }
        SortTabs();
        if (front == null || front == ActiveTab || absent.Contains(front) || tabs.All(tab => tab.Path != front)) return;
        if (IsSource(front)) { await OpenPage(front); return; }
        var note = await vault.Read(front);
        RememberBack();
        LoadNote(note);
    }
    private void TellSkipped(RestoredFolder restored)
    {
        int count = restored.Skipped.Length;
        if (count > 0) Message(count == 1 ? Tr("1 file has a newer file in its place and was not restored.")
            : Tr("{0} files have a newer file in their place and were not restored.", count.ToString("N0")), InfoBarSeverity.Warning);
    }
    // The folder stands in the list before the vault is read again.
    private void ShowFolder(string path)
    {
        if (!folders.Contains(path)) folders = [.. folders, path];
        RevealFolder(ParentPath(path), refresh: false);
        RefreshTree(path, reveal: true);
        Guard(Refresh);
    }

    // The folders first, each in one piece, and then the notes that went by themselves. A note comes back
    // with its folder, so it is not listed beside it.
    private async Task<(DeletedFolder? Folder, string Path)?> ChooseDeleted()
    {
        var gone = await vault.Call<DeletedFolder[]>("deletedFolders");
        var missing = await vault.Call<string[]>("missingNotes", new() { ["includeAttachments"] = true });
        missing = [.. missing.Where(path => !gone.Any(folder => Within(path, folder.Path)))];
        if (gone.Length + missing.Length == 0) { Message(Tr("No deleted notes. The notes that you delete can be restored here.")); return null; }
        // No path of a file begins with a slash.
        var folders = gone.ToDictionary(folder => "/" + folder.Id);
        var chosen = await Pick(MissingTitle, [.. folders.Keys, .. missing], option => folders.TryGetValue(option, out var folder) ? FolderRow(folder) : NoteRow(option));
        if (chosen == null) return null;
        return folders.TryGetValue(chosen, out var one) ? (one, one.Path) : (null, chosen);
    }
    private static (string Name, string Place) FolderRow(DeletedFolder folder) => (Path.GetFileName(folder.Path), string.Join("  ·  ", new[]
    {
        ParentPath(folder.Path), folder.Files == 1 ? Tr("1 file") : Tr("{0} files", folder.Files.ToString("N0")),
        DateTimeOffset.FromUnixTimeSeconds(folder.Deleted).LocalDateTime.ToString("g")
    }.Where(part => part.Length > 0)));
    private async Task RestoreFolder(DeletedFolder folder)
    {
        if (!await Confirm(MissingTitle, Column(Label(folder.Path), Label(FolderRow(folder).Place)), Tr("Restore"))) return;
        var restored = await vault.Call<RestoredFolder>("restoreFolder", new() { ["id"] = folder.Id });
        ShowFolder(restored.Path);
        ScheduleSync();
        TellSkipped(restored);
    }
}
