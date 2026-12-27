using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using System.Text.Json;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private record ActionItem(string Label, Action Run, VirtualKey Key = VirtualKey.None,
        VirtualKeyModifiers Mods = VirtualKeyModifiers.Control);

    private ActionItem[] Commands() => [
        new(Tr("New note    Ctrl+N"), () => NewNote(), VirtualKey.N),
        new(Tr("Open today's note"), () => Guard(DailyNote)),
        new(Tr("Bookmarks"), () => Guard(ShowBookmarks)),
        .. (current is { Version.Length: >0 } note && !sheetVisible
            ? new[] { new ActionItem(BookmarkLabel(note.Path), () => Guard(() => ToggleBookmark(note.Path))) }
            : Array.Empty<ActionItem>()),
        new(Tr("Insert template"), () => Guard(InsertTemplate)),
        new(Tr("New folder    Ctrl+Shift+N"), () => Guard(() => NewFolder("")), VirtualKey.N, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Open note    Ctrl+O"), Find, VirtualKey.O),
        new(Tr("Search notes    Ctrl+Shift+F"), Find, VirtualKey.F, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("New tab    Ctrl+T"), () => NewNote(), VirtualKey.T),
        new(Tr("Next tab    Ctrl+Tab"), () => Guard(() => CycleTab(1)), VirtualKey.Tab),
        new(Tr("Previous tab    Ctrl+Shift+Tab"), () => Guard(() => CycleTab(-1)), VirtualKey.Tab, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Reopen closed tab    Ctrl+Shift+T"), () => Guard(ReopenTab), VirtualKey.T, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Find in note    Ctrl+F"), () => ShowFind(false), VirtualKey.F),
        new(Tr("Replace    Ctrl+H"), () => ShowFind(true), VirtualKey.H),
        new(Tr("Next match    F3"), () => { if (Finding) Locate(1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.None),
        new(Tr("Previous match    Shift+F3"), () => { if (Finding) Locate(-1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.Shift),
        new(Tr("Bold    Ctrl+B"), () => FormatSelection("**"), VirtualKey.B),
        new(Tr("Italic    Ctrl+I"), () => FormatSelection("*"), VirtualKey.I),
        new(Tr("Strikethrough    Ctrl+Shift+X"), () => FormatSelection("~~"), VirtualKey.X, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Inline code"), () => FormatSelection(((char)96).ToString())),
        new(Tr("Save    Ctrl+S"), () => Guard(sheetVisible ? SaveSource : Save), VirtualKey.S),
        new(Tr("Close tab    Ctrl+W"), () =>
        {
            if ((sheetVisible ? sheet?.Path : current?.Path) is { } path) Guard(() => CloseTab(path));
        }, VirtualKey.W),
        new(Tr("Rename    F2"), () => Rename(), VirtualKey.F2, VirtualKeyModifiers.None),
        new(Tr("Back    Alt+←"), () => GoBack(), VirtualKey.Left, VirtualKeyModifiers.Menu),
        new(Tr("Forward    Alt+→"), () => GoForward(), VirtualKey.Right, VirtualKeyModifiers.Menu),
        new(Tr("Insert link    Ctrl+K"), () => AddLink(), VirtualKey.K),
        new(Tr("Insert checklist"), () => Insert("- [ ] ")),
        new(Tr("Toggle reading view    Ctrl+E"), ToggleReading, VirtualKey.E),
        new(Tr("Live preview"), () => SelectMode("live")),
        new(Tr("Split preview    Ctrl+Shift+E"), () => SelectMode("split"), VirtualKey.E,
            VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Focus mode    F11"), () => ToggleFocus(), VirtualKey.F11, VirtualKeyModifiers.None),
        new(Tr("Sidebar    Ctrl+Shift+B"), () => ToggleLeft(), VirtualKey.B, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new(Tr("Outline and links"), () => ToggleRight()),
        new(Tr("HTML apps and source"), () => Guard(ChooseSheet)),
        new(Tr("Open folder"), () => Guard(OpenVault)),
        new(Tr("Sync and conflicts"), () => Guard(SyncPanel)),
        new(Tr("Version history"), () => Guard(sheetVisible ? SourceHistory : History)),
        new(MissingTitle, () => Guard(MissingNotes)),
        new(Tr("Drafts"), () => Guard(Drafts)),
        new(Tr("Review suggestions"), () => Guard(Changes)),
        new(Tr("Approval history"), () => Guard(UndoApproval)),
        new(Tr("JavaScript plugins"), () => Guard(Plugins)),
        new(Tr("Convert bullets to a Markdown list"), () => Guard(() => Transform("markdownList"))),
        new(TaskListLabel, () => Guard(() => Transform("taskList"))),
        new(Tr("AI panel    Ctrl+`"), () => Guard(ToggleAgent), (VirtualKey)192),
        new(Tr("Settings    Ctrl+,"), () => Guard(Settings), (VirtualKey)188),
        new(Tr("AI settings"), () => Guard(ConfigureEndpoint)),
        new(Tr("Commands    Ctrl+P"), () => Guard(Palette), VirtualKey.P)
    ];
    private void ConfigureShortcuts()
    {
        foreach (var command in Commands().Where(c => c.Key != VirtualKey.None))
        {
            var accel = new KeyboardAccelerator { Key = command.Key, Modifiers = command.Mods };
            accel.Invoked += (_, args) =>
            {
                if (!ready || dialogOpen || composing || composingFind || composingQuery || sourceComposing || closing || navigating) return;
                if (command.Key is VirtualKey.I or VirtualKey.B && command.Mods == VirtualKeyModifiers.Control &&
                    Editor.FocusState == FocusState.Unfocused) return;
                if (Prompt != null && Prompt.FocusState != FocusState.Unfocused && (int)command.Key is not (188 or 192)) return;
                args.Handled = true;
                command.Run();
            };
            Shell.KeyboardAccelerators.Add(accel);
        }
    }

    private async Task<ContentDialogResult> Ask(string title, UIElement content, string primary,
        string alternate = "", string? close = null, Action<ContentDialog>? init = null)
    {
        if (dialogOpen || composing || closed) return ContentDialogResult.None;
        var dialog = new ContentDialog {
            XamlRoot = Shell.XamlRoot, RequestedTheme = prefs.Theme, Title = title, Content = content,
            PrimaryButtonText = primary, SecondaryButtonText = alternate, CloseButtonText = close ?? Tr("Cancel")
        };
        dialog.Opened += (_, _) =>
        {
            // WinUI places the dimmed background in a popup separate from the dialog.
            foreach (var popup in Microsoft.UI.Xaml.Media.VisualTreeHelper.GetOpenPopupsForXamlRoot(dialog.XamlRoot))
            {
                if (popup.Child is not FrameworkElement { Name: "SmokeLayerBackground" } backdrop) continue;
                backdrop.IsHitTestVisible = backdrop.IsTapEnabled = true;
                backdrop.Tapped += (_, e) => { e.Handled = true; dialog.Hide(); };
                break;
            }
        };
        dialogOpen = true;
        try { init?.Invoke(dialog); return await dialog.ShowAsync(); }
        finally { dialogOpen = false; }
    }
    private async Task<bool> Confirm(string title, UIElement content, string action) =>
        await Ask(title, content, action) == ContentDialogResult.Primary;
    private static StackPanel Column(params UIElement[] children)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var child in children) box.Children.Add(child);
        return box;
    }
    private async Task<string?> Pick(string title, string[] options)
    {
        if (options.Length == 0) { Message(Tr("No items.")); return null; }
        var field = new TextBox { PlaceholderText = Tr("Filter") };
        var choices = new ListView { ItemsSource = options, SelectedIndex = 0, MaxHeight = 320, MinHeight = 80, IsItemClickEnabled = true };
        AutomationProperties.SetName(choices, title);
        field.TextChanged += (_, _) =>
        {
            choices.ItemsSource = options.Where(s => s.Contains(field.Text, StringComparison.CurrentCultureIgnoreCase)).ToArray();
            choices.SelectedIndex = choices.Items.Count > 0 ? 0 : -1;
        };
        string? chosen = null;
        var result = await Ask(title, Column(field, choices), Tr("Select"), init: dialog =>
        {
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) => field.Focus(FocusState.Keyboard);
            field.KeyDown += (_, e) =>
            {
                if (e.Key == VirtualKey.Down) { choices.Focus(FocusState.Keyboard); e.Handled = true; }
            };
            choices.ItemClick += (_, e) => { chosen = (string)e.ClickedItem; dialog.Hide(); };
        });
        return chosen ?? (result == ContentDialogResult.Primary ? (string?)choices.SelectedItem : null);
    }
    private void PaletteClick(object sender, RoutedEventArgs e) => Guard(Palette);
    private async Task Palette()
    {
        var commands = Commands().ToList();
        foreach (var plugin in session.Plugins.Values)
            foreach (var item in plugin.Commands)
                commands.Add(new($"{plugin.Id}   /   {item.Title}", () => Guard(() => Transform(item.Id, plugin.Id))));
        string? selected = await Pick(Tr("Commands"), commands.Select(c => c.Label).ToArray());
        commands.FirstOrDefault(c => c.Label == selected)?.Run();
    }
    private void PreferencesClick(object sender, RoutedEventArgs e) => Guard(Settings);
    private static TextBox Body(string title, string text, bool edit = false) => new()
    {
        Header = title, Text = text, TextWrapping = TextWrapping.Wrap, AcceptsReturn = true,
        IsReadOnly = !edit, MaxHeight = 180, MinHeight = 72, IsSpellCheckEnabled = false
    };

    internal sealed record CloudVersion(long Seq, long Created, long Size);
    internal sealed record CloudText(string? Text);
    private async Task<string?> CloudHistory(Vault owner, string path)
    {
        if ((await owner.Call<SyncResult>("status")).Review)
            throw new IOException(Tr("Review sync settings first."));
        long before = 0;
        var peer = session.Peer;
        bool Relevant() => owner == vault && current?.Path == path && !closed &&
            session.Provider == Official && session.Peer == peer;
        while (Relevant())
        {
            var rows = await owner.Call<CloudVersion[]>("officialHistory", new() { ["credentials"] = SyncKey(), ["path"] = path, ["before"] = before });
            if (!Relevant()) return null;
            var options = rows.Select(row =>
                Tr("{0}  ·  Version {1}  ·  {2} B", (DateTimeOffset.FromUnixTimeMilliseconds(row.Created).LocalDateTime).ToString("yyyy/MM/dd HH:mm:ss"), row.Seq, (row.Size).ToString("N0"))).ToList();
            if (rows.Length == 64) options.Add(Tr("Older versions"));
            var selected = await Pick(Tr("Sanukite Sync history"), options.ToArray());
            if (selected == null || !Relevant()) return null;
            var index = options.IndexOf(selected);
            if (index == rows.Length) { before = rows[^1].Seq; continue; }
            var version = await owner.Call<CloudText>("officialRevision",
                new() { ["credentials"] = SyncKey(), ["path"] = path, ["seq"] = rows[index].Seq });
            if (!Relevant()) return null;
            if (version.Text != null) return version.Text;
            Message(Tr("Choose a version before deletion."));
        }
        return null;
    }

    private async Task History()
    {
        if (current is null) return;
        var owner = vault;
        var path = current.Path;
        var source = session.Provider == Official
            ? await Ask(Tr("Version history"), Label(path), Tr("This device"), Official)
            : ContentDialogResult.Primary;
        string? text;
        if (source == ContentDialogResult.Primary)
        {
            var revisions = await owner.Call<Revision[]>("history", new() { ["path"] = path });
            if (owner != vault || current?.Path != path) return;
            text = (await RevisionChoice(Tr("Version history"), revisions))?.Text;
        }
        else if (source == ContentDialogResult.Secondary) text = await CloudHistory(owner, path);
        else return;
        if (text == null || owner != vault || current?.Path != path) return;
        if (await Confirm(Tr("Restore as a copy"), Body(Tr("History"), text), Tr("Restore")) && owner == vault && current?.Path == path)
            await Navigate(() => CopyRevision(text));
    }
    private static string MissingTitle => Tr("Recover deleted notes");
    private Task MissingNotes() => Navigate(async () =>
    {
        var path = await Pick(MissingTitle, await vault.Call<string[]>("missingNotes"));
        if (path == null) return;
        var preview = await vault.Call<Note>("missingNote", new() { ["path"] = path });
        var choice = await Ask(MissingTitle, Column(Label(path), Body(Tr("Local copy"), preview.Text),
            Label(Tr("Restored notes will sync. The moved file stays in place."))), Tr("Restore to original location"), Tr("Save as new note"));
        if (choice == ContentDialogResult.Primary)
        {
            LoadNote(await vault.Call<Note>("restoreMissing", new() { ["path"] = path, ["version"] = preview.Version }));
            ScheduleSync();
            Guard(Refresh);
        }
        else if (choice == ContentDialogResult.Secondary) await CopyRevision(preview.Text);
    });

    private async Task<Revision?> RevisionChoice(string title, Revision[] revisions)
    {
        var options = revisions.Select((r, i) => $"{i + 1}  {r.Path}    {r.Text.ReplaceLineEndings(" ").Trim()[..Math.Min(r.Text.ReplaceLineEndings(" ").Trim().Length, 52)]}").ToArray();
        var selected = await Pick(title, options);
        return selected is null ? null : revisions[Array.IndexOf(options, selected)];
    }
    private async Task CopyRevision(string text)
    {
        var saved = await vault.Save(Blank() with { Text = text });
        LoadNote(saved);
        ScheduleSync();
        Guard(Refresh);
    }

    private void DraftsClick(object sender, RoutedEventArgs e) => Guard(Drafts);
    private async Task CheckDrafts()
    {
        var owner = vault;
        var drafts = await owner.Call<Revision[]>("drafts");
        if (owner == vault) Recovery.Visibility = Visible(drafts.Length > 0);
    }

    private async Task Drafts()
    {
        if (composing || navigating) return;
        navigating = true;
        Editor.IsReadOnly = true;
        try
        {
            if (dirty)
            {
                var local = Source();
                var decision = await Ask(Tr("Unsaved changes"), Body(Tr("Draft"), local), Tr("Save a copy"), Tr("Retry"));
                if (decision == ContentDialogResult.Primary)
                {
                    var old = current!;
                    await CopyRevision(local);
                    var drafts = await vault.Call<Revision[]>("drafts");
                    foreach (var draft in drafts.Where(d => d.Path == old.Path && d.Version == old.Version && d.Text == local))
                        await vault.Run("discard", new() { ["id"] = draft.Id });
                    await CheckDrafts();
                }
                else if (decision == ContentDialogResult.Secondary) await Save();
                return;
            }
            var records = await vault.Call<Revision[]>("drafts");
            var item = await RevisionChoice(Tr("Recover draft"), records);
            if (item == null) return;
            var result = await Ask(Tr("Drafts"), Body(item.Path, item.Text), Tr("Save a copy"), Tr("Discard"));
            if (result == ContentDialogResult.Primary) await CopyRevision(item.Text);
            else if (result != ContentDialogResult.Secondary ||
                !await Confirm(Tr("Discard draft"), Label(Tr("This cannot be undone.")), Tr("Discard"))) return;
            await vault.Run("discard", new() { ["id"] = item.Id });
            await CheckDrafts();
        }
        finally { navigating = false; Editor.IsReadOnly = false; }
    }
    private static string TaskListLabel => Tr("Open tasks in selection");
    private void PluginsClick(object sender, RoutedEventArgs e) => Guard(Plugins);
    private async Task Plugins()
    {
        string[] choices = [Tr("Convert bullets in selection"), TaskListLabel, Tr("Install from folder…"), ..session.Plugins.Keys];
        var selected = await Pick(Tr("JavaScript plugins"), choices);
        if (selected == choices[0]) await Transform("markdownList");
        else if (selected == choices[1]) await Transform("taskList");
        else if (selected == choices[2])
        {
            var directory = await PickFolder();
            if (directory == null) return;
            var plugin = await vault.Call<Plugin>("install", new() { ["directory"] = directory });
            var info = Label(Tr("{0}\n\nPermissions for this vault\n{1}\n\nCommands\n{2}", directory,
                string.Join("\n", plugin.Permissions), string.Join("\n", plugin.Commands.Select(c => c.Title))));
            if (!await Confirm(plugin.Id, info, Tr("Allow"))) return;
            await vault.Run("grant", new() { ["directory"] = directory, ["hash"] = plugin.Hash });
            session.Plugins[plugin.Id] = plugin;
            prefs.Persist();
        }
        else if (selected != null && session.Plugins.TryGetValue(selected, out var plugin))
        {
            var command = await Pick(plugin.Id, [..plugin.Commands.Select(c => c.Title), Tr("Disable")]);
            if (command == Tr("Disable"))
            {
                await vault.Run("revoke", new() { ["id"] = selected });
                session.Plugins.Remove(selected);
                prefs.Persist();
            }
            else if (plugin.Commands.FirstOrDefault(c => c.Title == command) is { } item)
                await Transform(item.Id, plugin.Id);
        }
    }

    private Task Transform(string command, string? plugin = null) => Navigate(async () =>
    {
        if (current == null) return;
        if (sheetVisible) { Message(Tr("Open a note first.")); return; }
        var selection = Editor.TextDocument.Selection;
        int start = TextMap.ByteAt(current.Text, selection.StartPosition);
        int end = TextMap.ByteAt(current.Text, selection.EndPosition);
        if (end <= start) { Message(Tr("Select some text.")); return; }
        var result = await vault.Call<JsonElement>("command", new() { ["path"] = current.Path, ["version"] = current.Version, ["start"] = start, ["end"] = end, ["command"] = command, ["plugin"] = plugin });
        if (result.TryGetProperty("items", out var items))
        {
            string title = plugin == null ? TaskListLabel : $"{plugin}  /  {command}";
            await Ask(title, PluginList(items), "", close:Tr("Close"));
            return;
        }
        await Review([result.Deserialize(WireJson.Default.Proposal) ?? throw new IOException(Tr("Cannot read suggestion."))]);
    });

    private static ScrollViewer PluginList(JsonElement items)
    {
        var body = Column(Label(items.GetArrayLength() == 0 ? Tr("No items.") :
            Tr("{0}  ·  Read only", items.GetArrayLength())));
        foreach (var item in items.EnumerateArray())
        {
            body.Children.Add(Subheading(item.GetProperty("title").GetString()!));
            if (item.TryGetProperty("description", out var detail))
                body.Children.Add(Label(detail.GetString()!));
        }
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }
}
