using System.Text.RegularExpressions;
using Microsoft.UI.Text;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private bool CanEdit => !composing && !composingFind && !navigating && !dialogOpen &&
        ready && !sheetVisible && current != null && !Editor.IsReadOnly;

    private void FormatSelection(string marker)
    {
        if (!CanEdit) return;
        if (prefs.Mode == "read") ToggleReading();
        var selection = Editor.TextDocument.Selection;
        var text = Snapshot();
        int first = Math.Min(selection.StartPosition, text.Length), last = Math.Min(selection.EndPosition, text.Length);
        int width = marker.Length;
        var selected = text[first..last];
        bool outside = first >= width && last + width <= text.Length &&
            text[(first - width)..first] == marker && text[last..(last + width)] == marker;
        bool inside = selected.Length >= width * 2 && selected.StartsWith(marker, StringComparison.Ordinal) &&
            selected.EndsWith(marker, StringComparison.Ordinal);
        if (outside)
        {
            first -= width;
            last += width;
        }
        if (!outside && inside) selected = selected[width..^width];
        string next = inside || outside ? selected : marker + selected + marker;
        int start = inside || outside ? first : first + width;
        Editor.TextDocument.GetRange(first, last).SetText(TextSetOptions.None, next);
        selection.SetRange(start, start + selected.Length);
        FocusEditor();
    }

    [GeneratedRegex(@"^([ \t]*(?:>[ \t]*)*)(?:(?:([-*+])|([0-9]{1,9})([.)]))[ \t]+(\[[xX ]\][ \t]+)?)?", RegexOptions.CultureInvariant)]
    private static partial Regex ListMarker();

    private bool ContinueList()
    {
        if (!CanEdit || !prefs.ContinueLists) return false;
        var selection = Editor.TextDocument.Selection;
        var text = Snapshot();
        int caret = Math.Min(selection.StartPosition, text.Length);
        if (caret != selection.EndPosition) return false;
        int start = text.AsSpan(0, caret).LastIndexOf('\n') + 1;
        var line = text[start..caret];
        var match = ListMarker().Match(line);
        if (match.Length == 0) return false;
        var g = match.Groups;
        string prefix = g[1].Value;
        if (line.AsSpan(match.Length).Trim().Length == 0 && (caret == text.Length || text[caret] == '\n'))
        {
            if (g[2].Success || g[3].Success || prefix.Contains('>'))
            {
                int at = g[2].Success || g[3].Success ? prefix.Length : prefix.LastIndexOf('>');
                selection.SetRange(start + at, caret);
                Insert("");
                return true;
            }
            return false;
        }
        if (g[2].Success) prefix += g[2].Value + " ";
        else if (g[3].Success)
        {
            var number = int.Parse(g[3].Value, System.Globalization.CultureInfo.InvariantCulture) + 1;
            prefix += number.ToString(System.Globalization.CultureInfo.InvariantCulture).PadLeft(g[3].Length, '0') + g[4].Value + " ";
        }
        if (g[5].Success) prefix += "[ ] ";
        Insert("\n" + prefix);
        return true;
    }

    private bool IndentLines(bool decrease)
    {
        if (!CanEdit) return false;
        var selection = Editor.TextDocument.Selection;
        var text = Snapshot();
        int start = Math.Min(selection.StartPosition, text.Length), end = Math.Min(selection.EndPosition, text.Length);
        int first = text.AsSpan(0, start).LastIndexOf('\n') + 1;
        int width = Math.Clamp(prefs.TabSize, 1, 8);
        if (!decrease && start == end && ListMarker().Match(text[first..start]).Length == 0)
        {
            Insert(new string(' ', width - (start - first) % width));
            return true;
        }
        int last = end > start && text[end-1] == '\n' ? end - 1 : end;
        last = text.IndexOf('\n', last) is int stop && stop >= 0 ? stop : text.Length;
        string[] lines = text[first..last].Split('\n');
        int total = 0;
        for (int i = 0; i < lines.Length; ++i)
        {
            string line = lines[i];
            if (decrease)
            {
                int drop = line.StartsWith('\t') ? 1 : Math.Min(width, line.Length - line.TrimStart(' ').Length);
                lines[i] = line[drop..];
            }
            else lines[i] = new string(' ', width) + line;
            int delta = lines[i].Length - line.Length;
            if (i == 0) start = Math.Max(first, start + delta);
            total += delta;
        }
        if (total == 0) return false;
        Editor.TextDocument.GetRange(first, last).SetText(TextSetOptions.None, string.Join("\n", lines));
        selection.SetRange(start, Math.Max(start, end + total));
        return true;
    }

    private bool EditKey(VirtualKey key)
    {
        bool ctrl = IsKeyDown(VirtualKey.Control), shift = IsKeyDown(VirtualKey.Shift);
        if (!CanEdit || IsKeyDown(VirtualKey.Menu)) return false;
        if (!ctrl && !shift && key == VirtualKey.Enter) return ContinueList();
        if (!ctrl && key == VirtualKey.Tab) return IndentLines(shift);
        if (key == VirtualKey.Escape && Finding) { HideFind(); return true; }
        if (ctrl && !shift && key is VirtualKey.B or VirtualKey.I)
        {
            // RichEdit would otherwise create a rich-text style outside Markdown.
            if (shortcuts.TryGetValue(new(key, VirtualKeyModifiers.Control), out var command)) command.Run();
            return true;
        }
        return false;
    }
}
