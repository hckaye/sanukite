using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace Sanukite.Desktop;

// Callouts that fold. The arrow at the end of a title shows and hides the lines below it. That is
// kept while the note is open and never written. In live preview the lines keep their height, since
// the text control draws them, and only their words go.
public sealed partial class Workspace
{
    // Title is where the line of the title begins, Start and End are the lines below it with the break
    // of the last one, and Last is the last place of the caret that is still inside. The key finds the
    // callout again after a change of the text: its title, and how many above it have the same one.
    private sealed record Folding(int Title, int Start, int End, int Last, bool Closed, (string Title, int Number) Key)
    {
        public bool Touches(int from, int to) => Title <= to && Last >= from;
    }

    private Folding[] folds = [];
    // What the person chose, where that is not what the note says.
    private readonly Dictionary<(string Title, int Number), bool> foldChoices = [];

    private static Folding[] FoldsOf(string text, Parsed doc)
    {
        var numbers = new Dictionary<string, int>();
        return [.. doc.Folds.Where(fold => fold.Start > 0 && fold.End > fold.Start).Select(fold =>
        {
            int title = LineStart(text, fold.Start - 1);
            string words = text[title..(fold.Start - 1)].Trim();
            int number = numbers[words] = numbers.GetValueOrDefault(words) + 1;
            return new Folding(title, fold.Start, fold.End, text[fold.End - 1] == '\n' ? fold.End - 1 : fold.End, fold.Closed, (words, number));
        })];
    }

    private bool IsClosed(Folding fold, bool reading)
    {
        if (!foldChoices.GetValueOrDefault(fold.Key, fold.Closed)) return false;
        if (reading) return true;
        // Words that are not seen are not found, so all of them show in the editor while someone searches.
        var selection = Editor.TextDocument.Selection;
        return !Finding && !fold.Touches(selection.StartPosition, selection.EndPosition);
    }
    // The callouts that live preview shows closed now.
    private Folding[] liveClosed = [];
    // The closed one whose lines hold this place, the outermost.
    private Folding? ClosedAt(int at) => liveClosed.FirstOrDefault(fold => fold.Start <= at && at < fold.End);

    private void TurnFold(Folding fold, bool reading)
    {
        if (!ready || composing || navigating) return;
        bool closed = IsClosed(fold, reading);
        if (!reading && !closed)
        {
            // Whoever folds what the caret is in goes on below it.
            var selection = Editor.TextDocument.Selection;
            if (fold.Touches(selection.StartPosition, selection.EndPosition))
            {
                int place = fold.Last < fold.End ? fold.End : fold.Title - 1;
                if (place < 0) return;
                selection.SetRange(place, place);
            }
        }
        foldChoices[fold.Key] = !closed;
        Announce(reading ? Preview : Editor, FoldName(fold, !closed));
        ShowFolds(reading, fold.Title);
    }

    // Draws the page again, and the line of the title stays where it is.
    private void ShowFolds(bool reading, int title)
    {
        if (PageView(reading) is { } view && LineOn(reading, view, title) is { } line)
            Keep(reading, new(title, Aim.Below, Math.Max(0, line.Below)));
        previewState = default;
        Schedule(syntax, 1);
    }

    // Opens what hides a place that someone wants to see. In live preview the caret does so.
    private void Unfold(int place)
    {
        if (prefs.Mode is not ("read" or "split")) return;
        bool changed = false;
        foreach (var fold in folds)
            if (fold.Start <= place && place < fold.End && IsClosed(fold, reading: true))
            {
                foldChoices[fold.Key] = false;
                changed = true;
            }
        if (!changed) return;
        previewState = default;
        Schedule(syntax, 1);
    }
    // A place that was asked for before the parse of its text.
    private (int Place, long Serial)? unfolding;
    private void UnfoldSoon(int place)
    {
        if (parsedAt == serial) Unfold(place);
        else unfolding = (place, serial);
    }

    private static string FoldName(Folding fold, bool closed)
    {
        // The title without the sign of its kind, or else the kind.
        string line = fold.Key.Title.TrimStart('>', ' ');
        int end = line.IndexOf(']');
        string name = end < 0 ? line : line[(end + 1)..].TrimStart('-', '+').Trim();
        if (name.Length == 0 && end > 2) name = Capital(line[2..end]);
        return Tr(closed ? "{0}, collapsed" : "{0}, expanded", name);
    }
    private static string Capital(string word) => word.Length == 0 ? word : char.ToUpperInvariant(word[0]) + word[1..];

