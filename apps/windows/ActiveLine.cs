using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace Sanukite.Desktop;

// The line with the caret in live preview. It shows its marks and keeps its look otherwise. The
// text control draws one plain text and its caret, so bold letters and lines stand below that text,
// and what has another colour covers its source as long as the caret does not touch it.
public sealed partial class Workspace
{
    // The lines with the caret or the selection, and their styles as they stand in the text now.
    private (int Start, int End) liveActive;
    private string liveText = "";
    private Span[] liveSpans = [];
    private Link[] liveLinks = [];
    private int liveLength;
    private readonly List<(FrameworkElement View, double Top)> activeViews = [];

    private int StoryLength => Editor.TextDocument.GetRange(0, TextConstants.MaxUnitCount).EndPosition;
    private string Words(int start, int end)
    {
        Editor.TextDocument.GetRange(start, end).GetText(TextGetOptions.None, out string text);
        return text.Replace('\r', '\n');
    }
    private (Point Origin, double Scroll, double Aside) LivePage()
    {
        var view = Scroller(Editor);
        return (Editor.TransformToVisual(InlineStyles).TransformPoint(new(Editor.Padding.Left, Editor.Padding.Top)),
            view?.VerticalOffset ?? 0, view?.HorizontalOffset ?? 0);
    }

    private void ClearActive()
    {
        foreach (var (view, _) in activeViews) InlineStyles.Children.Remove(view);
        activeViews.Clear();
        ActiveStyles?.Children.Clear();
    }
    private void ForgetActive()
    {
        ClearActive();
        liveText = "";
        liveSpans = [];
        liveLinks = [];
    }

    // Shows the lines of the caret. The parse has to belong to the text.
    private void ShowActive((int start, int end) active, Parsed doc)
    {
        bool same = active == liveActive;
        // A selection of many pages is drawn as its source.
        if (active.end - active.start > 8000) { ForgetActive(); (liveActive, liveLength) = (active, StoryLength); return; }
        (liveActive, liveText, liveLength) = (active, Words(active.start, active.end), StoryLength);
        liveSpans = [.. doc.Layout.Where(s => s.Start <= active.end && s.End >= active.start && (Parsed.Inline(s) || s.Kind == "block"))];
        liveLinks = [.. doc.Links.Where(l => l.Start < active.end && l.End > active.start)];
        // The line that the caret leaves keeps its look until all are drawn again.
        DrawActive(clear: same || activeViews.Count + (ActiveStyles?.Children.Count ?? 0) > 200);
    }

    private void DrawActive(bool clear = true)
    {
        if (clear) ClearActive();
        if (liveSpans.Length == 0 || Editor.ActualWidth < 40 || Editor.Visibility != Visibility.Visible) return;
        if (ActiveStyles == null) FindName(nameof(ActiveStyles));
        var selection = Editor.TextDocument.Selection;
        int from = selection.StartPosition, to = selection.EndPosition, room = 200;
        var page = LivePage();
        ActiveStyles!.Clip = new() { Rect = new(page.Origin.X - Editor.Padding.Left, page.Origin.Y - Editor.Padding.Top, Editor.ActualWidth, Editor.ActualHeight) };
        for (int start = liveActive.Start, end; start < liveActive.End && room > 0; start = end + 1)
        {
            end = liveText.IndexOf('\n', start - liveActive.Start) is int stop && stop >= 0 ? liveActive.Start + stop : liveActive.End;
            if (end == start) continue;
            var spans = liveSpans.Where(s => s.Start < end && s.End > start).ToList();
            var styles = spans.Where(Parsed.Inline).ToList();
            if (styles.Count == 0 || styles.Count < spans.Count) continue;
            if (Letter(end - 1).Bottom < page.Scroll) continue;
            if (Letter(start).Y > page.Scroll + Editor.ActualHeight) break;
            int Begin(Span span) => span.Kind == "task" ? liveActive.Start + MarkerStart(liveText, span.Start - liveActive.Start) : span.Start;
            var cuts = new SortedSet<int> { start, end };
            foreach (var span in styles)
            {
                cuts.Add(Math.Clamp(Begin(span), start, end));
                cuts.Add(Math.Clamp(span.End, start, end));
            }
            int at = start;
            foreach (int next in cuts.Skip(1))
            {
                var open = styles.Where(s => Begin(s) <= at && s.End >= next).ToList();
                if (open.Count > 0 && --room > 0) DrawPiece(at, next, open, page, open.Any(s => Begin(s) <= to && s.End >= from && s.Kind is "link" or "tag" or "task")
                    || at <= to && next >= from);
                at = next;
            }
        }
    }

