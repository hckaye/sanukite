using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private bool composingFind;
    private bool Finding => FindPanel?.Visibility == Visibility.Visible;
    private StringComparison FindComparison => MatchCase.IsChecked == true ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;

    private void ShowFind(bool replace)
    {
        if (!ready || composing || composingFind || sheetVisible || current == null) return;
        if (prefs.Mode == "read") ToggleReading();
        if (FindPanel == null)
        {
            FindName(nameof(FindPanel));
            foreach (var input in new[] { Needle, Replacement })
            {
                input.TextCompositionStarted += (_, _) => composingFind = true;
                input.TextCompositionEnded += (_, _) =>
                {
                    composingFind = false;
                    if (input == Needle) Locate(0);
                };
            }
        }
        CloseCompletions();
        FindPanel!.Visibility = Visibility.Visible;
        ReplaceToggle.IsChecked = replace;
        ReplacePanel.Visibility = Visible(replace);
        var selection = Editor.TextDocument.Selection;
        var text = Snapshot();
        if (selection.EndPosition > selection.StartPosition && selection.EndPosition <= text.Length)
        {
            string selected = text[selection.StartPosition..selection.EndPosition];
            if (!selected.Contains('\n')) Needle.Text = selected;
        }
        Needle.Focus(FocusState.Keyboard);
        Needle.SelectAll();
        Locate(0);
    }

    private void HideFind(object? sender = null, RoutedEventArgs? args = null)
    {
        if (!Finding) return;
        FindPanel.Visibility = Visibility.Collapsed;
        FocusEditor();
    }
    private void ToggleReplace(object sender, RoutedEventArgs args) => ReplacePanel.Visibility = Visible(ReplaceToggle.IsChecked == true);
    private void FindChanged(object sender, TextChangedEventArgs args) => Locate(0);
    private void CaseChanged(object sender, RoutedEventArgs args) => Locate(0);
    private void FindUp(object sender, RoutedEventArgs args) => Locate(-1);
    private void FindDown(object sender, RoutedEventArgs args) => Locate(1);
    private void ReplaceOne(object sender, RoutedEventArgs args) => ReplaceMatches(false);
    private void ReplaceAll(object sender, RoutedEventArgs args) => ReplaceMatches(true);
    private void FindKeys(object sender, KeyRoutedEventArgs e)
    {
        if (composingFind) return;
        if (e.Key == VirtualKey.Escape) { e.Handled = true; HideFind(); }
        if (e.Key == VirtualKey.Enter && (Needle.FocusState != FocusState.Unfocused || Replacement.FocusState != FocusState.Unfocused))
        {
            e.Handled = true;
            if (Replacement.FocusState != FocusState.Unfocused) ReplaceMatches(IsKeyDown(VirtualKey.Control));
            else Locate(IsKeyDown(VirtualKey.Shift) ? -1 : 1);
        }
    }

    // Positions are UTF-16 offsets into the same LF-normalized snapshot used for edits.
    private void Locate(int direction, bool select = true)
    {
        if (!Finding || composingFind || composing || current == null) return;
        var term = Needle.Text;
        var text = Snapshot();
        var selection = Editor.TextDocument.Selection;
        int start = selection.StartPosition, end = selection.EndPosition;
        int hits = 0, index = 0, first = -1, last = -1, found = -1;
        var comparison = FindComparison;
        for (int at = 0; term.Length > 0 && (at = text.IndexOf(term, at, comparison)) >= 0; at += term.Length)
        {
            if (first < 0) first = at;
            last = at;
            hits++;
            if (direction < 0 ? at < start : found < 0 && at >= (direction == 0 ? start : end))
                (found, index) = (at, hits);
        }
        ReplaceButton.IsEnabled = ReplaceAllButton.IsEnabled = hits > 0;
        if (hits == 0)
        {
            FindCount.Text = term.Length == 0 ? "" : Tr("No results");
            return;
        }
        if (found < 0) (found, index) = direction < 0 ? (last, hits) : (first, 1);
        if (select)
        {
            selection.SetRange(found, found + term.Length);
            selection.ScrollIntoView(PointOptions.Start);
        }
        FindCount.Text = $"{index} / {hits}";
    }

    private void ReplaceMatches(bool all)
    {
        if (!Finding || composingFind || composing || navigating || sheetVisible || current == null ||
            Editor.IsReadOnly || prefs.Mode == "read" || Needle.Text == "") return;
        string term = Needle.Text, value = Replacement.Text, text = Snapshot();
        var doc = Editor.TextDocument;
        var selection = doc.Selection;
        int start = Math.Min(selection.StartPosition, text.Length), end = Math.Min(selection.EndPosition, text.Length);
        if (all)
        {
            var changed = text.Replace(term, value, FindComparison);
            if (changed == text) return;
            start = text.AsSpan().CommonPrefixLength(changed.AsSpan());
            if (start > 0 && start < text.Length && char.IsLowSurrogate(text[start])) start--;
            end = text.Length;
            value = changed[start..];
        }
        else if (!text.AsSpan(start, end - start).Equals(term, FindComparison))
        {
            Locate(0);
            return;
        }
        doc.BeginUndoGroup();
        try
        {
            doc.GetRange(start, end).SetText(TextSetOptions.None, value);
            var caret = all ? start : start + value.Length;
            selection.SetRange(caret, caret);
        }
        finally { doc.EndUndoGroup(); }
        Locate(0);
    }
}
