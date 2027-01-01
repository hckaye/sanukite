using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;

namespace Sanukite.Desktop;

// Keeps a line where it belongs on the page. Pictures, formulas and another width change the height
// of what stands above it, and that is known only after the layout. So the place of a line is looked
// up again until it stays, instead of being computed once.
public sealed partial class Workspace
{
    private enum Aim
    {
        // A part of the height of the page.
        At,
        // Where it is when it can be seen well, or else a part of the height of the page.
        Show,
        // This far below the edge.
        Below,
        // Wherever the caret is, with a little room around it.
        Caret
    }
    private readonly record struct Hold(int At, Aim Aim, double Value = 0, int Ticks = 0, int Still = 0);

    // One for the editor and one for the reading view.
    private readonly Hold?[] holds = new Hold?[2];
    private readonly DispatcherTimer holding = new() { Interval = TimeSpan.FromMilliseconds(16) };
    // Half a second without a change is enough, and about four are the most.
    private const int StillTicks = 30, MostTicks = 240;
    private const double UsualRoom = 12;
    private long pressedAt = -10_000;

    private void ConfigureScroll()
    {
        holding.Tick += (_, _) => KeepHolds();
        // The person scrolls, so the page is theirs.
        Panes.AddHandler(UIElement.PointerWheelChangedEvent, new PointerEventHandler((_, _) => ReleaseHolds()), true);
        Panes.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, _) => { pressedAt = -10_000; ReleaseHolds(); }), true);
        Editor.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler((_, _) => readerLeads = false), true);
        Editor.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, _) => readerLeads = false), true);
        if (Scroller(Editor) is { } view)
            view.ViewChanged += (_, args) =>
            {
                FollowPage(false);
                MarkHeadingSoon();
                // The marks of a search move at once, and those of the lines that come follow.
                foundShift.Y = foundScroll - view.VerticalOffset;
                MarkFoundSoon();
                // The room below the last line is only for writing there.
                if (!args.IsIntermediate && Editor.Padding.Bottom > UsualRoom &&
                    view.VerticalOffset < view.ScrollableHeight - Editor.Padding.Bottom - 8) LeaveRoom(UsualRoom);
            };
    }

    // Which side of the split view the person moves. The other one follows, and what it does on the
    // way moves nothing, so the two never push each other.
    private bool readerLeads;
    private void ConfigureReader()
    {
        Preview.Tapped += (_, e) => TapTitle(e.GetPosition(Preview));
        PreviewBox.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler((_, _) => readerLeads = true), true);
        PreviewBox.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, _) => readerLeads = true), true);
        PreviewBox.AddHandler(UIElement.KeyDownEvent, new KeyEventHandler((_, _) => { readerLeads = true; ReleaseHolds(); }), true);
        ((ScrollViewer)PreviewBox.Child).ViewChanged += (_, args) =>
        {
            pageMoves = args.IsIntermediate;
            LoadNearSoon();
            FollowPage(true);
            MarkHeadingSoon();
            MarkFoundSoon();
        };
    }
    // What is at the top of one side comes to the top of the other.
    private void FollowPage(bool reading)
    {
        if (prefs.Mode != "split" || reading != readerLeads || composing || sheetVisible || PageView(!reading) == null) return;
        // A command shows its place on both sides by itself.
        if (holds[reading ? 1 : 0] is { Aim: not Aim.Caret } || PageView(reading) is not { } view) return;
        // The room above the first line differs, so the top of the page is told by itself.
        var top = view.VerticalOffset < 1 ? new Spot(0, 100_000) : TopOf(reading, view);
        if (top == null) return;
        holds[reading ? 0 : 1] = new(top.At, Aim.Below, Math.Max(0, top.Below));
        if (!holding.IsEnabled) holding.Start();
    }

    private void ReleaseHolds() => holds[0] = holds[1] = null;
    // Notes that a key was pressed in the text. Only then the page follows the caret, not after a click.
    private void KeyPressed()
    {
        pressedAt = Environment.TickCount64;
        readerLeads = false;
        ReleaseHolds();
    }
    // The caret moved or the text changed.
    private void FollowCaret()
    {
        if (!injecting && Environment.TickCount64 - pressedAt < 1000) Keep(false, new(0, Aim.Caret));
    }

    private void Keep(bool reading, Hold hold)
    {
        // What a command shows stays, also when its key was pressed in the text.
        if (hold.Aim != Aim.Caret) pressedAt = -10_000;
        holds[reading ? 1 : 0] = hold;
        if (!holding.IsEnabled) holding.Start();
    }

    /// Shows a place of the note in every view that is open.
    private void ShowPlace(int at, Aim aim, double value)
    {
        if (prefs.Mode != "read") Keep(false, new(at, aim, value));
        if (prefs.Mode is "read" or "split") Keep(true, new(at, aim, value));
    }

    private void KeepHolds()
    {
        for (int i = 0; i < holds.Length; ++i)
        {
            try { if (holds[i] is { } hold) holds[i] = closed ? null : Steady(i == 1, hold); }
            catch (System.Runtime.InteropServices.COMException) { holds[i] = null; }
        }
        if (holds[0] == null && holds[1] == null) holding.Stop();
    }

    // One look. Null once the line stays where it should be.
    private Hold? Steady(bool reading, Hold hold)
    {
        if (hold.Ticks > MostTicks || hold.Still > (hold.Aim == Aim.Caret ? 2 : StillTicks)) return null;
        hold = hold with { Ticks = hold.Ticks + 1 };
        // An input method moves its own window with the line.
        if (!reading && composing) return hold with { Ticks = 0 };
        var selection = Editor.TextDocument.Selection;
        if (hold.Aim == Aim.Caret)
            hold = hold with { At = (selection.Options & SelectionOptions.StartActive) != 0 ? selection.StartPosition : selection.EndPosition };
        if (PageView(reading) is not { } view || LineOn(reading, view, hold.At) is not { } line) return hold;
        double page = view.ViewportHeight + (reading ? 0 : Editor.Padding.Bottom - UsualRoom);
        // Two lines above and below the caret.
        double room = Math.Min(Math.Min(line.Height * 2, 60), page / 4), lowest = Math.Max(0, page - line.Height - room);
        double wanted = hold.Value;
        if (hold.Aim == Aim.At) wanted = page * hold.Value;
        else if (hold.Aim == Aim.Caret) wanted = Math.Clamp(line.Below, Math.Min(room, lowest), lowest);
        else if (hold.Aim == Aim.Show)
        {
            wanted = line.Below >= room && line.Below <= lowest ? line.Below : page * hold.Value;
            hold = hold with { Aim = Aim.Below, Value = wanted };
        }
        double goal = Math.Max(0, view.VerticalOffset + line.Below - wanted);
        // At the end of the note there is nothing to scroll to, so the page gets some room there.
        if (hold.Aim == Aim.Caret && goal > view.ScrollableHeight + 1 && Editor.Padding.Bottom < UsualRoom + room)
        {
            LeaveRoom(UsualRoom + room);
            return hold with { Still = 0 };
        }
        goal = Math.Min(goal, view.ScrollableHeight);
        if (Math.Abs(goal - view.VerticalOffset) >= 1)
        {
            view.ChangeView(null, goal, null, true);
            return hold with { Still = 0 };
        }
        // Pictures that are still being read can move the line again.
        return hold with { Still = reading && previewDone != previewState ? 0 : hold.Still + 1 };
    }

    private void LeaveRoom(double below)
    {
        var padding = Editor.Padding;
        if (padding.Bottom != below) Editor.Padding = new(padding.Left, padding.Top, padding.Right, below);
    }

    private ScrollViewer? PageView(bool reading)
    {
        var view = reading ? PreviewBox is { Visibility: Visibility.Visible } ? PreviewBox.Child as ScrollViewer : null
            : Editor.Visibility == Visibility.Visible ? Scroller(Editor) : null;
        return view is { ViewportHeight: > 1 } ? view : null;
    }

    private const PointOptions OnPage = PointOptions.ClientCoordinates | PointOptions.AllowOffClient;
    // How far a place of the note stands below the edge of the page, and how high its line is.
    private (double Below, double Height)? LineOn(bool reading, ScrollViewer view, int at)
    {
        if (!reading)
        {
            Editor.TextDocument.GetRange(at, at).GetRect(OnPage, out var line, out _);
            return line.Height > 0 ? (line.Y - view.VerticalOffset, line.Height) : null;
        }
        // The page still shows the text before the last change, or another note.
        if (previewState.Serial != serial || previewNote != current?.Path) return null;
        if (ReaderAt(at)?.GetCharacterRect(LogicalDirection.Forward) is not { Height: > 0 } place) return null;
        return (place.Top - view.VerticalOffset, place.Height);
    }

    /// The line to come back to: the one with the caret when it can be seen, or else the top one.
    private Spot? PlaceNow(bool reading)
    {
        if (current == null) return null;
        // The page is still on its way there.
        if (holds[reading ? 1 : 0] is { Aim: Aim.Below } waiting) return new(waiting.At, waiting.Value);
        if (PageView(reading) is not { } view) return null;
        if (!reading)
        {
            int caret = Editor.TextDocument.Selection.StartPosition;
            if (LineOn(false, view, caret) is { } own && own.Below >= 0 && own.Below + own.Height <= view.ViewportHeight) return new(caret, own.Below);
        }
        return TopOf(reading, view);
    }

    // The first line that can be seen as a whole.
    private Spot? TopOf(bool reading, ScrollViewer view)
    {
        if (reading)
        {
            if (previewMarks.Count == 0 || previewNote != current?.Path) return null;
            double y = view.VerticalOffset;
            if (Preview.GetPositionFromPoint(new(0, y + 1)) is not { } top) return null;
            var line = top.GetCharacterRect(LogicalDirection.Forward);
            // A line that is cut at the edge is not the one that is being read. A picture is.
            if (line.Top < y - 1 && line.Height < view.ViewportHeight / 3 && Preview.GetPositionFromPoint(new(0, line.Bottom + 2)) is { } next)
                line = (top = next).GetCharacterRect(LogicalDirection.Forward);
            int at = SourceOf(top);
            // The lines of a note inside the open one have no place of their own. They are told from the
            // line that names it, which can be above the edge.
            double own = ReaderAt(at)?.GetCharacterRect(LogicalDirection.Forward) is { Height: > 0 } place && place.Top < line.Top ? place.Top : line.Top;
            return new(at, own - y);
        }
        var doc = Editor.TextDocument;
        int first = doc.GetRangeFromPoint(new(0, view.VerticalOffset + 1), PointOptions.ClientCoordinates).StartPosition;
        if (LineOn(false, view, first) is { Below: < -1 } cut)
            first = doc.GetRangeFromPoint(new(0, view.VerticalOffset + cut.Below + cut.Height + 2), PointOptions.ClientCoordinates).StartPosition;
        return LineOn(false, view, first) is { } found ? new(first, found.Below) : null;
    }

    // Where a character went that stood here before the text changed.
    private static int Moved(string before, string after, int at)
    {
        return ReferenceEquals(before, after) ? at : Math.Clamp(TextChange.Moved(TextChange.Parts(before, after), at), 0, after.Length);
    }

    // A piece of the note in the reading view: where it comes from, and where its first character is.
    private readonly record struct Mark(int Source, int Length, Paragraph Line, int Inline, int Character);
    private readonly List<Mark> previewMarks = [];
    private string? previewNote;
    private string previewText = "";

    // The last piece that begins here or before.
    private Mark? MarkBefore(Func<Mark, bool> begins)
    {
        int left = 0, right = previewMarks.Count;
        while (left < right)
        {
            int middle = left + (right - left) / 2;
            if (begins(previewMarks[middle])) left = middle + 1;
            else right = middle;
        }
        return previewMarks.Count == 0 ? null : previewMarks[Math.Max(0, left - 1)];
    }
    private static TextPointer PlaceOf(Mark mark, int inside = 0)
    {
        if (mark.Inline >= mark.Line.Inlines.Count) return mark.Line.ContentEnd;
        var start = mark.Line.Inlines[mark.Inline].ContentStart;
        return start.GetPositionAtOffset(mark.Character + inside, LogicalDirection.Forward) ?? start;
    }
    private TextPointer? ReaderAt(int at) =>
        MarkBefore(mark => mark.Source <= at) is { } mark ? PlaceOf(mark, Math.Clamp(at - mark.Source, 0, mark.Length)) : null;
    private int SourceOf(TextPointer place)
    {
        int offset = place.Offset;
        if (MarkBefore(mark => PlaceOf(mark).Offset <= offset) is not { } mark) return 0;
        return mark.Source + Math.Clamp(offset - PlaceOf(mark).Offset, 0, mark.Length);
    }

    // The words that a search found or that are selected, in the reading view.
    private void ShowReadSelection()
    {
        if (prefs.Mode != "read" || previewState.Serial != serial || previewNote != current?.Path) return;
        var selection = Editor.TextDocument.Selection;
        if (selection.StartPosition < selection.EndPosition &&
            ReaderAt(selection.StartPosition) is { } start && ReaderAt(selection.EndPosition) is { } end) Preview.Select(start, end);
    }
}