    private void DrawPiece(int start, int end, List<Span> open, (Point Origin, double Scroll, double Aside) page, bool touched)
    {
        string text = liveText[(start - liveActive.Start)..(end - liveActive.Start)];
        void Put(Canvas area, FrameworkElement view, Rect place)
        {
            Canvas.SetLeft(view, page.Origin.X + place.X - page.Aside);
            Canvas.SetTop(view, page.Origin.Y + place.Y - page.Scroll);
            area.Children.Add(view);
            activeViews.Add((view, place.Y));
        }
        if (open.FirstOrDefault(s => s.Kind == "task") is { } task)
        {
            if (touched || Rows(start, end).FirstOrDefault() is not { Place.Width: > 0 } row) return;
            var box = new Grid { Width = row.Place.Width, Height = row.Place.Height, Background = Themed("CanvasBrush") };
            box.Children.Add(Fitted(TaskMark(text), start, row.Place, 0));
            box.Children.Add(TaskHit(task.Start, row.Place.Height));
            Put(InlineStyles, box, row.Place);
            return;
        }
        var look = Look.Of(open) with { Muted = false };
        bool link = open.Any(s => s.Kind == "link");
        if (link || open.Any(s => s.Kind == "tag")) look = look with { Accent = true };
        if (look == default) return;
        Run Words(string part, Look style) => LiveRun(new(start, part, style, link, false), liveLinks);
        if (!touched && (look.Accent || look.Italic || look.Code))
        {
            foreach (var row in Rows(start, end))
            {
                string part = text[(row.Start - start)..(row.End - start)];
                Put(InlineStyles, new Border { Width = row.Place.Width, Height = row.Place.Height, Background = Themed("CanvasBrush"),
                    IsHitTestVisible = false, Child = Fitted(Words(part, look), row.Start, row.Place, part.Length) }, row.Place);
            }
            return;
        }
        // The plain letters stand on these, so only what goes beyond them can be seen.
        if (look is not ({ Bold: true } or { Strike: true } or { Heading: > 0 }) && !link) return;
        var below = look with { Italic = false, Code = false, Accent = link };
        // Bold letters can be wider. Each word begins where its source does.
        for (int at = 0, stop; at < text.Length; at = stop + 1)
        {
            stop = text.IndexOf(' ', at) is int gap && gap >= 0 ? gap : text.Length;
            if (stop == at) continue;
            foreach (var row in Rows(start + at, start + stop))
            {
                string part = text[(row.Start - start)..(row.End - start)];
                Put(ActiveStyles, Fitted(Words(part, below), row.Start, row.Place, part.Length), row.Place);
            }
        }
    }

    private Rect Letter(int at)
    {
        Editor.TextDocument.GetRange(at, at + 1).GetRect(OnPage, out var place, out _);
        return place;
    }
    // The rows of the page that a piece of the text takes.
    private List<(int Start, int End, Rect Place)> Rows(int start, int end)
    {
        var rows = new List<(int, int, Rect)>();
        while (start < end)
        {
            var first = Letter(start);
            int low = start + 1, high = end;
            while (low < high)
            {
                int middle = low + (high - low + 1) / 2;
                if (Letter(middle - 1).Y > first.Y + 1) high = middle - 1;
                else low = middle;
            }
            rows.Add((start, low, new(first.X, first.Y, Math.Max(0, Letter(low - 1).Right - first.X), first.Height)));
            start = low;
        }
        return rows;
    }