    // The arrow that has to get the keyboard back after the page was drawn again.
    private (string Title, int Number)? foldKeys;
    private Button FoldArrow(Folding fold, bool closed, bool reading)
    {
        double side = Math.Clamp(Editor.FontSize * 1.5, 24, 32);
        var arrow = new Button
        {
            Content = new FontIcon { Glyph = closed ? "\uE76C" : "\uE70D", FontSize = 11, Foreground = Themed("MutedBrush") },
            Style = (Style)Shell.Resources["Tool"], Padding = new(0), MinWidth = 0, MinHeight = 0, Width = 32, Height = side
        };
        AutomationProperties.SetName(arrow, FoldName(fold, closed));
        // A click leaves the keyboard where it is. In the editor it always stays in the text: Ctrl+Enter
        // in the line of the title folds there.
        arrow.AllowFocusOnInteraction = false;
        arrow.IsTabStop = reading;
        arrow.Click += (_, _) =>
        {
            if (reading ? previewState.Serial != serial : parsedAt != serial) return;
            if (reading && arrow.FocusState != FocusState.Unfocused) foldKeys = fold.Key;
            TurnFold(fold, reading);
        };
        // The title around it takes a tap too, and one of them is enough.
        arrow.Tapped += (_, e) => e.Handled = true;
        if (reading && foldKeys == fold.Key)
        {
            foldKeys = null;
            arrow.Loaded += (_, _) => arrow.Focus(FocusState.Keyboard);
        }
        return arrow;
    }

    // The callouts of the page that is read, for a tap on a title.
    private Folding[] previewFolds = [];
    private void TapTitle(Windows.Foundation.Point point)
    {
        if (previewFolds.Length == 0 || previewState.Serial != serial || Preview.SelectedText.Length > 0 ||
            Preview.GetPositionFromPoint(point) is not { } place) return;
        var line = place.GetCharacterRect(LogicalDirection.Forward);
        if (point.Y < line.Top - 4 || point.Y > line.Bottom + 4) return;
        int at = SourceOf(place), offset = place.Offset;
        if (previewFolds.FirstOrDefault(fold => fold.Title <= at && at < fold.Start) is not { } found) return;
        // A link in the title leads where it leads.
        if (MarkBefore(mark => PlaceOf(mark).Offset <= offset) is { } piece && piece.Inline < piece.Line.Inlines.Count &&
            piece.Line.Inlines[piece.Inline] is Hyperlink) return;
        TurnFold(found, reading: true);
    }

    // The arrows of live preview, at the right end of the titles that can be seen.
    private sealed class LiveArrow(Button view, int title)
    {
        public readonly Button View = view;
        public int Title = title;
        public double Top;
    }
    private readonly List<LiveArrow> liveArrows = [];
    private void ClearArrows()
    {
        foreach (var arrow in liveArrows) InlineStyles.Children.Remove(arrow.View);
        liveArrows.Clear();
    }
    private void DrawArrows(int first, int last, LiveSheet page)
    {
        foreach (var fold in folds)
        {
            if (fold.Title >= last || fold.Start <= first || ClosedAt(fold.Title) != null) continue;
            var arrow = new LiveArrow(FoldArrow(fold, liveClosed.Contains(fold), reading: false), fold.Title);
            Canvas.SetLeft(arrow.View, page.Origin.X + page.Width - arrow.View.Width);
            InlineStyles.Children.Add(arrow.View);
            liveArrows.Add(arrow);
            PlaceArrow(arrow, page);
        }
    }
    private void PlaceArrow(LiveArrow arrow, LiveSheet page)
    {
        var line = Letter(arrow.Title);
        arrow.Top = line.Y + (line.Height - arrow.View.Height) / 2;
        Canvas.SetTop(arrow.View, page.Origin.Y + arrow.Top - page.Scroll);
    }

    // The lines of a closed callout, under the ground of what is around it.
    private sealed class DrawnFold(int start, string text, double top) : DrawnLine(start, text, top)
    {
        // Nobody writes in there without opening it.
        public override (int Start, int Length) Seen => (0, Math.Min(Text.Length, 200));
    }
    private bool CoverFold(string text, Parsed near, Folding fold, int visible, LiveSheet page)
    {
        if (fold.Last <= fold.Start) return false;
        var first = Letter(fold.Start);
        double tall = Letter(fold.Last - 1).Bottom - first.Y;
        if (first.Height <= 0 || tall < first.Height - 1) return false;
        var box = new Grid { Width = Across(text, Math.Max(fold.Start, visible), fold.Last, page), Height = tall };
        AddGround(box, near.Layout.Where(s => IsCallout(s) && LineStart(text, s.Start) < fold.Title && s.End >= fold.Last));
        PutLine(box, new DrawnFold(fold.Start, text[fold.Start..fold.Last], first.Y), page);
        return true;
    }
}
