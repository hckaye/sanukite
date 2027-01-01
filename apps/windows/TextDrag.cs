using Microsoft.UI.Input;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.ApplicationModel.DataTransfer.DragDrop;

namespace Sanukite.Desktop;

// Text that is dragged into the note from anywhere, or to another place of it, and the place where a
// file or a note is dropped.
public sealed partial class Workspace
{
    // The part of the note that is on its way.
    private (int Start, int End, long Serial)? draggedText;
    // The selection under the pointer. A press on it can take the selection away before the drag begins.
    private (int Start, int End) heldText;

    private void ConfigureTextDrag()
    {
        Editor.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler((_, e) =>
        {
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse) return;
            var point = e.GetCurrentPoint(Editor);
            if (point.Properties.IsLeftButtonPressed) return;
            var selection = Editor.TextDocument.Selection;
            var (start, end) = (selection.StartPosition, selection.EndPosition);
            bool over = false;
            if (start < end && CanEdit) over = CharacterAt(point.Position) is var at && start <= at && at < end;
            if (over) heldText = (start, end);
            if (Editor.CanDrag != over) Editor.CanDrag = over;
        }), true);
        Editor.DragStarting += (_, e) =>
        {
            var text = Snapshot();
            var (start, end) = heldText;
            if (!CanEdit || start >= end || end > text.Length) { e.Cancel = true; return; }
            Editor.TextDocument.Selection.SetRange(start, end);
            draggedText = (start, end, serial);
            e.Data.SetText(text[start..end]);
            e.Data.RequestedOperation = DataPackageOperation.Copy | DataPackageOperation.Move;
        };
        Editor.DropCompleted += (_, _) => draggedText = null;
    }

    // Where the caret showed that the link to a dropped file or note will stand, in that text.
    private (int At, long Serial)? dropMark;
    private void MarkDrop(DragEventArgs e)
    {
        int at = DropPlace(e.GetPosition(Editor));
        dropMark = (at, serial);
        PlaceCaret(at);
    }
    private int TakeMark(DragEventArgs e)
    {
        int at = dropMark is var (place, tick) && tick == serial ? place : DropPlace(e.GetPosition(Editor));
        dropMark = null;
        return at;
    }
    private void PlaceCaret(int at)
    {
        var selection = Editor.TextDocument.Selection;
        if (selection.StartPosition != at || selection.EndPosition != at) selection.SetRange(at, at);
    }
    // The letter at the pointer, or the end of the note below its last line.
    private int DropPlace(Windows.Foundation.Point point)
    {
        int at = CharacterAt(point), end = Snapshot().Length;
        if (at < end && DrawnAt(point) == null)
        {
            Editor.TextDocument.GetRange(end, end).GetRect(OnPage, out var last, out _);
            double below = point.Y + (Scroller(Editor)?.VerticalOffset ?? 0) - Editor.Padding.Top;
            if (last.Height > 0 && below >= last.Y + last.Height) at = end;
        }
        return parsed != null && parsedAt == serial ? BesideLinks(at, parsed) : at;
    }
    // The nearer end of a link or a picture that the place is inside of. Signs that are not shown do not count.
    private static int BesideLinks(int at, Parsed looks)
    {
        var around = looks.Links.Select(link => new Part(link.Start, link.End)).Concat(looks.Web.Select(link => new Part(link.Start, link.End)))
            .Concat(looks.Embeds.Select(embed => new Part(embed.Start, embed.End)))
            .Where(link => link.Start < at && at < link.End).MaxBy(link => link.End - link.Start);
        if (around is not var (start, end)) return at;
        int Shown(int from, int to) => to - from - looks.Hidden.Sum(sign => Math.Max(0, Math.Min(sign.End, to) - Math.Max(sign.Start, from)));
        return Shown(start, at) < Shown(at, end) ? start : end;
    }

    private bool MovesText(DragEventArgs e) => draggedText is { } own && own.Serial == serial && !e.Modifiers.HasFlag(DragDropModifiers.Control);
    private void OverText(DragEventArgs e)
    {
        e.AcceptedOperation = MovesText(e) ? DataPackageOperation.Move : DataPackageOperation.Copy;
        e.DragUIOverride.IsCaptionVisible = false;
        if (draggedText != null) return;
        // The caret shows where the text will stand.
        PlaceCaret(CharacterAt(e.GetPosition(Editor)));
    }
    private void DropText(DragEventArgs e)
    {
        int at = CharacterAt(e.GetPosition(Editor));
        bool moves = MovesText(e);
        e.AcceptedOperation = moves ? DataPackageOperation.Move : DataPackageOperation.Copy;
        var from = moves && draggedText is { } own ? (own.Start, own.End) : (at, at);
        draggedText = null;
        long tick = serial;
        var data = e.DataView;
        var deferral = e.GetDeferral();
        Guard(async () =>
        {
            try
            {
                string text = LineBreaks((await data.GetTextAsync()).ReplaceLineEndings("\n"));
                if (CanEdit && tick == serial) PlaceText(text, from, at);
            }
            finally { deferral.Complete(); }
        });
    }
    // Takes the text away from its place, when it has one, and puts it to another in one step of Undo.
    private void PlaceText(string text, (int Start, int End) from, int at)
    {
        if (text.Length == 0 || from.Start < from.End && from.Start <= at && at <= from.End) return;
        var doc = Editor.TextDocument;
        doc.BeginUndoGroup();
        try
        {
            doc.GetRange(at, at).SetText(TextSetOptions.None, text);
            if (from.Start < from.End)
            {
                int shift = at <= from.Start ? text.Length : 0;
                doc.GetRange(from.Start + shift, from.End + shift).SetText(TextSetOptions.None, "");
                if (at >= from.End) at -= from.End - from.Start;
            }
        }
        finally { doc.EndUndoGroup(); }
        doc.Selection.SetRange(at, at + text.Length);
        FocusEditor();
        Keep(false, new(0, Aim.Caret));
    }
}
