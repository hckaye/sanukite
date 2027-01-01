using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.UI.ViewManagement;

namespace Sanukite.Desktop;

// The line with the caret in live preview. It shows its marks and keeps its look otherwise. The
// text control draws one plain text, so the letters that look different cover theirs, each piece in
// the width that its source has. The caret shows between two of them. What is selected and what an
// input method writes stays as the text control draws it.
public sealed partial class Workspace
{
    // The lines with the caret or the selection, and their styles as they stand in the text now.
    private (int Start, int End) liveActive;
    private string liveText = "";
    private Span[] liveSpans = [];
    private Link[] liveLinks = [];
    private Formula[] liveMath = [];
    private int liveLength;
    // What an input method writes now.
    private (int Start, int End)? composed;
    private readonly List<(FrameworkElement View, double Top)> activeViews = [];

    private int StoryLength => Editor.TextDocument.GetRange(0, TextConstants.MaxUnitCount).EndPosition;
    private string Words(int start, int end)
    {
        Editor.TextDocument.GetRange(start, end).GetText(TextGetOptions.None, out string text);
        return text.Replace('\r', '\n');
    }
    private LiveSheet LivePage(UIElement? area = null)
    {
        var (view, padding) = (Scroller(Editor), Editor.Padding);
        return new(Editor.TransformToVisual(area ?? InlineStyles).TransformPoint(new(padding.Left, padding.Top)),
            view?.VerticalOffset ?? 0, view?.HorizontalOffset ?? 0,
            Editor.ActualWidth - padding.Left - padding.Right, Editor.ActualHeight - padding.Top - padding.Bottom);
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
        liveMath = [];
    }

    // Shows the lines of the caret. The parse has to belong to the text.
    private void ShowActive((int start, int end) active, Parsed doc)
    {
        bool same = active == liveActive;
        // A selection of many pages is drawn as its source.
        if (active.end - active.start > 8000) { ForgetActive(); (liveActive, liveLength) = (active, StoryLength); return; }
        (liveActive, liveText, liveLength) = (active, Words(active.start, active.end), StoryLength);
        liveSpans = [.. doc.Layout.Where(s => s.Start <= active.end && s.End >= active.start && (Shown(s) || IsCallout(s)) && s.Kind is not ("properties" or "property"))];
        liveLinks = [.. doc.Links.Where(l => l.Start < active.end && l.End > active.start)];
        liveMath = [.. doc.Math.Where(m => !m.Alone && m.Start >= active.start && m.End <= active.end)];
        // The line that the caret leaves keeps its look until all are drawn again.
        DrawActive(clear: same || activeViews.Count + (ActiveStyles?.Children.Count ?? 0) > 200);
    }

