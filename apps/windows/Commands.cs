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
        // What the settings of a person call it, also after the command got another name.
        public string? Known { get; init; }
        // A name that depends on the open note.
        public string? Shown { get; init; }
        public string Id => Known ?? (Key == VirtualKey.None ? Caption : Caption.Split("  ", 2, StringSplitOptions.TrimEntries)[0]);
        public string Title => Key == VirtualKey.None ? Get(Caption) : Get(Caption).Split("  ", 2, StringSplitOptions.TrimEntries)[0];
        public string? Keys => Key != VirtualKey.None && Caption.LastIndexOf("  ", StringComparison.Ordinal) is >= 0 and var at ? Caption[(at + 2)..] : null;
        public KeyChord Default => Key == VirtualKey.None ? default : new(Key, Mods);
        // Runs before the text control sees the key, which has rich text of its own on some of them.
        public bool Early { get; init; }
        // Needs the caret in the note.
        public bool Writes { get; init; }
        // Changes the rows and columns of the table at the caret.
        public bool Table { get; init; }
        // Needs a note, so an HTML page in front of it leaves the command out.
        public bool Note { get; init; }
        // Other words that find it.
        public string? Also { get; init; }
    }
    private const VirtualKeyModifiers CtrlShift = VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift,
        CtrlAlt = VirtualKeyModifiers.Control | VirtualKeyModifiers.Menu;
    private ActionItem Writing(string caption, string action, VirtualKey key = VirtualKey.None,
        VirtualKeyModifiers mods = VirtualKeyModifiers.Control) => new(caption, () => Format(action), key, mods) { Early = true, Writes = true };

    // Every client has the same list in the same order.
    private ActionItem[] Commands() => [
        new("New note    Ctrl+N", () => NewNote(), VirtualKey.N),
        new("New tab    Ctrl+T", () => NewNote(), VirtualKey.T),
        new("New folder    Ctrl+Shift+N", () => Guard(() => NewFolder("")), VirtualKey.N, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Open note    Ctrl+O", () => Guard(QuickOpen), VirtualKey.O),
        new("Search notes    Ctrl+Shift+F", SearchSelection, VirtualKey.F, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Open today’s note", () => Guard(DailyNote)) { Known = "Open today's note" },
        new("Bookmarks", () => Guard(ShowBookmarks)),
        new("Add bookmark", () =>
        {
            if (current is { Version.Length: >0 } note && !sheetVisible) Guard(() => ToggleBookmark(note.Path));
        }) { Known = "Toggle bookmark", Note = true, Shown = BookmarkLabel(current?.Path ?? "") },
        new("Insert template…", () => Guard(InsertTemplate)) { Note = true },
        new("Properties    Ctrl+;", () => Guard(EditProperties), KeyChord.Semicolon) { Note = true },
        new("Tags", () => Guard(ShowTags)),
        new("Graph    Ctrl+G", () => Guard(() => ShowGraph(false)), VirtualKey.G),
        new("Unlinked mentions", ShowMentions) { Note = true },
        new("Find in note    Ctrl+F", () => ShowFind(false), VirtualKey.F) { Note = true },
        new("Replace    Ctrl+H", () => ShowFind(true), VirtualKey.H) { Note = true },
        new("Next match    F3", () => { if (Finding) Locate(1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.None) { Note = true },
        new("Previous match    Shift+F3", () => { if (Finding) Locate(-1); else ShowFind(false); }, VirtualKey.F3, VirtualKeyModifiers.Shift) { Note = true },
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
        Writing("Quote", "quote") with { Also = Get("Insert quote") },
        Writing("Code block", "codeblock") with { Also = Get("Insert code") },
        Writing("Table", "table") with { Also = Get("Insert table") },
        .. TableActions.Select(change => new ActionItem(change.Title, () => ChangeTable(change.Action)) { Early = true, Writes = true, Table = true }),
        Writing("Horizontal line", "rule") with { Also = Get("Insert line") },
        Writing("Web link    Ctrl+Shift+K", "weblink", VirtualKey.K, CtrlShift),
        new("Insert link    Ctrl+K", () => AddLink(), VirtualKey.K) { Note = true },
        new("Attach file…", () => Attach()) { Note = true },
        new("Toggle task    Ctrl+L", () => TickLine(), VirtualKey.L) { Known = "Toggle task   Ctrl+Enter", Early = true, Writes = true },
        new("Save    Ctrl+S", () => Guard(sheetVisible ? SaveSource : () => SaveOrTell(finished: true)), VirtualKey.S),
        new("Rename…    F2", () => Rename(), VirtualKey.F2, VirtualKeyModifiers.None) { Known = "Rename" },
        new("Move to…", () => WithNote(ChooseDestination)) { Note = true },
        new("Duplicate", () => WithNote(row => Duplicate(row.Path))) { Note = true },
        new("Copy link", () => WithNote(row => CopyText(LinkFor(row)))) { Note = true },
        new("Copy path", () => WithNote(row => CopyText(row.Path))) { Note = true },
        new("Show in File Explorer", () => WithNote(row => ShowInExplorer(row))) { Note = true },
        new("Export as PDF…", () => { if (!sheetVisible) Guard(() => ExportPdf()); }) { Note = true },
        new("Delete…", () => WithNote(DeleteEntry)) { Note = true },
        new("Next tab    Ctrl+Tab", () => Guard(() => CycleTab(1)), VirtualKey.Tab),
        new("Previous tab    Ctrl+Shift+Tab", () => Guard(() => CycleTab(-1)), VirtualKey.Tab, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Move tab left    Ctrl+Shift+Page Up", () => MoveActiveTab(-1), VirtualKey.PageUp, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Move tab right    Ctrl+Shift+Page Down", () => MoveActiveTab(1), VirtualKey.PageDown, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Pin tab", () => { if (ActiveTab is { } path && !(current is { Version.Length: 0 } && current.Path == path)) TogglePin(path); }) { Known = "Pin or unpin tab", Shown = PinLabel(ActiveTab ?? "") },
        new("Close other tabs", () => { if (ActiveTab is { } path) Guard(() => CloseOthers(path)); }),
        new("All open tabs", () => ListTabs()),
        new("Close tab    Ctrl+W", () =>
        {
            if ((sheetVisible ? sheet?.Path : current?.Path) is { } path) Guard(() => CloseTab(path));
        }, VirtualKey.W),
        new("Reopen closed tab    Ctrl+Shift+T", () => Guard(ReopenTab), VirtualKey.T, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Back    Alt+←", () => GoBack(), VirtualKey.Left, VirtualKeyModifiers.Menu),
        new("Forward    Alt+→", () => GoForward(), VirtualKey.Right, VirtualKeyModifiers.Menu),
        new("Live preview", () => SelectMode("live")) { Note = true },
        new("Source", () => SelectMode("source")) { Note = true },
        new("Split view    Ctrl+Shift+E", () => SelectMode("split"), VirtualKey.E, CtrlShift) { Note = true },
        new("Reading view", () => SelectMode("read")) { Note = true },
        new("Toggle reading view    Ctrl+E", ToggleReading, VirtualKey.E),
        new("Focus mode    F11", () => ToggleFocus(), VirtualKey.F11, VirtualKeyModifiers.None),
        new("Sidebar    Ctrl+Shift+B", () => ToggleLeft(), VirtualKey.B, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("Outline and links    Ctrl+Shift+O", () => ToggleRight(), VirtualKey.O, CtrlShift),
        new("Collapse all", CollapseAll),
        new("Expand all", ExpandAll),
        new("Larger text    Ctrl++", () => ResizeText(1), KeyChord.Plus.Key, KeyChord.Plus.Modifiers) { Early = true },
        new("Smaller text    Ctrl+−", () => ResizeText(-1), (VirtualKey)189) { Early = true },
        new("Default text size    Ctrl+0", () => ResizeText(0), VirtualKey.Number0) { Early = true },
        new("Switch vault…", ChooseVault),
        new("Open folder…", () => Guard(OpenVault)),
        new("New vault…", () => Guard(NewVault)),
        new("Export vault…", () => Guard(ExportVault)),
        new("HTML apps and source", () => Guard(ChooseSheet)),
        new("Sync and conflicts", () => Guard(SyncPanel)),
        new("Drafts and history", () => Guard(sheetVisible ? SourceHistory : Versions)),
        new("Restore deleted notes", () => Guard(MissingNotes)),
        new("Suggested changes", () => Guard(Changes)),
        new("Approval history", () => Guard(UndoApproval)),
        new("Open tasks in selection", () => Guard(() => Transform("taskList"))) { Note = true },
        new("Convert bullets to a Markdown list", () => Guard(() => Transform("markdownList"))) { Note = true },
        // Behind those for the note, so that the word finds "Move to…" first.
        Writing("Move line up    Alt+↑", "lineUp", VirtualKey.Up, VirtualKeyModifiers.Menu),
        Writing("Move line down    Alt+↓", "lineDown", VirtualKey.Down, VirtualKeyModifiers.Menu),
        new("Plugins", () => Guard(Plugins)),
        new("AI panel    Ctrl+`", () => Guard(ToggleAgent), (VirtualKey)192),
        new("AI settings", () => Guard(ConfigureEndpoint)),
        new("Settings    Ctrl+,", () => Guard(Settings), (VirtualKey)188),
        new("Keyboard shortcuts    Ctrl+/", () => Guard(() => ShowSettings("Keyboard shortcuts")), (VirtualKey)191),
        new("Manual    F1", () => Guard(() => OpenWeb(Manual)), VirtualKey.F1, VirtualKeyModifiers.None),
        new("About Sanukite", () => Guard(() => ShowSettings("Help"))),
        new("Previous results   Ctrl+Page Up", () => Guard(() => MovePage(false)), VirtualKey.PageUp),
        new("Next results   Ctrl+Page Down", () => Guard(() => MovePage(true)), VirtualKey.PageDown),
        new("Commands    Ctrl+P", () => Guard(Palette), VirtualKey.P)
    ];
    // A new note has no file yet that could be moved or copied.
    private void WithNote(Func<Row, Task> work)
    {
        if (sheetVisible || current == null) return;
        if (current.Version.Length == 0) { Message(Tr("Save the note first.")); return; }
        var row = new Row(current.Path, "");
        Guard(() => work(row));
    }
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
            // The labels are written for an English keyboard. They name the key that works.
            if (command.Keys is { } label && label != key.Display()) hints[label] = key.Display();
            if (key == default || !shortcuts.TryAdd(key, command)) continue;
            var accel = new KeyboardAccelerator { Key = key.Key, Modifiers = key.Modifiers };
            accel.Invoked += (_, args) =>
            {
                if (!ready || dialogOpen || composing || composingFind || composingQuery || sourceComposing || closing || navigating) return;
                if (WritesCharacter(key.Modifiers)) return;
                if (command.Writes && Editor.FocusState == FocusState.Unfocused) return;
                if (Prompt != null && Prompt.FocusState != FocusState.Unfocused && (int)command.Key is not (112 or 188 or 191 or 192)) return;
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
        PlainText(content);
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
            // Text that is only read is no place to start with. Enter does what the dialog is about.
            if (FocusManager.GetFocusedElement(dialog.XamlRoot) is TextBlock or RichTextBlock or TextBox { IsReadOnly: true })
                Part(dialog, dialog.DefaultButton == ContentDialogButton.Primary ? "PrimaryButton" : "CloseButton")?.Focus(FocusState.Programmatic);
        };
        dialogOpen = true;
        openDialog = dialog;
        try { init?.Invoke(dialog); return await dialog.ShowAsync(); }
        finally
        {
            dialogOpen = false;
            openDialog = null;
            ++asked;
            ReturnFocus();
            KeepFocus();
        }
    }
    private ContentDialog? openDialog;
    private const string FilterTag = "filter";
    // Enter does what the question is about. For something that cannot come back it cancels.
    private async Task<bool> Confirm(string title, UIElement content, string action, bool final = false) =>
        await Ask(title, content, action, init: dialog =>
            dialog.DefaultButton = final ? ContentDialogButton.Close : ContentDialogButton.Primary) == ContentDialogResult.Primary;
    // The text of a dialog has no caret and is no stop for the keyboard.
    private static void PlainText(UIElement content)
    {
        if (content is TextBlock text) text.IsTextSelectionEnabled = false;
        else if (content is Panel panel) foreach (var child in panel.Children) PlainText(child);
        else if (content is ScrollViewer { Content: UIElement inside }) PlainText(inside);
    }
    private static Button? Part(DependencyObject node, string name)
    {
        for (int i = 0; i < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(node); i++)
        {
            var child = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(node, i);
            if (child is Button button && button.Name == name) return button;
            if (Part(child, name) is { } part) return part;
        }
        return null;
    }
    private static StackPanel Column(params UIElement[] children)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var child in children) box.Children.Add(child);
        return box;
    }
    // describe gives the name of an option and what stands smaller behind it, as the folder of a note.
    private async Task<string?> Pick(string title, string[] options, Func<string, (string Name, string Place)>? describe = null)
    {
        if (options.Length == 0) { Message(Tr("No results")); return null; }
        // Thousands of names are compared away from the window.
        return await FilterList(title, Tr("Filter"), filter => options.Length > 500
            ? Task.Run(() => Typed.Find(options, describe, filter)) : Task.FromResult(Typed.Find(options, describe, filter)), describe);
    }

    private Task<string?> FilterList(string title, string hint, Func<string, string[]> load) =>
        FilterList(title, hint, filter => Task.FromResult(load(filter)), null);

    private async Task<string?> FilterList(string title, string hint, Func<string, Task<string[]>> load, Func<string, (string Name, string Place)>? describe)
    {
        describe ??= option => (option, "");
        var field = new TextBox { PlaceholderText = hint, IsSpellCheckEnabled = false };
        var choices = new ListView { MaxHeight = 320, MinHeight = 80, IsItemClickEnabled = true, ItemTemplate = (DataTemplate)Shell.Resources["ChoiceRow"] };
        var muted = Themed("MutedBrush");
        var none = new TextBlock { Text = Tr("No results"), Foreground = muted, Visibility = Visibility.Collapsed,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var area = new Grid();
        area.Children.Add(choices);
        area.Children.Add(none);
        string Spoken(string option)
        {
            var (name, place) = describe(option);
            return place == "" ? name : name + "  " + place;
        }
        choices.ContainerContentChanging += (_, e) =>
        {
            if (e.InRecycleQueue || e.Item is not string option || e.ItemContainer.ContentTemplateRoot is not TextBlock row) return;
            var (name, place) = describe(option);
            row.Inlines.Clear();
            row.Inlines.Add(new Microsoft.UI.Xaml.Documents.Run { Text = name });
            if (place != "") row.Inlines.Add(new Microsoft.UI.Xaml.Documents.Run { Text = "   " + place, FontSize = 12, Foreground = muted });
            AutomationProperties.SetName(e.ItemContainer, Spoken(option));
            HintRow(row, Spoken(option));
        };
        AutomationProperties.SetName(field, hint);
        AutomationProperties.SetName(choices, title);
        string? chosen = null;
        bool typing = false;
        int asked = 0;
        var updating = Task.CompletedTask;
        // The keyboard stays in the field, so a screen reader is told which row Enter takes.
        void Say() { if (choices.SelectedItem is string option) Announce(choices, Spoken(option)); }
        // A dialog gives the keyboard back to what had it when it opened, and that is the unseen field.
        var origin = HoldsKeys();
        ExpectKeys();
        var result = await Ask(title, Column(field, area), Tr("Select"), init: dialog =>
        {
            async Task Update()
            {
                if (typing) return;
                int ticket = ++asked;
                // The rows stay until the answer comes.
                var found = await load(field.Text.Trim());
                if (ticket != asked || closed) return;
                var before = choices.SelectedItem as string;
                choices.ItemsSource = found;
                choices.SelectedIndex = found.Length > 0 ? 0 : -1;
                none.Visibility = Visible(found.Length == 0);
                dialog.IsPrimaryButtonEnabled = found.Length > 0;
                if (choices.SelectedItem != null) choices.ScrollIntoView(choices.SelectedItem);
                if (before != null && choices.SelectedItem as string != before) Say();
            }
            void Narrow() => Guard(() => updating = Update());
            field.TextChanged += (_, _) => Narrow();
            field.TextCompositionStarted += (_, _) => { typing = true; dialog.IsPrimaryButtonEnabled = false; };
            field.TextCompositionEnded += (_, _) => { typing = false; Narrow(); };
            dialog.Tag = FilterTag;
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) =>
            {
                field.Focus(FocusState.Keyboard);
                if (TakeKeys() is not { Length: > 0 } early) return;
                field.Text = early + field.Text;
                field.Select(field.Text.Length, 0);
            };
            dialog.PrimaryButtonClick += async (_, args) =>
            {
                // Enter can come before the answer about the last letter.
                if (updating.IsCompleted) return;
                var deferral = args.GetDeferral();
                try { await updating; }
                catch (IOException) { }
                finally
                {
                    args.Cancel = choices.SelectedIndex < 0;
                    deferral.Complete();
                }
            };
            field.KeyDown += (_, e) =>
            {
                if (typing || choices.Items.Count == 0 || e.Key is not (VirtualKey.Up or VirtualKey.Down)) return;
                int delta = e.Key == VirtualKey.Down ? 1 : -1;
                choices.SelectedIndex = (choices.SelectedIndex + delta + choices.Items.Count) % choices.Items.Count;
                choices.ScrollIntoView(choices.SelectedItem);
                Say();
                e.Handled = true;
            };
            choices.ItemClick += (_, e) => { chosen = (string)e.ClickedItem; dialog.Hide(); };
            Narrow();
        });
        TakeKeys();
        if (!dialogOpen && !closed && origin is { IsLoaded: true })
        {
            lastFocus = origin;
            ReturnFocus();
        }
        return chosen ?? (result == ContentDialogResult.Primary ? (string?)choices.SelectedItem : null);
    }

    // A dialog needs a moment to open. Letters that are typed in it belong to its field and not to the
    // note, so an unseen field has the keyboard until then.
    private void ExpectKeys()
    {
        if (dialogOpen || composing || closed) return;
        if (EarlyKeys == null) FindName(nameof(EarlyKeys));
        EarlyKeys!.Text = "";
        EarlyKeys.Visibility = Visibility.Visible;
        EarlyKeys.UpdateLayout();
        EarlyKeys.Focus(FocusState.Programmatic);
    }
    private string TakeKeys()
    {
        if (EarlyKeys is not { Visibility: Visibility.Visible }) return "";
        string typed = EarlyKeys.Text;
        EarlyKeys.Text = "";
        bool here = EarlyKeys.FocusState != FocusState.Unfocused;
        EarlyKeys.Visibility = Visibility.Collapsed;
        if (here) ReturnFocus();
        return typed;
    }

    // A tooltip for a row whose words are cut. The rows of a list are used again for other words.
    private static void HintRow(TextBlock row, string words)
    {
        if (row.Tag == null) row.IsTextTrimmedChanged += (_, _) => ToolTipService.SetToolTip(row, row.IsTextTrimmed ? row.Tag : null);
        row.Tag = words;
        ToolTipService.SetToolTip(row, row.IsTextTrimmed ? words : null);
    }
    private void PaletteClick(object sender, RoutedEventArgs e) => Guard(Palette);
    private async Task Palette()
    {
        var commands = CommandsHere().ToList();
        foreach (var plugin in session.Plugins.Values.Where(_ => !sheetVisible))
            foreach (var item in plugin.Commands)
                commands.Add(new($"{plugin.Id}   /   {item.Title}", () => Guard(() => Transform(item.Id, plugin.Id))));
        string LabelFor(ActionItem command)
        {
            var key = prefs.KeyBindings.GetValueOrDefault(command.Id, command.Default);
            var title = command.Shown ?? command.Title;
            return key == default ? title : title + "    " + key.Display();
        }
        // Those for a table stand behind the others, and outside of one only a search has them.
        bool inside = InTable();
        string[] usual = [.. commands.Where(c => !c.Table).Select(LabelFor)], table = [.. commands.Where(c => c.Table).Select(LabelFor)];
        var also = commands.Where(c => c.Also != null).ToDictionary(LabelFor, c => c.Also!);
        string? selected = await FilterList(Tr("Commands"), Tr("Filter"), typed => CommandsFor(usual, table, typed, inside, also));
        commands.FirstOrDefault(c => LabelFor(c) == selected)?.Run();
    }
    private IEnumerable<ActionItem> CommandsHere()
    {
        if (!sheetVisible) return Commands();
        bool row = FocusedRow() is { Editable: true };
        return Commands().Where(command => command.Id switch
        {
            // It also works on the row of the list that has the keyboard.
            "Rename" => row,
            "Toggle reading view" => sheet is { Html: true },
            _ => !command.Note && !command.Writes
        });
    }
    private static string[] CommandsFor(string[] usual, string[] table, string typed, bool inside, Dictionary<string, string>? also = null) =>
        [.. Typed.Find(usual, label => (label, also?.GetValueOrDefault(label) ?? ""), typed), .. typed.Length > 0 || inside ? Typed.Find(table, null, typed) : []];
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
                Tr("{0}  ·  Version {1}  ·  {2} B", DateTimeOffset.FromUnixTimeMilliseconds(row.Created).LocalDateTime.ToString("G"), row.Seq, (row.Size).ToString("N0"))).ToList();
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

    private static string MissingTitle => Tr("Restore deleted notes");
    private Task MissingNotes() => Navigate(async () =>
    {
        var missing = await vault.Call<string[]>("missingNotes", new() { ["includeAttachments"] = true });
        if (missing.Length == 0) { Message(Tr("No deleted notes. The notes that you delete can be restored here.")); return; }
        var path = await Pick(MissingTitle, missing, NoteRow);
        if (path == null) return;
        var preview = await vault.Call<Missing>("missingNote", new() { ["path"] = path });
        bool erasing = false;
        var erase = new Button { Content = Tr("Erase for good…"), HorizontalAlignment = HorizontalAlignment.Right };
        var choice = await Ask(MissingTitle, Column(Label(PlainPath(path)), preview.Text is { } text ? Body(Tr("Local copy"), text) : Label(SizeText(preview.Size)),
            Label(Tr("Restored notes will sync. The moved file stays in place.")), erase), Tr("Restore to original location"), preview.Text == null ? "" : Tr("Save as new note"),
            init: dialog => erase.Click += (_, _) => { erasing = true; dialog.Hide(); });
        if (erasing)
        {
            var notice = await vault.Call<EraseNotice>("eraseWarning", new() { ["path"] = path });
            if (!await Confirm(Tr("Erase for good?"), Label(notice.Warning), Tr("Erase"), final: true)) return;
            var result = await vault.Call<Erased>("eraseMissing", new() { ["path"] = path, ["version"] = preview.Version });
            Message(result.Note ?? Tr("Erased from this device."));
            return;
        }
        if (choice == ContentDialogResult.Primary)
        {
            var restored = await vault.Call<Missing>("restoreMissing", new() { ["path"] = path, ["version"] = preview.Version });
            if (restored.Text != null) LoadNote(new(restored.Path, restored.Text, restored.Version));
            ScheduleSync();
            Guard(Refresh);
        }
        else if (choice == ContentDialogResult.Secondary && preview.Text != null) await CopyRevision(preview.Text);
    });

    // The core hands over 100 versions at a time, the latest first.
    private async Task<Revision?> LocalHistory(Vault owner, string path, Func<bool> relevant)
    {
        string? before = null;
        for (int seen = 0; ;)
        {
            var rows = await owner.Call<Revision[]>("history", new() { ["path"] = path, ["before"] = before });
            if (!relevant()) return null;
            var options = rows.Select((r, i) => $"{When(r)}    {Beginning(r.Text)}    ({seen + i + 1})").ToList();
            if (rows.Length == 100) options.Add(Tr("Older versions"));
            var selected = await Pick(Tr("Version history"), options.ToArray());
            if (selected == null || !relevant()) return null;
            int index = options.IndexOf(selected);
            if (index < rows.Length) return rows[index];
            seen += rows.Length;
            before = rows[^1].Id;
        }
    }
    private async Task CopyRevision(string text)
    {
        var saved = await vault.SaveNew(Blank() with { Text = text });
        LoadNote(saved);
        ScheduleSync();
        Guard(Refresh);
    }

    private async Task CheckDrafts() => await CheckDrafts(false);
    private async Task CheckDrafts(bool tell)
    {
        var owner = vault;
        var drafts = await owner.Call<Revision[]>("drafts");
        if (owner != vault) return;
        Recovery.Visibility = Visible(drafts.Length > 0);
        if (tell && drafts.Length > 0)
            Message(Tr("There is text that was not saved."), InfoBarSeverity.Warning, Tr("Review drafts"), Versions);
    }

    private static string TaskListLabel => Tr("Open tasks in selection");
    private async Task Plugins()
    {
        string[] choices = [Tr("Convert bullets in selection"), TaskListLabel, Tr("Install from folder…"), ..session.Plugins.Keys];
        var selected = await Pick(Tr("Plugins"), choices);
        if (selected == choices[0]) await Transform("markdownList");
        else if (selected == choices[1]) await Transform("taskList");
        else if (selected == choices[2])
        {
            var directory = await PickFolder();
            if (directory == null) return;
            var plugin = await vault.Call<Plugin>("install", new() { ["directory"] = directory });
            var info = Label(Tr("{0}\n\nPermissions for this vault\n{1}\n\nCommands\n{2}", directory,
                string.Join("\n", plugin.Permissions), string.Join("\n", plugin.Commands.Select(c => c.Title))));
            if (!await Confirm(plugin.Id, info, Tr("Allow"), final: true)) return;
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
        var count = Label(items.GetArrayLength() == 0 ? Tr("No results") : Tr("{0}  ·  Read only", items.GetArrayLength()));
        if (items.GetArrayLength() == 0) count.HorizontalAlignment = HorizontalAlignment.Center;
        var body = Column(count);
        foreach (var item in items.EnumerateArray())
        {
            body.Children.Add(Subheading(item.GetProperty("title").GetString()!));
            if (item.TryGetProperty("description", out var detail))
                body.Children.Add(Label(detail.GetString()!));
        }
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }
}
