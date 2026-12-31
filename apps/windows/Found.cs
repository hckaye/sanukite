using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace Sanukite.Desktop;

// Marks what the search in the note found: every hit that can be seen, and the one in turn with a
// border and a stronger ground. The marks lie behind the letters of both views, so the text, its
// selection and its history know nothing of them.
public sealed partial class Workspace
{
    // All hits in the order of the text, and the version of the text that they belong to.
    private readonly List<(int At, int Length)> hits = [];
    private long hitsAt = -1;
    private const int MostMarks = 300;

    // The first hit that ends behind this place.
    private int HitAfter(int at)
    {
        int left = 0, right = hits.Count;
        while (left < right)
        {
            int middle = left + (right - left) / 2;
            if (hits[middle].At + hits[middle].Length <= at) left = middle + 1;
            else right = middle;
        }
        return left;
    }
    private bool Found(int start, int end)
    {
        if (hits.Count == 0 || hitsAt != serial || !Finding) return false;
        int index = HitAfter(start);
        return index < hits.Count && hits[index].At < end;
    }

    // Whether a part of the source stands on the page that is read. What a closed callout hides does,
    // since the search opens it.
    private bool CanBeRead(int from, int to)
    {
        if (previewCells.Any(cells => cells.Table.Start < to && cells.Table.End > from) ||
            previewFolds.Any(fold => fold.Start < to && fold.End > from && IsClosed(fold, reading: true))) return true;
        int left = 0, right = previewMarks.Count;
        while (left < right)
        {
            int middle = left + (right - left) / 2;
            if (previewMarks[middle].Source < to) left = middle + 1;
            else right = middle;
        }
        for (int i = left - 1; i >= 0; --i)
        {
            var mark = previewMarks[i];
            if (mark.Length == 0 && mark.Source >= from) continue;
            return mark.Length > 0 && mark.Source + mark.Length > from;
        }
        return false;
    }