    private void DrawActive(bool clear = true)
    {
        if (clear) ClearActive();
        if (liveSpans.Length == 0 && liveMath.Length == 0 || Editor.ActualWidth < 40 || Editor.Visibility != Visibility.Visible) return;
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
            var callouts = spans.Where(IsCallout).ToList();
            // Of code only the colours, in the font of the source.
            bool code = spans.Any(s => s.Kind == "block");
            var styles = spans.Where(s => code ? s.Kind.StartsWith("code-") : !IsCallout(s)).ToList();
            Formula[] math = code ? [] : [.. liveMath.Where(m => m.Start >= start && m.End <= end)];
            if (styles.Count == 0 && math.Length == 0) continue;
            if (Letter(end - 1).Bottom < page.Scroll) continue;
            if (Letter(start).Y > page.Scroll + Editor.ActualHeight) break;
            int Begin(Span span) => span.Kind == "task" ? liveActive.Start + MarkerStart(liveText, span.Start - liveActive.Start) : span.Start;
            var cuts = new SortedSet<int> { start, end };
            foreach (var span in styles)
            {
                cuts.Add(Math.Clamp(Begin(span), start, end));
                cuts.Add(Math.Clamp(span.End, start, end));
            }
            var ground = Grounds(spans)[^1].Ground;
            // The ground goes over the signs around the words too, which can be seen here.
            string? PenOf(Span span) => span.Kind == "mark" ? MarkPen : span.Kind == "code" && !code ? CodePen : null;
            foreach (var mark in styles)
                if (PenOf(mark) is { } pen)
                    foreach (var row in Rows(Math.Max(mark.Start, start), Math.Min(mark.End, end)))
                        if (row.Place.Width > 0 && --room > 0) PutActive(ActiveStyles, MarkGround(Under(row.Place, pen), pen), Under(row.Place, pen), page);
            string[] Pens(int first, int last) => [.. styles.Where(s => s.Start <= first && s.End >= last).Select(PenOf).OfType<string>().Distinct()];
            int at = start;
            foreach (int next in cuts.Skip(1))
            {
                var open = styles.Where(s => Begin(s) <= at && s.End >= next).ToList();
                if (open.Count > 0 && --room > 0) DrawPiece(at, next, [.. open, .. callouts], page, ground, Pens(at, next),
                    open.Any(s => s.Kind is "task" or "bullet" && Begin(s) <= to && s.End >= from) || at <= to && next >= from);
                at = next;
            }
            foreach (var formula in math)
                if ((formula.Start > to || formula.End < from) && --room > 0) CoverFormula(formula, page, Pens(formula.Start, formula.End).Contains(MarkPen) ? Marked(ground) : ground);
        }
    }

    private void PutActive(Canvas area, FrameworkElement view, Rect place, LiveSheet page)
    {
        Canvas.SetLeft(view, page.Origin.X + place.X - page.Aside);
        Canvas.SetTop(view, page.Origin.Y + place.Y - page.Scroll);
        area.Children.Add(view);
        activeViews.Add((view, place.Y));
    }

    // A formula stands over its source until the caret touches it. The words after it stay where
    // their source is.
    private void CoverFormula(Formula formula, LiveSheet page, Brush ground)
    {
        if (Rows(formula.Start, formula.End) is not [{ Place.Width: > 0 } row]) return;
        if (FittingFormula(formula, row.Place.Width, page) is not var (drawn, scale, above)) return;
        var picture = FormulaImage(drawn, scale);
        (picture.HorizontalAlignment, picture.VerticalAlignment) = (HorizontalAlignment.Left, VerticalAlignment.Top);
        picture.Margin = new(0, above - (drawn.Height - drawn.Depth) * scale, 0, 0);
        AutomationProperties.SetAccessibilityView(picture, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        var box = new Grid { Width = row.Place.Width, Height = row.Place.Height, Background = ground, IsHitTestVisible = false };
        box.Children.Add(picture);
        PutActive(InlineStyles, box, row.Place, page);
    }

    private void DrawPiece(int start, int end, List<Span> open, LiveSheet page, Brush ground, string[] pens, bool touched)
    {
        string text = liveText[(start - liveActive.Start)..(end - liveActive.Start)];
        void Put(Canvas area, FrameworkElement view, Rect place) => PutActive(area, view, place, page);
        Border Over(Rect place, FrameworkElement view) => new()
        {
            Width = place.Width, Height = place.Height, Background = ground, IsHitTestVisible = false, Child = view
        };
        if (open.FirstOrDefault(s => s.Kind == "task") is { } task)
        {
            if (touched || Rows(start, end).FirstOrDefault() is not { Place.Width: > 0 } row) return;
            var box = new Grid { Width = row.Place.Width, Height = row.Place.Height, Background = ground };
            box.Children.Add(Fitted(TaskMark(text), start, row.Place, 0));
            long tick = serial;
            box.Children.Add(TaskHit(() => tick == serial ? task.Start : -1, row.Place.Height));
            Put(InlineStyles, box, row.Place);
            return;
        }
        if (open.Any(s => s.Kind == "bullet"))
        {
            if (!touched && Rows(start, end) is [{ Place.Width: > 0 } mark])
                Put(InlineStyles, Over(mark.Place, Fitted(new Run { Text = "•" }, start, mark.Place, 0)), mark.Place);
            return;
        }
        // The number of a footnote has the size of its source here.
        var look = Look.Of(open) with { Muted = open.Any(s => s.Kind == "comment"), Small = false };
        bool link = open.Any(s => s.Kind == "link");
        if (link || open.Any(s => s.Kind == "tag")) look = look with { Accent = true };
        // So has a heading. A larger letter would have no room beside its neighbours.
        if (look.Heading > 0) look = look with { Heading = 0, Bold = true };
        // What a search found is marked below the letters, so nothing may cover it.
        if (look == default || Found(start, end)) return;
        Run Words(string part, Look style) => LiveRun(new(start, part, style, link, false), liveLinks);
        var caret = Editor.TextDocument.Selection;
        int place = caret.StartPosition == caret.EndPosition ? caret.StartPosition : -1;
        var (from, to) = !composing ? (caret.StartPosition, caret.EndPosition) : composed ?? (start, end);
        Cover(start, Math.Clamp(from, start, end));
        Cover(Math.Clamp(to, start, end), end);

        void Cover(int first, int last)
        {
            foreach (var row in Rows(first, last))
            {
                string part = text[(row.Start - start)..(row.End - start)];
                FrameworkElement words = Fitted(Words(part, look), row.Start, row.Place, part.Length);
                if (pens.Length > 0)
                {
                    var box = new Grid();
                    foreach (string pen in pens)
                    {
                        var under = Under(row.Place, pen);
                        box.Children.Add(new Border { Background = Themed(pen), Margin = new(0, under.Y - row.Place.Y, 0, row.Place.Bottom - under.Bottom) });
                    }
                    box.Children.Add(words);
                    words = box;
                }
                var over = Over(row.Place, words);
                // The caret blinks at the edge of the two pieces beside it.
                double left = row.Start == place ? new UISettings().CaretWidth + 1 : 0, right = row.End == place ? 1 : 0;
                if (left + right > 0) over.Clip = new() { Rect = new(left, 0, Math.Max(0, row.Place.Width - left - right), row.Place.Height) };
                Put(InlineStyles, over, row.Place);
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
        // A space at the end has no width when it is measured, unless it may not break the line.
        if (run.Text.EndsWith(' ')) run.Text = run.Text.TrimEnd(' ').PadRight(run.Text.Length, '\u00A0');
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

    // Both kinds of text put the room of a line to other sides of its letters. Returns how far the
    // letters move down to stand where the source has them.
    private double Settle(RichTextBlock view, int start, double top)
    {
        Editor.TextDocument.GetRange(start, start).GetPoint(HorizontalCharacterAlignment.Left, VerticalCharacterAlignment.Baseline, OnPage, out var letters);
        return Lower(view, letters.Y - top);
    }
    // Puts the feet of the letters in the first row this far below its top.
    private static double Lower(RichTextBlock view, double feet)
    {
        double shift = feet - view.BaselineOffset;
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
            catch (COMException) { ClearLive(); }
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
            var (from, count) = line.Seen;
            if (written || !line.Text.AsSpan(from, count).SequenceEqual(Words(line.Start + from, line.Start + from + count)))
            {
                InlineStyles.Children.Remove(box);
                continue;
            }
            Editor.TextDocument.GetRange(line.Start, line.Start + 1).GetRect(OnPage, out var place, out _);
            line.Top = place.Y;
            Canvas.SetTop(box, page.Origin.Y + line.Top - page.Scroll);
        }
        MoveFrames(liveActive.Start, last, change, page);
        if (active.start == liveActive.Start && !liveText.Contains('\n') && active.end - active.start <= 8000)
        {
            string now = Words(active.start, active.end);
            liveSpans = MoveSpans(liveSpans, active.start, liveText, now);
            var (start, end, next) = ChangedRange(liveText, now);
            liveLinks = [.. liveLinks.Select(l => l with { Start = MoveStart(l.Start), End = MoveStart(l.End) })];
            liveMath = [.. liveMath.Select(m => m with { Start = MoveStart(m.Start), End = MoveStart(m.End) }).Where(m => m.End > m.Start)];
            liveText = now;
            int MoveStart(int at) => at - active.start is int inside && inside < end ? Math.Min(at, active.start + start) : at + next - end;
        }
        else (liveText, liveSpans, liveLinks, liveMath) = ("", [], [], []);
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
            if (at >= before.Length && (span.Kind is "quote" or "block" || span.Kind.StartsWith("heading") || span.Kind.StartsWith("callout-"))) return span.End + after.Length - before.Length;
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
        foreach (var frame in liveFrames) Canvas.SetTop(frame.View, page.Origin.Y + frame.Top - page.Scroll);
        foreach (var arrow in liveArrows) Canvas.SetTop(arrow.View, page.Origin.Y + arrow.Top - page.Scroll);
        foreach (var (view, top) in activeViews) Canvas.SetTop(view, page.Origin.Y + top - page.Scroll);
    }
}
