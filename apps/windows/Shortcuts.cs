using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private HashSet<string> bookmarks = [];
    private static string CalendarDate(DateTime now) => now.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);

    private Task DailyNote() => Navigate(async () =>
    {
        var path = CalendarDate(DateTime.Now);
        var note = await vault.Call<Note>("dailyNote", new() { ["date"] = path });
        if (current?.Path != note.Path) RememberBack();
        RevealFolder("");
        LoadNote(note);
        if (prefs.Mode == "read") ToggleReading();
        await Refresh();
        ScheduleSync();
    });

    private string BookmarkLabel(string path) => bookmarks.Contains(path) ? Tr("Remove bookmark") : Tr("Bookmark");
    private Task ToggleBookmark(string path) => Navigate(async () =>
    {
        bookmarks = (await vault.Call<string[]>("setBookmark",
            new() { ["path"] = path, ["enabled"] = !bookmarks.Contains(path) })).ToHashSet();
        RefreshTree();
    });

    private async Task ShowBookmarks()
    {
        var owner = vault;
        var choices = await owner.Call<string[]>("bookmarks");
        if (owner != vault || closed) return;
        if (choices.Length == 0) { Message(Tr("No bookmarks")); return; }
        var path = await Pick(Tr("Bookmarks"), choices);
        if (owner == vault && path != null) await Open(path);
    }

    private async Task InsertTemplate()
    {
        if (!CanEdit) return;
        var owner = vault;
        var original = current!;
        var tick = serial;
        var selection = Editor.TextDocument.Selection;
        int start = selection.StartPosition, end = selection.EndPosition;
        bool Valid() => owner == vault && tick == serial && current?.Path == original.Path && CanEdit && !closed;
        var choices = await owner.Call<string[]>("templateList");
        if (!Valid()) return;
        if (choices.Length == 0) { Message(Tr("No templates")); return; }
        var path = await Pick(Tr("Insert template"), choices);
        if (path == null || !Valid()) return;
        var now = DateTime.Now;
        var template = await owner.Call<JsonElement>("templateText", new JsonObject
        {
            ["path"] = path, ["title"] = Path.GetFileNameWithoutExtension(original.Path),
            ["date"] = CalendarDate(now), ["time"] = now.ToString("HH:mm", CultureInfo.InvariantCulture)
        });
        if (!Valid() || template.GetProperty("text").GetString() is not { Length: >0 } text) return;
        selection.SetRange(start, end);
        Insert(text);
    }
}
