using Microsoft.UI.Text;

namespace Sanukite.Desktop;

// Undo and Redo of the tabs that are not shown. One text control shows every note, so its history is
// read when a note leaves and built again when that note comes back.
public sealed partial class Workspace
{
    private sealed record Step(int Start, string Removed, string Added);
    // The text of the note stands after the first Done steps. The others wait for Redo.
    private sealed record Past(string Path, string Version, Step[] Steps, int Done)
    {
        public int Size => Steps.Sum(step => step.Removed.Length + step.Added.Length);
    }
    private readonly List<Past> pasts = [];
    // The characters that all of them hold, and the text that is read to find the steps of one.
    private const int MostPast = 2_000_000, MostRead = 8_000_000, MostSteps = 100;

    // The steps of the shown text, or null when there are none. The control is left on another text.
    private Past? TakePast(string path, string version, string text)
    {
        text = LineBreaks(text);
        var doc = Editor.TextDocument;
        bool waiting = doc.CanRedo();
        if (!waiting && !doc.CanUndo()) return null;
        if (Source() != text) return null;
        int read = text.Length;
        int Walk(Func<bool> more, Action move, Action<string, string> found)
        {
            int moves = 0;
            for (string shown = text; moves < MostSteps && read < MostRead && more(); ++moves)
            {
                move();
                string next = Source();
                read += next.Length;
                if (next != shown) found(shown, next);
                shown = next;
            }
            return moves;
        }
        static Step Between(string before, string after)
        {
            var (start, end, next) = ChangedRange(before, after);
            return new(start, before[start..end], after[start..next]);
        }
        var steps = new List<Step>();
        int undone = Walk(doc.CanUndo, doc.Undo, (shown, older) => steps.Add(Between(older, shown)));
        steps.Reverse();
        int done = steps.Count;
        if (waiting)
        {
            while (undone-- > 0) doc.Redo();
            Walk(doc.CanRedo, doc.Redo, (shown, newer) => steps.Add(Between(shown, newer)));
        }
        return steps.Count == 0 ? null : new(path, version, [.. steps], done);
    }

    // Makes the steps again, each as one step of the control. False when the text is then another one.
    private bool BringPast(Past past, string text)
    {
        string oldest = text = LineBreaks(text);
        foreach (var step in past.Steps.Take(past.Done).Reverse())
            oldest = string.Concat(oldest.AsSpan(0, step.Start), step.Removed, oldest.AsSpan(step.Start + step.Added.Length));
        SetDocument(oldest);
        SpaceLines();
        var doc = Editor.TextDocument;
        doc.ClearUndoRedoHistory();
        foreach (var step in past.Steps)
        {
            doc.BeginUndoGroup();
            try
            {
                doc.GetRange(step.Start, step.Start + step.Removed.Length)
                    .SetText(TextSetOptions.None, step.Added);
            }
            finally { doc.EndUndoGroup(); }
        }
        for (int i = past.Steps.Length; i > past.Done; --i) doc.Undo();
        return Source() == text;
    }

    private bool spaced;
    // The distance of the lines belongs to the paragraphs of the control, and Undo would take it back.
    // So this comes before the history starts. A note with the usual distance needs nothing.
    private void SpaceLines()
    {
        bool usual = prefs.LineSpacing == Preferences.DefaultLineSpacing;
        if (usual && !spaced) return;
        spaced = !usual;
        Editor.TextDocument.GetRange(0, TextConstants.MaxUnitCount).ParagraphFormat
            .SetLineSpacing(LineSpacingRule.Multiple, (float)(prefs.LineSpacing / Preferences.DefaultLineSpacing));
    }

    // Another distance for the note that is open. Its text, its steps and its place stay.
    private void Respace()
    {
        if (current == null || composing) return;
        string text = Source();
        var place = Here;
        bool locked = Editor.IsReadOnly;
        injecting = true;
        try
        {
            Editor.IsReadOnly = false;
            if (TakePast(current.Path, "", text) is not { } past || !BringPast(past, text))
            {
                if (Source() != text) SetDocument(text);
                SpaceLines();
                Editor.TextDocument.ClearUndoRedoHistory();
            }
            Editor.TextDocument.Selection.SetRange(place.Caret, place.Caret);
            if (place.Place is { } spot) ShowPlace(spot.At, Aim.Below, spot.Below);
        }
        finally { Editor.IsReadOnly = locked; injecting = false; }
    }

    private void KeepPast(Note note)
    {
        pasts.RemoveAll(past => past.Path == note.Path || !session.Tabs.Contains(past.Path));
        if (!session.Tabs.Contains(note.Path) || TakePast(note.Path, note.Version, note.Text) is not { } taken) return;
        pasts.Add(taken);
        while (pasts.Sum(past => (long)past.Size) > MostPast) pasts.RemoveAt(0);
    }

    // A file that changed in the meantime has another version. Its steps would not fit.
    private bool ReturnPast(Note note)
    {
        int index = pasts.FindIndex(past => past.Path == note.Path);
        if (index < 0) return false;
        var past = pasts[index];
        pasts.RemoveAt(index);
        return past.Version == note.Version && BringPast(past, note.Text);
    }
}