    private bool marksFound;
    // Once for all that the page still has to do.
    private void MarkFoundSoon()
    {
        if (marksFound || hits.Count == 0 && foundViews.Count == 0) return;
        marksFound = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
        {
            marksFound = false;
            MarkFound();
        });
    }

    private readonly List<(Panel Area, UIElement View)> foundViews = [];
    private readonly TranslateTransform foundShift = new();
    private double foundScroll;
    private void MarkFound()
    {
        foreach (var (area, view) in foundViews) area.Children.Remove(view);
        foundViews.Clear();
        if (closed || !Finding || composing || sheetVisible || hits.Count == 0 || hitsAt != serial) return;
        try
        {
            if (prefs.Mode != "read") MarkInText();
            if (prefs.Mode is "read" or "split") MarkOnPage();
        }
        catch (COMException) { }
    }

    private Border FoundMark(Rect place, bool now)
    {
        var mark = MarkGround(new(place.X - 1, place.Y, place.Width + 2, place.Height));
        if (!now) return mark;
        mark.Background = Themed("FoundBrush");
        mark.BorderBrush = Themed("WarningBrush");
        mark.BorderThickness = new(1.5);
        return mark;
    }
    private void PutMark(Panel area, UIElement view, int? at = null)
    {
        if (at is { } index) area.Children.Insert(index, view);
        else area.Children.Add(view);
        foundViews.Add((area, view));
    }

    private void MarkInText()
    {
        if (Editor.Visibility != Visibility.Visible || Editor.ActualWidth < 40 || Editor.ActualHeight < 20) return;
        if (FoundMarks == null)
        {
            FindName(nameof(FoundMarks));
            FoundMarks!.RenderTransform = foundShift;
        }
        var page = LivePage(FoundMarks);
        if (page.Width <= 0 || page.Height <= 0) return;
        FoundMarks.Clip = new() { Rect = new(page.Origin.X - Editor.Padding.Left, page.Origin.Y - Editor.Padding.Top, Editor.ActualWidth, Editor.ActualHeight) };
        (foundScroll, foundShift.Y) = (page.Scroll, 0);
        var doc = Editor.TextDocument;
        var selection = doc.Selection;
        int first = doc.GetRangeFromPoint(new(0, page.Scroll), PointOptions.ClientCoordinates).StartPosition;
        int last = doc.GetRangeFromPoint(new(page.Width, page.Scroll + page.Height), PointOptions.ClientCoordinates).EndPosition;
        // The lines that live preview draws cover their source, so the marks go into them.
        (Grid Box, DrawnWords Line)[] drawn = prefs.Mode != "live" || InlineStyles == null ? [] : [.. InlineStyles.Children.OfType<Grid>()
            .Where(box => box is { Tag: DrawnWords, Opacity: > 0 }).Select(box => (box, (DrawnWords)box.Tag)).OrderBy(line => line.Item2.Start)];
        if (drawn.Length > 0) InlineStyles!.UpdateLayout();
        int room = MostMarks;
        for (int i = HitAfter(first - 1); i < hits.Count && hits[i].At <= last && room > 0; ++i)
        {
            var (at, length) = hits[i];
            if (length == 0) continue;
            bool now = at == selection.StartPosition && at + length == selection.EndPosition;
            if (drawn.FirstOrDefault(line => line.Line.Start < at + length && line.Line.End > at) is { Box: { } box } inside)
            {
                foreach (var row in RowsOn(inside.Line, at, at + length, box))
                {
                    // Behind the words and in front of the ground.
                    var view = new Canvas { IsHitTestVisible = false };
                    view.Children.Add(FoundMark(row, now));
                    PutMark(box, view, WordsAt(box, inside.Line));
                    --room;
                }
                continue;
            }
            foreach (var (_, _, place) in Rows(at, at + length))
            {
                if (place.Width <= 0) continue;
                PutMark(FoundMarks, FoundMark(new(page.Origin.X + place.X - page.Aside, page.Origin.Y + place.Y - page.Scroll, place.Width, place.Height), now));
                --room;
            }
        }
    }
    private static int WordsAt(Grid box, DrawnWords line)
    {
        for (int i = 0; i < box.Children.Count; ++i)
            if (box.Children[i] is Border { Child: RichTextBlock words } && words == line.View) return i;
        return box.Children.Count;
    }
    // The rows that a part of the source takes in a drawn line. None when only its signs are in it.
    private static List<Rect> RowsOn(DrawnWords line, int from, int to, Grid box)
    {
        TextPointer? first = null, last = null;
        foreach (var (item, start, length) in line.Parts)
        {
            int begin = line.Start + start;
            if (length == 0 || begin >= to || begin + length <= from || item is Run { Text.Length: 0 }) continue;
            if (item is Run run)
            {
                first ??= run.ContentStart.GetPositionAtOffset(Math.Clamp(from - begin, 0, run.Text.Length), LogicalDirection.Forward);
                last = run.ContentStart.GetPositionAtOffset(Math.Clamp(to - begin, 0, run.Text.Length), LogicalDirection.Forward);
            }
            else (first, last) = (first ?? item.ElementStart, item.ElementEnd);
        }
        if (first == null || last == null || line.View.XamlRoot == null) return [];
        var way = line.View.TransformToVisual(box);
        return [.. RowsOf(first, last).Select(way.TransformBounds)];
    }

    private void MarkOnPage()
    {
        if (PageView(true) is not { } view || previewState.Serial != serial || previewNote != current?.Path || TopOf(true, view) is not { } top) return;
        double left = Preview.TransformToVisual(ReadMarks).TransformPoint(default).X, below = view.VerticalOffset + view.ViewportHeight;
        int last = Preview.GetPositionFromPoint(new(Preview.ActualWidth, below)) is { } edge ? SourceOf(edge) : previewText.Length;
        if (previewCells.FirstOrDefault(cells => cells.Table.Start <= last && last < cells.Table.End) is { Table: { } end }) last = end.End;
        var selection = Editor.TextDocument.Selection;
        int room = MostMarks;
        // A line above the first whole one can still be seen in part.
        for (int i = HitAfter(top.At - 200); i < hits.Count && hits[i].At <= last && room > 0; ++i)
        {
            var (at, length) = hits[i];
            if (length == 0) continue;
            bool now = at == selection.StartPosition && at + length == selection.EndPosition;
            if (previewCells.FirstOrDefault(cells => cells.Table.Start <= at && at < cells.Table.End) is { Table: { } table } found)
            {
                // Of a table the whole cell is marked.
                if (CellBox(table, found.Grid, at) is not { ActualWidth: > 0 } cell) continue;
                PutMark(ReadMarks, FoundMark(cell.TransformToVisual(ReadMarks).TransformBounds(new(1, 1, cell.ActualWidth - 3, cell.ActualHeight - 2)), now));
                --room;
                continue;
            }
            if (ReaderAt(at) is not { } start || ReaderAt(at + length) is not { } stop) continue;
            foreach (var row in RowsOf(start, stop))
            {
                PutMark(ReadMarks, FoundMark(new(row.X + left, row.Y, row.Width, row.Height), now));
                --room;
            }
        }
    }
    // The tables of the page that is read, with their places in the note.
    private readonly List<(Table Table, Grid Grid)> previewCells = [];
    private static FrameworkElement? CellBox(Table table, Grid grid, int at)
    {
        for (int y = 0; y < table.Rows.Length; ++y)
            for (int x = 0; x < table.Rows[y].Length; ++x)
                if (table.Rows[y][x].Start <= at && at < table.Rows[y][x].End)
                    return grid.Children.OfType<Border>().FirstOrDefault(box => Grid.GetRow(box) == y && Grid.GetColumn(box) == x);
        return null;
    }
}
