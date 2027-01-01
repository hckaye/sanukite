using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace Sanukite.Desktop;

// Words that are marked as with a pen, and code between words. A run of text has no ground of its own,
// so small areas with round corners stand behind the letters.
public sealed partial class Workspace
{
    private const string MarkPen = "MarkBrush", CodePen = "InlineCodeBrush";
    // The colour that words with this look have behind them.
    private static string? Pen(Look look) => look.Mark ? MarkPen : look.Ground ? CodePen : null;
    // The place of the ground for letters in a row. That of code goes a little beyond its letters, and
    // does not touch the one in the next row.
    private Rect Under(Rect row, string pen)
    {
        if (pen != CodePen) return row;
        double high = Math.Min(row.Height - 2, Editor.FontSize * 1.45);
        return new(row.X - 2, row.Y + (row.Height - high) / 2, row.Width + 4, high);
    }
    private Border MarkGround(Rect place, string pen = MarkPen)
    {
        var ground = new Border
        {
            Width = place.Width, Height = place.Height, CornerRadius = new(pen == CodePen ? 4 : 3), Background = Themed(pen), IsHitTestVisible = false
        };
        Canvas.SetLeft(ground, place.X);
        Canvas.SetTop(ground, place.Y);
        return ground;
    }
    // The ground of marked words where something covers their source, so it is not clear.
    private Brush Marked(Brush ground) => Themed(MarkPen) is SolidColorBrush { Color: var color } tone
        ? Mixed(ground, tone, color.A / 255d * tone.Opacity) : ground;

    // The text of a link begins one step inside it.
    private static TextElement Inner(Inline item) => item is Hyperlink { Inlines: [var words, ..] } ? words : item;

    // The rows that these pieces take. A picture among them has no letters, so its own ends count.
    private static List<Rect> RowsOf(Inline first, Inline last) => RowsOf(
        first is InlineUIContainer ? first.ElementStart : Inner(first).ContentStart,
        last is InlineUIContainer ? last.ElementEnd : Inner(last).ContentEnd);

    // The rows of the page that the text between two places takes.
    private static List<Rect> RowsOf(TextPointer from, TextPointer to)
    {
        var rows = new List<Rect>();
        int at = 0, end = to.Offset - from.Offset;
        TextPointer Place(int offset) => from.GetPositionAtOffset(offset, LogicalDirection.Forward) ?? to;
        while (at < end && rows.Count < 200)
        {
            var first = Place(at).GetCharacterRect(LogicalDirection.Forward);
            int low = at + 1, high = end;
            while (low < high)
            {
                int middle = low + (high - low + 1) / 2;
                if (Place(middle - 1).GetCharacterRect(LogicalDirection.Forward).Top > first.Top + first.Height / 2) high = middle - 1;
                else low = middle;
            }
            double right = Place(low).GetCharacterRect(LogicalDirection.Backward).Right;
            if (right > first.X && first.Height > 0) rows.Add(new(first.X, first.Y, right - first.X, first.Height));
            at = low;
        }
        return rows;
    }

    // An area that lies behind a text and has the grounds of its marked words, once the layout has
    // given them their places. Draw puts them where the words are now.
    private (Canvas Area, Action Draw) MarkArea(FrameworkElement words, List<(Inline First, Inline Last, string Pen)> marks)
    {
        var area = new Canvas { IsHitTestVisible = false };
        void Draw()
        {
            area.Children.Clear();
            if (words.XamlRoot == null || words.ActualWidth <= 0) return;
            var way = words.TransformToVisual(area);
            double feet = words switch { RichTextBlock rich => rich.BaselineOffset, TextBlock line => line.BaselineOffset, _ => 0 };
            foreach (var (first, last, pen) in marks)
                foreach (var row in RowsOf(first, last))
                {
                    var under = Under(way.TransformBounds(row), pen);
                    // The letters do not stand in the middle of a high row.
                    if (pen == CodePen && feet > 0) under.Y += feet - Inner(first).FontSize * 0.36 - row.Height / 2;
                    area.Children.Add(MarkGround(under, pen));
                }
        }
        words.SizeChanged += (_, _) => Draw();
        return (area, Draw);
    }
}