    // One row of text that is as wide as its source.
    private RichTextBlock Fitted(Run run, int start, Rect place, int letters)
    {
        var view = new RichTextBlock
        {
            FontFamily = Editor.FontFamily, FontSize = Editor.FontSize, Foreground = Editor.Foreground,
            IsTextSelectionEnabled = false, IsHitTestVisible = false, TextWrapping = TextWrapping.NoWrap
        };
        var line = new Paragraph { LineStackingStrategy = LineStackingStrategy.BlockLineHeight, LineHeight = Math.Max(1, place.Height) };
        line.Inlines.Add(run);
        view.Blocks.Add(line);
        view.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        if (letters > 0 && Math.Abs(place.Width - view.DesiredSize.Width) > 0.3)
        {
            // In thousandths of the size of the text, for each letter.
            view.CharacterSpacing = (int)Math.Round((place.Width - view.DesiredSize.Width) / letters * 1000 / Editor.FontSize);
            view.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        }
        Settle(view, start, place.Y);
        AutomationProperties.SetAccessibilityView(view, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return view;
    }

    // Both kinds of text put the room of a higher line to other sides of its letters. Returns how
    // far the letters move down to stand where the source has them.
    private double Settle(RichTextBlock view, int start, double top)
    {
        if (prefs.LineSpacing == Preferences.DefaultLineSpacing) return 0;
        Editor.TextDocument.GetRange(start, start).GetPoint(HorizontalCharacterAlignment.Left, VerticalCharacterAlignment.Baseline, OnPage, out var letters);
        double shift = letters.Y - top - view.BaselineOffset;
        view.RenderTransform = new TranslateTransform { Y = shift };
        return shift;
    }

    private bool following;
    // The text changed, and its new styles come only once the writing rests. Until then every line
    // that still says the same keeps its look and moves along.
    private void FollowSoon()
    {
        if (following) return;
        following = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.High, () =>
        {
            following = false;
            if (closed || injecting || !ready || prefs.Mode != "live" || InlineStyles == null) return;
            try { FollowEdit(); }
            catch (COMException)
            {
                ForgetActive();
                InlineStyles.Children.Clear();
            }
        });
    }
    private void FollowEdit()
    {
        var active = SelectedLines();
        int length = StoryLength, change = length - liveLength;
        int first = Math.Min(active.start, liveActive.Start), last = liveActive.End;
        var page = LivePage();
        foreach (var box in InlineStyles.Children.OfType<Grid>().Where(box => box.Tag is DrawnLine).ToArray())
        {
            var line = (DrawnLine)box.Tag;
            if (line.Start > last) line.Start += change;
            bool written = line.Start <= active.end && line.End >= active.start || line.End >= first && line.Start <= last;
            if (written || Words(line.Start, line.End) != line.Text) { InlineStyles.Children.Remove(box); continue; }
            Editor.TextDocument.GetRange(line.Start, line.Start + 1).GetRect(OnPage, out var place, out _);
            line.Top = place.Y;
            Canvas.SetTop(box, page.Origin.Y + line.Top - page.Scroll);
        }
        if (active.start == liveActive.Start && !liveText.Contains('\n') && active.end - active.start <= 8000)
        {
            string now = Words(active.start, active.end);
            liveSpans = MoveSpans(liveSpans, active.start, liveText, now);
            var (start, end, next) = ChangedRange(liveText, now);
            liveLinks = [.. liveLinks.Select(l => l with { Start = MoveStart(l.Start), End = MoveStart(l.End) })];
            liveText = now;
            int MoveStart(int at) => at - active.start is int inside && inside < end ? Math.Min(at, active.start + start) : at + next - end;
        }
        else (liveText, liveSpans, liveLinks) = ("", [], []);
        (liveActive, liveLength) = (active, length);
        DrawActive();
    }

    // Styles of one line after its text changed. What is written at the end of bold words is not
    // bold, but a heading and a quote go on to the end of their line.
    private static Span[] MoveSpans(Span[] spans, int line, string before, string after)
    {
        var (start, end, next) = ChangedRange(before, after);
        int Begin(int at) => at - line < start ? at : at - line >= end ? at + next - end : line + next;
        int Finish(Span span)
        {
            int at = span.End - line;
            if (at >= before.Length && (span.Kind == "quote" || span.Kind == "block" || span.Kind.StartsWith("heading"))) return span.End + after.Length - before.Length;
            return at <= start ? span.End : at >= end ? span.End + next - end : line + next;
        }
        return [.. spans.Select(s => s with { Start = Begin(s.Start), End = Finish(s) }).Where(s => s.End > s.Start)];
    }

    // The page moved at once, as when a new line is written at its end.
    private void FollowScroll()
    {
        var page = LivePage();
        foreach (var child in InlineStyles.Children)
            if (child is Grid { Tag: DrawnLine line }) Canvas.SetTop((Grid)child, page.Origin.Y + line.Top - page.Scroll);
        foreach (var (view, top) in activeViews) Canvas.SetTop(view, page.Origin.Y + top - page.Scroll);
    }
}
