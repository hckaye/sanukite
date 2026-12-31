using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;
using Windows.Data.Text;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private int countTicket;
    private bool countsSelection;

    /// <summary>Words as Windows divides them, also in Japanese, and characters without line breaks.</summary>
    internal static (int Words, int Characters) CountText(string text)
    {
        int words = 0, characters = 0;
        WordsSegmenter? segmenter = null;
        bool japanese = false;
        // A line at a time, so that the segments of a long note are never all in memory.
        foreach (var part in text.AsSpan().EnumerateLines())
        {
            if (part.IsEmpty) continue;
            foreach (var _ in part.EnumerateRunes()) characters++;
            bool kana = part.IndexOfAnyInRange('\u3041', '\u9fff') >= 0;
            if (segmenter == null || kana != japanese) segmenter = new WordsSegmenter((japanese = kana) ? "ja-JP" : "en-US");
            foreach (var token in segmenter.GetTokens(part.ToString()))
                if (token.Text.Any(char.IsLetterOrDigit)) words++;
        }
        return (words, characters);
    }

    /// <summary>Counts once the writing or the selecting rests, away from the window.</summary>
    private async void CountSoon()
    {
        int ticket = ++countTicket;
        if (Stats is not { Visibility: Visibility.Visible }) return;
        try
        {
            await Task.Delay(250);
            if (ticket != countTicket || !ready || composing || current is null) return;
            var text = Snapshot();
            var selection = Editor.TextDocument.Selection;
            int start = Math.Clamp(selection.StartPosition, 0, text.Length), end = Math.Clamp(selection.EndPosition, start, text.Length);
            bool selected = end > start;
            var part = selected ? text[start..end] : text;
            var (words, characters) = await Task.Run(() => CountText(part));
            if (ticket != countTicket) return;
            countsSelection = selected;
            Stats.Text = selected
                ? Tr("Selection · Words: {0} · Characters: {1}", words.ToString("N0"), characters.ToString("N0"))
                : Tr("Words: {0} · Characters: {1}", words.ToString("N0"), characters.ToString("N0"));
        }
        // The words are a courtesy. Nothing else waits for them.
        catch (Exception error) when (error is COMException or ArgumentException) { Stats.Text = ""; }
    }

    /// <summary>A caret that only moves changes no count.</summary>
    private void CountSelection()
    {
        var selection = Editor.TextDocument.Selection;
        if (countsSelection || selection.StartPosition != selection.EndPosition) CountSoon();
    }
}
