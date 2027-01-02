using System.Text.Json.Nodes;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace Sanukite.Desktop;

// The lines that a selection touches. The middle part is the selection.
internal record Lines(string Before, string Selected, string After);

public sealed partial class Workspace
{
    private bool CanEdit => !composing && !composingFind && !navigating && !dialogOpen &&
        ready && !sheetVisible && current != null && !Editor.IsReadOnly;

    // The core decides what a key or a command does to these lines, the same for every client.
    // False where the key keeps its own meaning.
    private bool Format(string action)
    {
        if (!CanEdit) return false;
        if (prefs.Mode == "read") ToggleReading();
        if (Edit(action) is not var (first, before, next)) return false;
        var doc = Editor.TextDocument;
        string after = next.Before + next.Selected + next.After;
        if (before != after)
        {
            // One replacement is one step for Undo.
            var (from, to, until) = ChangedRange(before, after);
            doc.GetRange(first + from, first + to).SetText(TextSetOptions.None, after[from..until]);
        }
        int caret = first + next.Before.Length;
        doc.Selection.SetRange(caret, caret + next.Selected.Length);
        FocusEditor();
        Keep(false, new(0, Aim.Caret));
        return true;
    }
    // Where the lines begin that an action is about, what they say, and what they say after it.
    private (int First, string Before, Lines Next)? Edit(string action)
    {
        var doc = Editor.TextDocument;
        var text = Snapshot();
        int start = Math.Min(doc.Selection.StartPosition, text.Length), end = Math.Min(doc.Selection.EndPosition, text.Length);
        // Whole lines that are selected end before the line below them.
        if (end > start && text[end - 1] == '\n') end--;
        int first = text.AsSpan(0, start).LastIndexOf('\n') + 1;
        int last = text.IndexOf('\n', end) is int stop && stop >= 0 ? stop : text.Length;
        if (action is "enter" or "indent" or "outdent") (first, last) = Block(text, first, last);
        else if (TableActions.Any(change => change.Action == action)) (first, last) = Block(text, first, last, int.MaxValue);
        else if (action is "lineUp" or "lineDown") (first, last) = OneMore(text, first, last);
        // This needs no Vault and no disk. A key press has to know at once whether it was used.
        var next = Vault.Request<Lines?>(new()
        {
            ["op"] = "edit", ["action"] = action, ["tab"] = Math.Clamp(prefs.TabSize, 1, 8), ["language"] = UiText.Language,
            ["lines"] = new JsonObject { ["before"] = text[first..start], ["selected"] = text[start..end], ["after"] = text[end..last] }
        });
        return next == null ? null : (first, text[first..last], next);
    }

    // Links to files or notes in the place of this part of a text, one to a line. A table, a fence or the
    // properties that they meet stay whole, so they can come to stand a little beside it.
    private static Lines WithLinks(string text, int start, int end, string links) => Vault.Request<Lines>(new()
    {
        ["op"] = "edit", ["action"] = "insert", ["text"] = links, ["language"] = UiText.Language,
        ["lines"] = new JsonObject { ["before"] = text[..start], ["selected"] = text[start..end], ["after"] = text[end..] }
    });
    private void PutLinks(string links, int start, int end)
    {
        if (prefs.Mode == "read" && !sheetVisible) ToggleReading();
        var (doc, text, tick) = (Editor.TextDocument, Snapshot(), serial);
        var (from, to) = (doc.Selection.StartPosition, doc.Selection.EndPosition);
        var placed = WithLinks(text, start, end, links);
        string after = placed.Before + placed.After;
        // Behind this place everything moves on. A caret where the links were put goes behind them.
        int rest = text.Length;
        for (int i = placed.After.Length; rest > 0 && i > 0 && text[rest - 1] == placed.After[i - 1]; --i) --rest;
        int Shift(int at) => at >= start && at <= end ? placed.Before.Length : at > rest ? at + after.Length - text.Length : at;
        var (first, last, next) = ChangedRange(text, after);
        doc.GetRange(first, last).SetText(TextSetOptions.None, after[first..next]);
        doc.Selection.SetRange(Shift(from), Shift(to));
        // The reading view hides the text control, which may then not tell that it changed.
        if (tick == serial) Edited();
        if (from <= end && to >= start) Keep(false, new(0, Aim.Caret));
    }

