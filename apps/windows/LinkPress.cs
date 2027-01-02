using System.Runtime.CompilerServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.Foundation;
using VirtualKey = Windows.System.VirtualKey;

namespace Sanukite.Desktop;

// A click on a link opens it in live preview. With the caret inside the link it is being written, and
// then a click only places the caret.
public sealed partial class Workspace
{
    // What is under the pointer and where it stands in the note. A drawn table has no caret in it, so
    // its links have no place.
    private (Func<Task> Open, int Start, int End)? LinkUnder(Point point)
    {
        if (prefs.Mode != "live" || parsed == null || parsedAt != serial) return null;
        if (DrawnAt(point) is var (line, place)) return line switch
        {
            DrawnTable table => WayIn(table, place) is { } way ? (way, -1, -1) : null,
            DrawnWords words => words.LetterAt(place) is { } drawn ? LinkOn(drawn) : null,
            _ => null
        };
        return LetterUnder(point) is { } at ? LinkOn(at) : null;
    }
    // The letter of the source at a place of the text control, where nothing else is drawn.
    private int? LetterUnder(Point point)
    {
        int near = CharacterAt(point), end = Snapshot().Length;
        var at = OnText(point);
        for (int i = Math.Max(0, near - 1); i <= near && i < end; ++i)
            if (Letter(i) is var letter && letter.X <= at.X && at.X < letter.Right && letter.Y <= at.Y && at.Y < letter.Bottom) return i;
        return null;
    }
    // The link, the address or the tag that this letter belongs to. A picture or a note that stands in the
    // text is none.
    private (Func<Task> Open, int Start, int End)? LinkOn(int at)
    {
        bool Here(int start, int end) => start <= at && at < end;
        if (parsed is not { } looks || looks.Embeds.Any(embed => Here(embed.Start, embed.End))) return null;
        if (looks.Spans.FirstOrDefault(span => span.Kind == "tag" && Here(span.Start, span.End)) is { } tag)
        {
            string words = Snapshot()[tag.Start..tag.End];
            return (() => { Find("tag:" + words); return Task.CompletedTask; }, tag.Start, tag.End);
        }
        if (looks.Links.FirstOrDefault(link => Here(link.Start, link.End)) is { } note) return (() => Follow(note.Target), note.Start, note.End);
        return looks.Web.FirstOrDefault(link => Here(link.Start, link.End)) is { } site ? (() => OpenWeb(site.Address), site.Start, site.End) : null;
    }
    // Whether the caret stands between the first and the last sign of a link, or something of it is selected.
    private static bool Writes((int Start, int End) caret, int start, int end) =>
        caret.Start == caret.End ? start < caret.Start && caret.Start < end : Math.Max(start, caret.Start) < Math.Min(end, caret.End);

