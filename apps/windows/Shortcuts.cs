using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private HashSet<string> bookmarks = [];
    private static string CalendarDate(DateTime now) => now.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
    private static string ClockTime(DateTime now) => now.ToString("HH:mm", CultureInfo.InvariantCulture);

    private Task DailyNote() => Navigate(async () =>
    {
        var now = DateTime.Now;
        var note = await vault.Call<Note>("dailyNote", new() { ["date"] = CalendarDate(now), ["time"] = ClockTime(now) });
        if (current?.Path != note.Path) RememberBack();
        RevealFolder(ParentPath(note.Path));
        LoadNote(note);
        StartWriting();
        ListNote(note.Path);
        ScheduleSync();
    });

    private string BookmarkLabel(string path) => bookmarks.Contains(path) ? Tr("Remove bookmark") : Tr("Add bookmark");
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
        if (choices.Length == 0) { Message(Tr("No bookmarks yet. Add one from the menu of a note.")); return; }
        var path = await Pick(Tr("Bookmarks"), choices, NoteRow);
        if (owner == vault && path != null) await Open(path);
    }

    private async Task QuickOpen()
    {
        var owner = vault;
        // The list opens at once with the names that are known. The other names of the notes follow.
        async Task<ILookup<string, string>> Others()
        {
            NoteAlias[] aliases;
            try { aliases = await owner.Call<NoteAlias[]>("aliases"); }
            // The notes are still found by their names.
            catch (IOException) { aliases = []; }
            return aliases.ToLookup(alias => alias.Path, alias => alias.Title);
        }
        var others = Others();
        var names = files.ToHashSet();
        var recent = back.Select(visit => visit.Path).Concat(session.Tabs.AsEnumerable().Reverse()).Concat(recentlyClosed.Select(tab => tab.Path))
            .Where(p => p != current?.Path && names.Contains(p));
        var paths = recent.Concat(files).Distinct().ToArray();
        string? create = null, creating = null;
        // Notes that were found by another name are shown with that name.
        Dictionary<string, string> called = [];
        int asked = 0;
        async Task<string[]> Choices(string filter)
        {
            int ticket = ++asked;
            if (filter.Length == 0)
            {
                (create, creating, called) = (null, null, []);
                return [.. paths.Take(100)];
            }
            var titles = await others;
            // Thousands of names are compared away from the window, and only for the last letter.
            var hits = await Task.Run(() => Typed.Notes(paths, titles, filter, () => ticket != Volatile.Read(ref asked)));
            if (hits == null || ticket != asked) return [];
            string name = filter.EndsWith(".md", StringComparison.CurrentCultureIgnoreCase) ? filter[..^3] : filter;
            bool makes = name.Length > 0 && name.IndexOfAny(['#', '|', '[', ']']) < 0 && !hits.Named;
            (create, creating, called) = makes ? (name, Tr("Create “{0}”", name), hits.Called) : (null, null, hits.Called);
            return creating == null ? hits.Paths : [.. hits.Paths, creating];
        }
        var selected = await FilterList(Tr("Open note"), Tr("Note name or alias"), Choices, choice => choice == creating ? (choice, "")
            : called.TryGetValue(choice, out var other) ? (other, PlainPath(choice)) : NoteRow(choice));
        if (selected == null || owner != vault) return;
        if (create != null && selected == creating) await CreateLinked(create);
        else await Open(selected);
    }

    private async Task ShowTags()
    {
        var owner = vault;
        await SaveOrTell(finished: true);
        if (owner != vault || closed) return;
        var tags = await owner.Call<TagCount[]>("tags", new() { ["limit"] = 5000 });
        if (owner != vault || closed) return;
        if (tags.Length == 0) { Message(Tr("No tags yet. Write #tag in a note.")); return; }
        var names = tags.ToDictionary(tag => $"#{tag.Tag}    {tag.Count:N0}", tag => tag.Tag);
        var selected = await FilterList(Tr("Tags"), Tr("Filter tags"), filter => names
            .Where(t => t.Value.Contains(filter.TrimStart('#'), StringComparison.CurrentCultureIgnoreCase))
            .Select(t => t.Key).ToArray());
        if (selected != null && owner == vault) Find("tag:#" + names[selected]);
    }

    // The folders that hold templates without a setting.
    private static bool InTemplates(string path) => path.Split('/') is [var folder, _, ..] &&
        (folder.Equals("Templates", StringComparison.OrdinalIgnoreCase) || folder == "テンプレート");

    private async Task InsertTemplate()
    {
        if (!CanEdit) return;
        var owner = vault;
        var original = current!;
        var tick = serial;
        var selection = Editor.TextDocument.Selection;
        int start = selection.StartPosition, end = selection.EndPosition;
        // A new note can get its name meanwhile.
        bool Valid() => owner == vault && tick == serial && current?.Path == Settled(original.Path) && CanEdit && !closed;
        void Lost() => Message(Tr("The note changed since then."), InfoBarSeverity.Warning);
        var choices = await owner.Call<string[]>("templateList");
        var options = await owner.Call<NoteOptions>("noteOptions");
        if (!Valid()) return;
        // Without a folder the core names every note.
        if (options.TemplateFolder.Length == 0 && (choices.Length == 0 || !choices.All(InTemplates)))
        {
            Message(Tr("No template folder is set."), label: Tr("Choose a folder…"), action: () => ShowSettings("Daily notes and templates"));
            return;
        }
        if (choices.Length == 0) { Message(Tr("No templates yet. A note in the folder “Templates” becomes one.")); return; }
        var path = await Pick(Tr("Insert template…"), choices, NoteRow);
        if (path == null) return;
        if (!Valid()) { Lost(); return; }
        var now = DateTime.Now;
        var template = await owner.Call<JsonElement>("templateText", new JsonObject
        {
            ["path"] = path,
            // The provisional name of a new note says nothing.
            ["title"] = current!.Version.Length == 0 ? "" : Path.GetFileNameWithoutExtension(current.Path),
            ["date"] = CalendarDate(now), ["time"] = ClockTime(now)
        });
        if (template.GetProperty("text").GetString() is not { Length: >0 } text) return;
        if (!Valid()) { Lost(); return; }
        selection.SetRange(start, end);
        Insert(text);
    }
}
