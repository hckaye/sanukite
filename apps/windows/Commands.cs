using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using System.Text.Json;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private record ActionItem(string Caption, Action Run, VirtualKey Key = VirtualKey.None,
        VirtualKeyModifiers Mods = VirtualKeyModifiers.Control)
    {
        public string Id => Key == VirtualKey.None ? Caption : Caption.Split("  ", 2, StringSplitOptions.TrimEntries)[0];
        public string Title => Key == VirtualKey.None ? Get(Caption) : Get(Caption).Split("  ", 2, StringSplitOptions.TrimEntries)[0];
        public KeyChord Default => Key == VirtualKey.None ? default : new(Key, Mods);
        // Runs before the text control sees the key, which has rich text of its own on some of them.
        public bool Early { get; init; }
        // Needs the caret in the note.
        public bool Writes { get; init; }
    }
    private const VirtualKeyModifiers CtrlShift = VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift,
        CtrlAlt = VirtualKeyModifiers.Control | VirtualKeyModifiers.Menu;
    private ActionItem Writing(string caption, string action, VirtualKey key = VirtualKey.None,
        VirtualKeyModifiers mods = VirtualKeyModifiers.Control) => new(caption, () => Format(action), key, mods) { Early = true, Writes = true };

    private ActionItem[] Commands() => [
        new("New note    Ctrl+N", () => NewNote(), VirtualKey.N),
        new("Open today's note", () => Guard(DailyNote)),
        new("Bookmarks", () => Guard(ShowBookmarks)),
        new("Tags", () => Guard(ShowTags)),
        new("Properties    Ctrl+;", () => Guard(EditProperties), KeyChord.Semicolon),
        new("Graph view    Ctrl+G", () => Guard(() => ShowGraph(false)), VirtualKey.G),
        new("Local graph", () => Guard(() => ShowGraph(true))),
        new("Toggle bookmark", () =>
        {
            if (current is { Version.Length: >0 } note && !sheetVisible) Guard(() => ToggleBookmark(note.Path));
        }),
        new("Insert template", () => Guard(InsertTemplate)),
        new("New folder    Ctrl+Shift+N", () => Guard(() => NewFolder("")), VirtualKey.N, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Open note    Ctrl+O", () => Guard(QuickOpen), VirtualKey.O),
        new("Search notes    Ctrl+Shift+F", SearchSelection, VirtualKey.F, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Previous results   Ctrl+Page Up", () => Guard(() => MovePage(false)), VirtualKey.PageUp),
        new("Next results   Ctrl+Page Down", () => Guard(() => MovePage(true)), VirtualKey.PageDown),
        new("New tab    Ctrl+T", () => NewNote(), VirtualKey.T),
        new("Next tab    Ctrl+Tab", () => Guard(() => CycleTab(1)), VirtualKey.Tab),
        new("Previous tab    Ctrl+Shift+Tab", () => Guard(() => CycleTab(-1)), VirtualKey.Tab, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Move tab left    Ctrl+Shift+Page Up", () => MoveActiveTab(-1), VirtualKey.PageUp, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Move tab right    Ctrl+Shift+Page Down", () => MoveActiveTab(1), VirtualKey.PageDown, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Reopen closed tab    Ctrl+Shift+T", () => Guard(ReopenTab), VirtualKey.T, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Find in note    Ctrl+F", () => ShowFind(false), VirtualKey.F),
        new("Replace    Ctrl+H", () => ShowFind(true), VirtualKey.H),
        new("Next match    F3", () => { if (Finding) Locate(1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.None),
        new("Previous match    Shift+F3", () => { if (Finding) Locate(-1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.Shift),
        Writing("Bold    Ctrl+B", "bold", VirtualKey.B),
        Writing("Italic    Ctrl+I", "italic", VirtualKey.I),
        Writing("Strikethrough    Ctrl+Shift+X", "strike", VirtualKey.X, CtrlShift),
        Writing("Inline code    Ctrl+Shift+C", "code", VirtualKey.C, CtrlShift),
        Writing("Plain text    Ctrl+Alt+0", "text", VirtualKey.Number0, CtrlAlt),
        Writing("Heading 1    Ctrl+Alt+1", "heading1", VirtualKey.Number1, CtrlAlt),
        Writing("Heading 2    Ctrl+Alt+2", "heading2", VirtualKey.Number2, CtrlAlt),
        Writing("Heading 3    Ctrl+Alt+3", "heading3", VirtualKey.Number3, CtrlAlt),
        Writing("Numbered list    Ctrl+Shift+7", "numbers", VirtualKey.Number7, CtrlShift),
        Writing("Bulleted list    Ctrl+Shift+8", "bullets", VirtualKey.Number8, CtrlShift),
        Writing("Insert task    Ctrl+Shift+9", "tasks", VirtualKey.Number9, CtrlShift),
        Writing("Quote", "quote"),
        Writing("Code block", "codeblock"),
        Writing("Table", "table"),
        Writing("Horizontal line", "rule"),
        Writing("Web link    Ctrl+Shift+K", "weblink", VirtualKey.K, CtrlShift),
        new("Larger text    Ctrl++", () => ResizeText(1), KeyChord.Plus.Key, KeyChord.Plus.Modifiers) { Early = true },
        new("Smaller text    Ctrl+−", () => ResizeText(-1), (VirtualKey)189) { Early = true },
        new("Default text size    Ctrl+0", () => ResizeText(0), VirtualKey.Number0) { Early = true },
        new("Save    Ctrl+S", () => Guard(sheetVisible ? SaveSource : () => SaveOrTell(finished: true)), VirtualKey.S),
        new("Close tab    Ctrl+W", () =>
        {
            if ((sheetVisible ? sheet?.Path : current?.Path) is { } path) Guard(() => CloseTab(path));
        }, VirtualKey.W),
        new("Rename    F2", () => Rename(), VirtualKey.F2, VirtualKeyModifiers.None),
        new("Back    Alt+←", () => GoBack(), VirtualKey.Left, VirtualKeyModifiers.Menu),
        new("Forward    Alt+→", () => GoForward(), VirtualKey.Right, VirtualKeyModifiers.Menu),
        new("Insert link    Ctrl+K", () => AddLink(), VirtualKey.K),
        new("Toggle task   Ctrl+Enter", () => ActivateLine()),
        new("Toggle reading view    Ctrl+E", ToggleReading, VirtualKey.E),
        new("Live preview", () => SelectMode("live")),
        new("Split preview    Ctrl+Shift+E", () => SelectMode("split"), VirtualKey.E,
            VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Focus mode    F11", () => ToggleFocus(), VirtualKey.F11, VirtualKeyModifiers.None),
        new("Sidebar    Ctrl+Shift+B", () => ToggleLeft(), VirtualKey.B, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Outline and links    Ctrl+Shift+O", () => ToggleRight(), VirtualKey.O, CtrlShift),
        new("HTML apps and source", () => Guard(ChooseSheet)),
        new("Switch vault…", ChooseVault),
        new("Open folder…", () => Guard(OpenVault)),
        new("New vault…", () => Guard(NewVault)),
        new("Export as PDF…", () => Guard(() => ExportPdf())),
        new("Export vault…", () => Guard(ExportVault)),
        new("Sync and conflicts", () => Guard(SyncPanel)),
        new("Version history", () => Guard(sheetVisible ? SourceHistory : History)),
        new("Recover deleted notes", () => Guard(MissingNotes)),
        new("Drafts", () => Guard(Drafts)),
        new("Review suggestions", () => Guard(Changes)),
        new("Approval history", () => Guard(UndoApproval)),
        new("JavaScript plugins", () => Guard(Plugins)),
        new("Convert bullets to a Markdown list", () => Guard(() => Transform("markdownList"))),
        new("Open tasks in selection", () => Guard(() => Transform("taskList"))),
        new("AI panel    Ctrl+`", () => Guard(ToggleAgent), (VirtualKey)192),
        new("Settings    Ctrl+,", () => Guard(Settings), (VirtualKey)188),
        new("AI settings", () => Guard(ConfigureEndpoint)),
        new("Commands    Ctrl+P", () => Guard(Palette), VirtualKey.P)
    ];
    private void ConfigureShortcuts()
    {
        shortcuts.Clear();
        Shell.KeyboardAccelerators.Clear();
        var hints = new Dictionary<string,string>();
        var numbered = Enumerable.Range(1, 9).Select(number =>
            new ActionItem(number.ToString(), () => Guard(() => SelectTab(number)), (VirtualKey)((int)VirtualKey.Number0 + number)));
        // The plus needs Shift on many keyboards, and the block of digits has keys of its own.
        var others = new (VirtualKey Key, VirtualKeyModifiers Mods, int Steps)[]
        {
            ((VirtualKey)187, VirtualKeyModifiers.Control, 1), ((VirtualKey)187, CtrlShift, 1), (VirtualKey.Add, VirtualKeyModifiers.Control, 1),
            (VirtualKey.Subtract, VirtualKeyModifiers.Control, -1), (VirtualKey.NumberPad0, VirtualKeyModifiers.Control, 0)
        }.Select(size => new ActionItem("size", () => ResizeText(size.Steps), size.Key, size.Mods) { Early = true });
        // Keys that someone chose go before those that came with the app.
        foreach (var command in numbered.Concat(Commands().OrderByDescending(c => prefs.KeyBindings.ContainsKey(c.Id))).Concat(others))
        {
            KeyChord key = prefs.KeyBindings.GetValueOrDefault(command.Id, command.Default);
            if (key != command.Default && !key.CanAssign()) key = command.Default;
            if (key != command.Default && command.Key != VirtualKey.None)
                hints[command.Default.Display()] = key.Display();
            if (key == default || !shortcuts.TryAdd(key, command)) continue;
            var accel = new KeyboardAccelerator { Key = key.Key, Modifiers = key.Modifiers };
            accel.Invoked += (_, args) =>
            {
                if (!ready || dialogOpen || composing || composingFind || composingQuery || sourceComposing || closing || navigating) return;
                if (WritesCharacter(key.Modifiers)) return;
                if (command.Writes && Editor.FocusState == FocusState.Unfocused) return;
                if (Prompt != null && Prompt.FocusState != FocusState.Unfocused && (int)command.Key is not (188 or 192)) return;
                args.Handled = true;
                command.Run();
            };
            Shell.KeyboardAccelerators.Add(accel);
        }
        UiText.Hints = hints;
    }

    private async Task<ContentDialogResult> Ask(string title, UIElement content, string primary,
        string alternate = "", string? close = null, Action<ContentDialog>? init = null)
    {
        if (dialogOpen || composing || closed) return ContentDialogResult.None;
        var dialog = new ContentDialog {
            XamlRoot = Shell.XamlRoot, RequestedTheme = prefs.Theme, Title = title, Content = content,
            PrimaryButtonText = primary, SecondaryButtonText = alternate, CloseButtonText = close ?? Tr("Cancel")
        };
        // What was typed into a form is not thrown away by a click beside it.
        bool typed = false;
        content.AddHandler(UIElement.KeyDownEvent, new KeyEventHandler((_, _) => typed = true), true);
        dialog.Opened += (_, _) =>
        {
            // WinUI places the dimmed background in a popup separate from the dialog.
            foreach (var popup in Microsoft.UI.Xaml.Media.VisualTreeHelper.GetOpenPopupsForXamlRoot(dialog.XamlRoot))
            {
                if (popup.Child is not FrameworkElement { Name: "SmokeLayerBackground" } backdrop) continue;
                backdrop.IsHitTestVisible = backdrop.IsTapEnabled = true;
                backdrop.Tapped += (_, e) => { e.Handled = true; if (!typed || dialog.Tag is FilterTag) dialog.Hide(); };
                break;
            }
        };
        dialogOpen = true;
        openDialog = dialog;
        try { init?.Invoke(dialog); return await dialog.ShowAsync(); }
        finally { dialogOpen = false; openDialog = null; }
    }
    private ContentDialog? openDialog;
    private const string FilterTag = "filter";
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
        return await FilterList(title, Tr("Filter"), filter => options
            .Where(s => s.Contains(filter, StringComparison.CurrentCultureIgnoreCase)).ToArray());
    }

    private async Task<string?> FilterList(string title, string hint, Func<string,string[]> load)
    {
        var field = new TextBox { PlaceholderText = hint, IsSpellCheckEnabled = false };
        var choices = new ListView { MaxHeight = 320, MinHeight = 80, IsItemClickEnabled = true };
        AutomationProperties.SetName(field, hint);
        AutomationProperties.SetName(choices, title);
        string? chosen = null;
        bool typing = false;
        var result = await Ask(title, Column(field, choices), Tr("Select"), init: dialog =>
        {
            void Update()
            {
                if (typing) return;
                choices.ItemsSource = load(field.Text.Trim());
                choices.SelectedIndex = choices.Items.Count > 0 ? 0 : -1;
                dialog.IsPrimaryButtonEnabled = choices.SelectedIndex >= 0;
                if (choices.SelectedItem != null) choices.ScrollIntoView(choices.SelectedItem);
            }
            field.TextChanged += (_, _) => Update();
            field.TextCompositionStarted += (_, _) => { typing = true; dialog.IsPrimaryButtonEnabled = false; };
            field.TextCompositionEnded += (_, _) => { typing = false; Update(); };
            dialog.Tag = FilterTag;
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) => field.Focus(FocusState.Keyboard);
            field.KeyDown += (_, e) =>
            {
                if (typing || choices.Items.Count == 0 || e.Key is not (VirtualKey.Up or VirtualKey.Down)) return;
                int delta = e.Key == VirtualKey.Down ? 1 : -1;
                choices.SelectedIndex = (choices.SelectedIndex + delta + choices.Items.Count) % choices.Items.Count;
                choices.ScrollIntoView(choices.SelectedItem);
                e.Handled = true;
            };
            choices.ItemClick += (_, e) => { chosen = (string)e.ClickedItem; dialog.Hide(); };
            Update();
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
        string LabelFor(ActionItem command)
        {
            var key = prefs.KeyBindings.GetValueOrDefault(command.Id, command.Default);
            return key == default ? command.Title : command.Title + "    " + key.Display();
        }
        string? selected = await Pick(Tr("Commands"), commands.Select(LabelFor).ToArray());
        commands.FirstOrDefault(c => LabelFor(c) == selected)?.Run();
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
            text = (await LocalHistory(owner, path, () => owner == vault && current?.Path == path))?.Text;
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
        var missing = await vault.Call<string[]>("missingNotes");
        if (missing.Length == 0) { Message(Tr("No deleted notes. The notes that you delete can be restored here.")); return; }
        var path = await Pick(MissingTitle, missing);
        if (path == null) return;
        var preview = await vault.Call<Note>("missingNote", new() { ["path"] = path });
        bool erasing = false;
        var erase = new Button { Content = Tr("Erase for good…"), HorizontalAlignment = HorizontalAlignment.Right };
        var choice = await Ask(MissingTitle, Column(Label(path), Body(Tr("Local copy"), preview.Text),
            Label(Tr("Restored notes will sync. The moved file stays in place.")), erase), Tr("Restore to original location"), Tr("Save as new note"),
            init: dialog => erase.Click += (_, _) => { erasing = true; dialog.Hide(); });
        if (erasing)
        {
            var notice = await vault.Call<EraseNotice>("eraseWarning", new() { ["path"] = path });
            if (!await Confirm(Tr("Erase for good?"), Label(notice.Warning), Tr("Erase"))) return;
            var result = await vault.Call<Erased>("eraseMissing", new() { ["path"] = path, ["version"] = preview.Version });
            Message(result.Note ?? Tr("Erased from this device."));
            return;
        }
        if (choice == ContentDialogResult.Primary)
        {
            LoadNote(await vault.Call<Note>("restoreMissing", new() { ["path"] = path, ["version"] = preview.Version }));
            ScheduleSync();
            Guard(Refresh);
        }
        else if (choice == ContentDialogResult.Secondary) await CopyRevision(preview.Text);
    });

    private static string Beginning(string text)
    {
        var line = text.ReplaceLineEndings(" ").Trim();
        return line[..Math.Min(line.Length, 52)];
    }
    // The core hands over 100 versions at a time, the latest first.
    private async Task<Revision?> LocalHistory(Vault owner, string path, Func<bool> relevant)
    {
        string? before = null;
        for (int seen = 0; ;)
        {
            var rows = await owner.Call<Revision[]>("history", new() { ["path"] = path, ["before"] = before });
            if (!relevant()) return null;
            var options = rows.Select((r, i) => $"{seen + i + 1}  " + (r.Until is { } at
                ? Tr("Until {0}", DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime.ToString("yyyy/MM/dd HH:mm")) + "    " : "") + Beginning(r.Text)).ToList();
            if (rows.Length == 100) options.Add(Tr("Older versions"));
            var selected = await Pick(Tr("Version history"), options.ToArray());
            if (selected == null || !relevant()) return null;
            int index = options.IndexOf(selected);
            if (index < rows.Length) return rows[index];
            seen += rows.Length;
            before = rows[^1].Id;
        }
    }
    private async Task<Revision?> RevisionChoice(string title, Revision[] revisions)
    {
        var options = revisions.Select((r, i) => $"{i + 1}  {r.Path}    {Beginning(r.Text)}").ToArray();
        var selected = await Pick(title, options);
        return selected is null ? null : revisions[Array.IndexOf(options, selected)];
    }
    private async Task CopyRevision(string text)
    {
        var saved = await vault.SaveNew(Blank() with { Text = text });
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
                var decision = await Ask(Tr("Unsaved changes"), Body(Tr("Draft"), local), Tr("Save as another note"), Tr("Retry"));
                if (decision == ContentDialogResult.Primary) await KeepText();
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
