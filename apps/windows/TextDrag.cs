using Microsoft.UI.Input;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.ApplicationModel.DataTransfer.DragDrop;

namespace Sanukite.Desktop;

// Text that is dragged into the note from anywhere, or to another place of it.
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

    private bool MovesText(DragEventArgs e) => draggedText is { } own && own.Serial == serial && !e.Modifiers.HasFlag(DragDropModifiers.Control);
    private void OverText(DragEventArgs e)
    {
        e.AcceptedOperation = MovesText(e) ? DataPackageOperation.Move : DataPackageOperation.Copy;
        e.DragUIOverride.IsCaptionVisible = false;
        if (draggedText != null) return;
        // The caret shows where the text will stand.
        int at = CharacterAt(e.GetPosition(Editor));
        var selection = Editor.TextDocument.Selection;
        if (selection.StartPosition != at || selection.EndPosition != at) selection.SetRange(at, at);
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
                string text = (await data.GetTextAsync()).ReplaceLineEndings("\n");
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