    // The caret before a press. The text control moves it before anybody is told of the press, so it is
    // noted once all that belongs to an event is done.
    private (int Start, int End) rested;
    private bool noting;
    private void RestSoon()
    {
        if (noting) return;
        noting = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
        {
            noting = false;
            if (!closed && linkPress == null) Rest();
        });
    }
    private void Rest() => rested = (Editor.TextDocument.Selection.StartPosition, Editor.TextDocument.Selection.EndPosition);

    // A press on a link whose end will tell whether it was a click. Until then its line keeps its look.
    private sealed record LinkPress(Func<Task> Open, int End, (int Start, int End) Caret, long Serial);
    private LinkPress? linkPress;
    private int presses;
    // So long a click waits for a second one, which selects a word.
    private const int SecondClick = 300;

    private void HoldPress(Point point)
    {
        if (LinkUnder(point) is var (open, start, end) && !Writes(rested, start, end)) linkPress = new(open, end, rested, serial);
    }
    // True while the caret moves only because of the press. What a drag selects is shown as usual.
    private bool HoldsPress()
    {
        if (linkPress == null) return false;
        var selection = Editor.TextDocument.Selection;
        if (selection.StartPosition == selection.EndPosition) return true;
        linkPress = null;
        return false;
    }
    // Another press or a key came, and a click that waits opens nothing.
    private void LetPress()
    {
        ++presses;
        linkPress = null;
    }
    // The button went up. Without a click, as after a long press, the caret stays where it is now.
    private void EndPress()
    {
        if (linkPress is not { } press) return;
        Guard(async () =>
        {
            await Task.Delay(100);
            if (!ReferenceEquals(linkPress, press)) return;
            linkPress = null;
            RestSoon();
            ShowCaretLineSoon();
        });
    }
    private bool showsCaret;
    // With the pointer on a link the caret can have moved by a press that is not told yet.
    private void ShowCaretLineSoon()
    {
        if (showsCaret) return;
        showsCaret = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
        {
            showsCaret = false;
            if (!HoldsPress() && !closed && !composing && !injecting && ready && prefs.Mode == "live" && parsed != null && parsedAt == serial) ShowCaretLine(parsed);
        });
    }
    // The press was a click. The caret goes back to where it was, and the link opens.
    private bool TakePress()
    {
        if (linkPress is not { } press) return false;
        linkPress = null;
        RestSoon();
        var selection = Editor.TextDocument.Selection;
        ShowCaretLineSoon();
        if (prefs.Mode != "live" || !CanEdit || press.Serial != serial || selection.StartPosition != selection.EndPosition) return false;
        landing = null;
        // The page would move to a caret that is out of sight. Behind the link it can be seen.
        var (from, to) = CaretSeen(press.Caret.Start) ? press.Caret : press.End < 0 ? (selection.StartPosition, selection.StartPosition) : (press.End, press.End);
        if (selection.StartPosition != from || selection.EndPosition != to) selection.SetRange(from, to);
        int mine = presses;
        Guard(async () =>
        {
            await Task.Delay(SecondClick);
            if (mine == presses && !closed && CanEdit && press.Serial == serial && prefs.Mode == "live") await press.Open();
        });
        return true;
    }
    private bool CaretSeen(int at)
    {
        var (line, scroll) = (Letter(at), Scroller(Editor)?.VerticalOffset ?? 0);
        return line.Y >= scroll && line.Bottom <= scroll + Editor.ActualHeight - Editor.Padding.Top;
    }

    private void ConfigureLinks()
    {
        Editor.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler((_, e) =>
        {
            if (e.Pointer.PointerDeviceType == PointerDeviceType.Touch) return;
            var point = e.GetCurrentPoint(Editor);
            if (point.Properties.IsLeftButtonPressed) return;
            if (linkPress == null) Rest();
            ShowHand(CanEdit && !IsKeyDown(VirtualKey.Shift) && LinkUnder(point.Position) is var (_, start, end) &&
                (IsKeyDown(VirtualKey.Control) || !Writes(rested, start, end)));
        }), true);
        Editor.PointerExited += (_, _) => ShowHand(false);
        Editor.AddHandler(UIElement.PointerReleasedEvent, new PointerEventHandler((_, _) => EndPress()), true);
        Editor.AddHandler(UIElement.PointerCanceledEvent, new PointerEventHandler((_, _) => EndPress()), true);
        Editor.AddHandler(UIElement.PointerCaptureLostEvent, new PointerEventHandler((_, _) => EndPress()), true);
    }
    private bool hand;
    private InputCursor? handCursor;
    private void ShowHand(bool over)
    {
        if (hand == over) return;
        hand = over;
        var cursor = over ? handCursor ??= InputSystemCursor.Create(InputSystemCursorShape.Hand) : null;
        SetCursor(Editor, cursor);
        // The part that holds the words has the cursor for text, and the innermost one counts.
        if (Scroller(Editor)?.Content is UIElement words) SetCursor(words, cursor);
    }
    // Only a class of its own could set it otherwise.
    [UnsafeAccessor(UnsafeAccessorKind.Method, Name = "set_ProtectedCursor")]
    private static extern void SetCursor(UIElement element, InputCursor? cursor);
}