    // The commands for the rows and the columns of a table, three by three in its menu.
    private static readonly (string Title, string Action)[] TableActions =
    [
        ("Insert row above", "rowAbove"), ("Insert row below", "rowBelow"), ("Delete row", "rowDelete"),
        ("Insert column before", "columnBefore"), ("Insert column after", "columnAfter"), ("Delete column", "columnDelete"),
        ("Align left", "alignLeft"), ("Align center", "alignCenter"), ("Align right", "alignRight")
    ];
    private void ChangeTable(string action)
    {
        if (Format(action) || !InTable()) return;
        if (action == "rowDelete") Message(Tr("The heading row cannot be deleted."));
        else if (action == "columnDelete") Message(Tr("The last column cannot be deleted."));
    }
    private bool InTable()
    {
        if (!CanEdit) return false;
        var (start, end) = SelectedLines();
        return Words(start, end).Contains('|') && Edit("alignLeft") != null;
    }
    private MenuFlyout TableMenu(Action done)
    {
        var menu = new MenuFlyout();
        for (int i = 0; i < TableActions.Length; ++i)
        {
            if (i > 0 && i % 3 == 0) menu.Items.Add(new MenuFlyoutSeparator());
            var (title, action) = TableActions[i];
            MenuAction(menu, Tr(title), "", () => { done(); Format(action); });
            menu.Items[^1].IsEnabled = action is not ("rowDelete" or "columnDelete") || Edit(action) != null;
        }
        return menu;
    }
    // The menu of the text belongs to the system, which fills it each time that it opens.
    private void ConfigureTextMenu()
    {
        // All fields of text share one. The text of the note has its own.
        var flyout = new TextCommandBarFlyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedLeft };
        Editor.ContextFlyout = flyout;
        flyout.Opening += (_, _) =>
        {
            if (CanEdit && HoldsText())
            {
                var paste = new AppBarButton { Label = Tr("Paste as plain text"), KeyboardAcceleratorTextOverride = UiText.Shortcut("Ctrl+Shift+V") };
                paste.Click += (_, _) => { flyout.Hide(); PastePlain(); };
                flyout.SecondaryCommands.Add(paste);
            }
            if (!InTable()) return;
            flyout.SecondaryCommands.Add(new AppBarSeparator());
            flyout.SecondaryCommands.Add(new AppBarButton { Label = Tr("Table"), Icon = new FontIcon { Glyph = "\uE8A9" }, Flyout = TableMenu(flyout.Hide) });
        };
    }

    private static bool HoldsText()
    {
        try { return Clipboard.GetContent().Contains(StandardDataFormats.Text); }
        // Another program has it open.
        catch (System.Runtime.InteropServices.COMException) { return false; }
    }

    // These lines and the one above and below them, whose place they can take.
    private static (int First, int Last) OneMore(string text, int first, int last) =>
        (LineStart(text, first - 1), last < text.Length ? LineEnd(text, last + 1) : last);

    // The lines around these up to an empty one. Enter and Tab depend on the list or the table that a line belongs to.
    private static (int First, int Last) Block(string text, int first, int last, int limit = 20_000)
    {
        int from = first, to = last;
        while (first > 0 && from - first < limit)
        {
            int above = first < 2 ? 0 : text.LastIndexOf('\n', first - 2) + 1;
            if (text.AsSpan(above, first - 1 - above).IsWhiteSpace()) break;
            first = above;
        }
        while (last < text.Length && last - to < limit)
        {
            int below = text.IndexOf('\n', last + 1) is int stop && stop >= 0 ? stop : text.Length;
            if (text.AsSpan(last + 1, below - last - 1).IsWhiteSpace()) break;
            last = below;
        }
        return (first, last);
    }

    // Most lines are prose. They keep the key without a look at the whole note.
    private bool ContinueList()
    {
        if (!CanEdit) return false;
        int caret = Editor.TextDocument.Selection.StartPosition, end = Editor.TextDocument.Selection.EndPosition;
        // Tab selects the cells of a table, and Enter goes on from there. It would put a line break in
        // the place of the words otherwise.
        bool cell = caret != end;
        if (!cell && !prefs.ContinueLists) return false;
        if (cell && SelectedLines() is var (first, last))
        {
            string row = Words(first, last);
            return !row.Contains('\n') && row.Contains('|') && OnRow(Snapshot(), first) && Format("enter");
        }
        Editor.TextDocument.GetRange(SelectedLines().start, caret).GetText(TextGetOptions.None, out string line);
        return line.AsSpan().TrimStart(" \t") is [var mark, ..] &&
            (mark is '-' or '*' or '+' or '>' or '|' || char.IsAsciiDigit(mark) || line.Contains('|') && OnRow(Snapshot(), caret)) && Format("enter");
    }

    // AltGr arrives as Ctrl+Alt and writes characters such as "@" on many keyboards.
    private static bool WritesCharacter(VirtualKeyModifiers held) =>
        held.HasFlag(VirtualKeyModifiers.Control | VirtualKeyModifiers.Menu) && IsKeyDown(VirtualKey.RightMenu);

    // The keys by which RichEdit gives the text looks that Markdown does not have: bold, italic and
    // underline, the sides of a paragraph, the distance of its lines, letters below and above the
    // line, capitals, bullets and sizes. Here they do what the app has for them, or nothing.
    private static bool StylesText(KeyChord pressed) => pressed.Modifiers switch
    {
        VirtualKeyModifiers.Control => pressed.Key is VirtualKey.B or VirtualKey.I or VirtualKey.U or
            VirtualKey.E or VirtualKey.J or VirtualKey.L or VirtualKey.R or
            VirtualKey.Number1 or VirtualKey.Number2 or VirtualKey.Number5 or (VirtualKey)187,
        CtrlShift => pressed.Key is VirtualKey.A or VirtualKey.L or (VirtualKey)187 or (VirtualKey)188 or (VirtualKey)190,
        _ => false
    };

    // The keys by which RichEdit puts an accent on the next letter. Where the app has a command for
    // one of them, the command goes first. The others keep that use.
    private static bool AccentsText(KeyChord pressed) => pressed.Modifiers switch
    {
        VirtualKeyModifiers.Control => (int)pressed.Key is 186 or 188 or 191 or 192 or 222,
        CtrlShift => (int)pressed.Key is 186 or 191 or 192 or 222 || pressed.Key is VirtualKey.Number2 or VirtualKey.Number6 or VirtualKey.Number7,
        _ => false
    };

    private bool EditKey(VirtualKey key) => EditKey(PressedKey(key));
    private bool EditKey(KeyChord pressed)
    {
        if (!CanEdit) return false;
        var key = pressed.Key;
        if (key == VirtualKey.Enter && pressed.Modifiers == VirtualKeyModifiers.None) return ContinueList();
        // A line break without the mark of a list. RichEdit would go on in the same paragraph.
        if (key == VirtualKey.Enter && pressed.Modifiers == VirtualKeyModifiers.Shift) { Insert("\n"); return true; }
        if (key == VirtualKey.Tab && pressed.Modifiers is VirtualKeyModifiers.None or VirtualKeyModifiers.Shift)
            return Format(pressed.Modifiers == VirtualKeyModifiers.None ? "indent" : "outdent");
        if (WritesCharacter(pressed.Modifiers)) return false;
        bool style = StylesText(pressed);
        if (!shortcuts.TryGetValue(pressed, out var command) || !style && !command.Early && !AccentsText(pressed)) return style;
        command.Run();
        return true;
    }

    private void FormatClick(object sender, RoutedEventArgs e) => FormatMenu().ShowAt((FrameworkElement)sender);
    private MenuFlyout FormatMenu()
    {
        var menu = new MenuFlyout();
        void Add(string title, string action, string keys = "") => MenuAction(menu, Tr(title), "", () => Format(action), keys);
        Add("Bold", "bold", "Ctrl+B");
        Add("Italic", "italic", "Ctrl+I");
        Add("Strikethrough", "strike", "Ctrl+Shift+X");
        Add("Inline code", "code", "Ctrl+Shift+C");
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Heading 1", "heading1", "Ctrl+Alt+1");
        Add("Heading 2", "heading2", "Ctrl+Alt+2");
        Add("Heading 3", "heading3", "Ctrl+Alt+3");
        Add("Plain text", "text", "Ctrl+Alt+0");
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Bulleted list", "bullets", "Ctrl+Shift+8");
        Add("Numbered list", "numbers", "Ctrl+Shift+7");
        Add("Task list", "tasks", "Ctrl+Shift+9");
        Add("Quote", "quote");
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Code block", "codeblock");
        Add("Table", "table");
        Add("Horizontal line", "rule");
        Add("Web link", "weblink", "Ctrl+Shift+K");
        return menu;
    }

    // Makes the text of notes larger or smaller by some steps, or takes the default for 0.
    private void ResizeText(int steps)
    {
        double size = steps == 0 ? Preferences.DefaultFontSize : Math.Clamp(prefs.FontSize + steps, 11, 44);
        if (size != prefs.FontSize)
        {
            prefs.FontSize = size;
            ApplyEditorSettings();
            Schedule(syntax, 1);
            if (!IsSmoke) prefs.Persist();
        }
        Message(Tr("Text size: {0}", size));
    }

    private int turned;
    private void ConfigureTextSize() => PageArea.AddHandler(PointerWheelChangedEvent, new PointerEventHandler((_, e) =>
    {
        if (e.KeyModifiers != VirtualKeyModifiers.Control || composing) return;
        e.Handled = true;
        // A touchpad sends a step in small parts.
        turned += e.GetCurrentPoint(PageArea).Properties.MouseWheelDelta;
        int steps = turned / 120;
        turned -= steps * 120;
        if (steps != 0) ResizeText(steps);
    }), true);
}
