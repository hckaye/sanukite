using System.Text.Json.Nodes;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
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
        var doc = Editor.TextDocument;
        var text = Snapshot();
        int start = Math.Min(doc.Selection.StartPosition, text.Length), end = Math.Min(doc.Selection.EndPosition, text.Length);
        // Whole lines that are selected end before the line below them.
        if (end > start && text[end - 1] == '\n') end--;
        int first = text.AsSpan(0, start).LastIndexOf('\n') + 1;
        int last = text.IndexOf('\n', end) is int stop && stop >= 0 ? stop : text.Length;
        if (action is "enter" or "indent" or "outdent") (first, last) = Block(text, first, last);
        // This needs no Vault and no disk. A key press has to know at once whether it was used.
        var next = Vault.Request<Lines?>(new()
        {
            ["op"] = "edit", ["action"] = action, ["tab"] = Math.Clamp(prefs.TabSize, 1, 8), ["language"] = UiText.Language,
            ["lines"] = new JsonObject { ["before"] = text[first..start], ["selected"] = text[start..end], ["after"] = text[end..last] }
        });
        if (next == null) return false;
        string before = text[first..last], after = next.Before + next.Selected + next.After;
        if (before != after)
        {
            // One replacement is one step for Undo.
            var (from, to, until) = ChangedRange(before, after);
            doc.GetRange(first + from, first + to).SetText(TextSetOptions.None, after[from..until]);
        }
        int caret = first + next.Before.Length;
        doc.Selection.SetRange(caret, caret + next.Selected.Length);
        doc.Selection.ScrollIntoView(PointOptions.None);
        FocusEditor();
        return true;
    }

    // The lines around these up to an empty one. Enter and Tab depend on the list or the table that a line belongs to.
    private static (int First, int Last) Block(string text, int first, int last)
    {
        const int limit = 20_000;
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
        if (!CanEdit || !prefs.ContinueLists) return false;
        int caret = Editor.TextDocument.Selection.StartPosition;
        if (caret != Editor.TextDocument.Selection.EndPosition) return false;
        Editor.TextDocument.GetRange(SelectedLines().start, caret).GetText(TextGetOptions.None, out string line);
        return line.AsSpan().TrimStart(" \t") is [var mark, ..] &&
            (mark is '-' or '*' or '+' or '>' or '|' || char.IsAsciiDigit(mark)) && Format("enter");
    }

    // AltGr arrives as Ctrl+Alt and writes characters such as "@" on many keyboards.
    private static bool WritesCharacter(VirtualKeyModifiers held) =>
        held.HasFlag(VirtualKeyModifiers.Control | VirtualKeyModifiers.Menu) && IsKeyDown(VirtualKey.RightMenu);

    private bool EditKey(VirtualKey key)
    {
        if (!CanEdit) return false;
        var pressed = PressedKey(key);
        if (key == VirtualKey.Enter && pressed.Modifiers == VirtualKeyModifiers.None) return ContinueList();
        if (key == VirtualKey.Tab && pressed.Modifiers is VirtualKeyModifiers.None or VirtualKeyModifiers.Shift)
            return Format(pressed.Modifiers == VirtualKeyModifiers.None ? "indent" : "outdent");
        if (key == VirtualKey.Escape && Finding) { HideFind(); return true; }
        if (WritesCharacter(pressed.Modifiers)) return false;
        // RichEdit would otherwise create a rich-text style outside Markdown.
        bool style = pressed.Modifiers == VirtualKeyModifiers.Control && key is VirtualKey.B or VirtualKey.I or VirtualKey.U;
        if (!shortcuts.TryGetValue(pressed, out var command) || !style && !command.Early) return style;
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
