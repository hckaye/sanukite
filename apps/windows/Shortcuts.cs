using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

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
        if (prefs.Mode == "read") ToggleReading();
        await Refresh();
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
        var aliases = await owner.Call<NoteAlias[]>("aliases");
        if (closed || owner != vault) return;
        var names = files.ToHashSet();
        var recent = back.Select(visit => visit.Path).Concat(session.Tabs.AsEnumerable().Reverse()).Concat(recentlyClosed)
            .Where(p => p != current?.Path && names.Contains(p));
        var paths = recent.Concat(files).Distinct().ToArray();
        var titles = aliases.ToLookup(a => a.Path, a => a.Title);
        const StringComparison ignore = StringComparison.CurrentCultureIgnoreCase;
        string? create = null, creating = null;
        // Notes that were found by another name are shown with that name.
        var called = new Dictionary<string, string>();
        // A note that has this very name is opened and not made again.
        bool Named(string name) => paths.Any(path => Path.GetFileNameWithoutExtension(path).Equals(name, ignore) ||
            path[..^3].Equals(name, ignore) || titles[path].Any(title => title.Equals(name, ignore)));
        string[] Choices(string filter)
        {
            create = creating = null;
            called.Clear();
            if (filter.Length == 0) return paths.Take(100).ToArray();
            var words = Typed.Words(filter);
            var found = paths.Select(p => (path: p, rank: Typed.Rank(p, titles[p], filter, words))).Where(x => x.rank < Typed.Unlike)
                .OrderBy(x => x.rank).Take(100).ToArray();
            foreach (var (path, rank) in found)
            {
                var other = rank switch
                {
                    2 or 4 => titles[path].FirstOrDefault(a => a.StartsWith(filter, ignore)) ?? titles[path].FirstOrDefault(a => a.Contains(filter, ignore)),
                    6 => titles[path].FirstOrDefault(a => words.Any(word => a.Contains(word, ignore) && !path.Contains(word, ignore))),
                    _ => null
                };
                if (other != null) called[path] = other;
            }
            string[] hits = [.. found.Select(x => x.path)];
            string name = filter.EndsWith(".md", ignore) ? filter[..^3] : filter;
            if (name.Length == 0 || name.IndexOfAny(['#', '|', '[', ']']) >= 0 || Named(name)) return hits;
            create = name;
            creating = Tr("Create “{0}”", name);
            return [.. hits, creating];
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
        bool Valid() => owner == vault && tick == serial && current?.Path == original.Path && CanEdit && !closed;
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
        if (path == null || !Valid()) return;
        var now = DateTime.Now;
        var template = await owner.Call<JsonElement>("templateText", new JsonObject
        {
            ["path"] = path, ["title"] = Path.GetFileNameWithoutExtension(original.Path),
            ["date"] = CalendarDate(now), ["time"] = ClockTime(now)
        });
        if (!Valid() || template.GetProperty("text").GetString() is not { Length: >0 } text) return;
        selection.SetRange(start, end);
        Insert(text);
    }
}
