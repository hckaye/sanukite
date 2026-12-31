using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using System.Text;
using System.Text.RegularExpressions;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private bool composingFind, replaced;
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
                input.TextChanged += (_, _) => replaced = false;
            }
            // Right after a replacement the fields have nothing of their own to take back.
            FindPanel!.PreviewKeyDown += (_, e) =>
            {
                if (!replaced || composingFind || !CanEdit || PressedKey(e.Key) != new KeyChord(VirtualKey.Z, VirtualKeyModifiers.Control)) return;
                e.Handled = true;
                Editor.TextDocument.Undo();
                Locate(0);
            };
        }
        CloseCompletions();
        replaced = false;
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
    private static bool IsBoundary(string text, int at) =>
        at == 0 || at == text.Length || !char.IsLowSurrogate(text[at]);

    private static bool IsWord(string text, int position)
    {
        if ((uint)position >= (uint)text.Length) return false;
        if (position > 0 && char.IsLowSurrogate(text[position])) position--;
        return Rune.TryGetRuneAt(text, position, out var rune) &&
            (Rune.IsLetterOrDigit(rune) || Rune.GetUnicodeCategory(rune) is
                System.Globalization.UnicodeCategory.ConnectorPunctuation or
                System.Globalization.UnicodeCategory.NonSpacingMark or
                System.Globalization.UnicodeCategory.SpacingCombiningMark);
    }

    private bool ScanMatches(string text, Func<int,int,System.Text.RegularExpressions.Match?,bool> visit)
    {
        var term = Needle.Text;
        if (term.Length == 0) return true;
        bool words = WholeWords.IsChecked == true;
        bool Accept(int start, int end) => IsBoundary(text, start) && IsBoundary(text, end) &&
            (!words || !IsWord(text, start - 1) && !IsWord(text, end));
        if (UseRegex.IsChecked != true)
        {
            var comparison = FindComparison;
            for (int at = 0; (at = text.IndexOf(term, at, comparison)) >= 0; at += term.Length)
                if (Accept(at, at + term.Length) && !visit(at, term.Length, null)) break;
            return true;
        }
        try
        {
            var options = RegexOptions.CultureInvariant | RegexOptions.Multiline | RegexOptions.NonBacktracking;
            if (MatchCase.IsChecked != true) options |= RegexOptions.IgnoreCase;
            var pattern = new Regex(term, options, TimeSpan.FromMilliseconds(100));
            for (var m = pattern.Match(text); m.Success; m = m.NextMatch())
                if (Accept(m.Index, m.Index + m.Length) && !visit(m.Index, m.Length, m)) break;
            return true;
        }
        catch (Exception ex) when (ex is ArgumentException or NotSupportedException or RegexMatchTimeoutException)
        {
            FindCount.Text = ex is RegexMatchTimeoutException ? Tr("Search timed out") : Tr("Invalid regex");
            EnableReplace(false);
            return false;
        }
    }

    // When nothing is left to replace, the keyboard goes to the text, where Undo takes it back.
    private void EnableReplace(bool enabled)
    {
        Enable(ReplaceButton, enabled, FocusEditor);
        Enable(ReplaceAllButton, enabled, FocusEditor);
    }

    private void Locate(int direction, bool select = true)
    {
        if (!Finding || composingFind || composing || current == null) return;
        var term = Needle.Text;
        var text = Snapshot();
        var selection = Editor.TextDocument.Selection;
        int start = selection.StartPosition, end = selection.EndPosition;
        int hits = 0, index = 0;
        (int At, int Length) first = (-1,0), last = (-1,0), found = (-1,0);
        if (!ScanMatches(text, (at, length, _) =>
        {
            if (first.At < 0) first = (at, length);
            last = (at, length);
            hits++;
            bool skipEmpty = direction > 0 && length == 0 && at == start && start == end;
            if (direction < 0 ? at < start : found.At < 0 && !skipEmpty && at >= (direction == 0 ? start : end))
                (found, index) = (last, hits);
            return true;
        })) return;
        EnableReplace(hits > 0);
        if (hits == 0)
        {
            FindCount.Text = term.Length == 0 ? "" : Tr("No results");
            return;
        }
        if (found.At < 0) (found, index) = direction < 0 ? (last, hits) : (first, 1);
        if (select)
        {
            selection.SetRange(found.At, found.At + found.Length);
            ShowPlace(found.At, Aim.Show, 0.25);
        }
        FindCount.Text = $"{index} / {hits}";
    }

    private void ReplaceMatches(bool all)
    {
        if (!Finding || composingFind || composing || navigating || sheetVisible || current == null ||
            Editor.IsReadOnly || prefs.Mode == "read" || Needle.Text == "") return;
        string value = Replacement.Text, text = Snapshot();
        var doc = Editor.TextDocument;
        var selection = doc.Selection;
        int start = Math.Min(selection.StartPosition, text.Length), end = Math.Min(selection.EndPosition, text.Length);
        var output = new StringBuilder();
        int copyFrom = 0;
        const int maxBytes = 50 * 1024 * 1024;
        bool matched = false, tooLarge = false;
        if (!ScanMatches(text, (at, length, match) =>
        {
            if (!all && (start != at || end != at + length)) return at < start;
            string replacement = match?.Result(value) ?? value;
            matched = true;
            if (!all) { value = replacement; return false; }
            if (output.Length + (long)at - copyFrom + replacement.Length > maxBytes)
            {
                tooLarge = true;
                return false;
            }
            output.Append(text, copyFrom, at - copyFrom).Append(replacement);
            copyFrom = at + length;
            return true;
        })) return;
        if (!matched)
        {
            Locate(0);
            return;
        }
        if (tooLarge) { Message(Tr("The replacement is too large."), InfoBarSeverity.Warning); return; }
        if (all)
        {
            var changed = output.Append(text, copyFrom, text.Length - copyFrom).ToString();
            if (changed == text) return;
            var (from, last, next) = ChangedRange(text, changed);
            (start, end, value) = (from, last, changed[from..next]);
        }
        if (Encoding.UTF8.GetByteCount(text.AsSpan(0,start)) + (long)Encoding.UTF8.GetByteCount(value)
            + Encoding.UTF8.GetByteCount(text.AsSpan(end)) > maxBytes)
        { Message(Tr("The replacement is too large."), InfoBarSeverity.Warning); return; }
        doc.BeginUndoGroup();
        try
        {
            doc.GetRange(start, end).SetText(TextSetOptions.None, value);
            var caret = all ? start : start + value.Length;
            selection.SetRange(caret, caret);
        }
        finally { doc.EndUndoGroup(); }
        replaced = true;
        Locate(0);
    }
}
