using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private const int MinimumLeftWidth = 200, MinimumPageWidth = 360;
    private static int PanelWidth(bool left, double desired, double available)
    {
        int min = left ? MinimumLeftWidth : 160;
        return (int)Math.Round(Math.Clamp(desired, min, Math.Max(min, available)));
    }

    // The control of the window that had the keyboard last. A press on a button with the mouse does
    // not take the place of the text that someone writes.
    private Control? lastFocus;
    private int asked;
    private void ConfigureFocus() => Shell.GotFocus += (_, e) =>
    {
        if (e.OriginalSource is Control control &&
            control is not Microsoft.UI.Xaml.Controls.Primitives.ButtonBase { FocusState: FocusState.Pointer }) lastFocus = control;
    };
    // After a dialog or a panel, back to where the keyboard was before.
    private void ReturnFocus()
    {
        if (closed || dialogOpen) return;
        if (lastFocus is not { IsLoaded: true } control || !control.Focus(FocusState.Programmatic)) FocusEditor();
    }
    // The keyboard is nowhere when the control that had it is gone. An open menu may have it.
    private void KeepFocus() => DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
    {
        if (closed || dialogOpen || HasFocus(Shell) || VisualTreeHelper.GetOpenPopupsForXamlRoot(XamlRoot)
            .Any(popup => popup.Child is { } shown && HasFocus(shown))) return;
        ReturnFocus();
    });

    private void ConfigureDivider(ContentControl grip, bool left)
    {
        var cursor = InputSystemCursor.Create(InputSystemCursorShape.SizeWestEast);
        uint? pointer = null;
        double start = 0, width = 0;
        int saved = 0;
        bool over = false;
        double Current() => (left ? Left : Right).Width.Value;
        int Preference() => left ? prefs.LeftWidth : prefs.RightWidth;
        void Set(int value)
        {
            if (Preference() == value) return;
            if (left) prefs.LeftWidth = value;
            else prefs.RightWidth = value;
            Layout();
        }
        void Resize(double value)
        {
            double other = (left ? Right : Left).Width.Value;
            int size = PanelWidth(left, value, Shell.ActualWidth - other - MinimumPageWidth);
            if (size != Current()) Set(size);
        }
        void SaveWidth()
        {
            if (ready && !IsSmoke && !closed) Guard(() => { prefs.Persist(); return Task.CompletedTask; });
        }
        void Highlight()
        {
            bool active = pointer != null || over;
            grip.Background = active ? Themed("JadeBrush") : null;
            ProtectedCursor = active ? cursor : null;
        }
        void Reset()
        {
            Set(left ? Preferences.DefaultLeftWidth : Preferences.DefaultRightWidth);
            SaveWidth();
        }
        grip.PointerEntered += (_, _) => { over = true; Highlight(); };
        grip.PointerExited += (_, _) => { over = false; Highlight(); };
        grip.PointerPressed += (_, e) =>
        {
            var point = e.GetCurrentPoint(Shell);
            if (!point.Properties.IsLeftButtonPressed || pointer != null || !grip.CapturePointer(e.Pointer)) return;
            pointer = e.Pointer.PointerId;
            start = point.Position.X;
            width = Current();
            saved = Preference();
            Highlight();
            e.Handled = true;
        };
        // Use a fixed origin even as the divider moves and the editor wraps.
        void Drag(double x) => Resize(width + (left ? x - start : start - x));
        grip.PointerMoved += (_, e) =>
        {
            if (pointer != e.Pointer.PointerId) return;
            Drag(e.GetCurrentPoint(Shell).Position.X);
            e.Handled = true;
        };
        grip.PointerReleased += (_, e) =>
        {
            if (pointer != e.Pointer.PointerId) return;
            Drag(e.GetCurrentPoint(Shell).Position.X);
            pointer = null;
            grip.ReleasePointerCapture(e.Pointer);
            Highlight();
            if (Preference() != saved) SaveWidth();
            e.Handled = true;
        };
        grip.PointerCaptureLost += (_, e) =>
        {
            if (pointer != e.Pointer.PointerId) return;
            pointer = null;
            Set(saved);
            Highlight();
        };
        grip.DoubleTapped += (_, e) => { Reset(); e.Handled = true; };
        grip.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Home) Reset();
            else if (e.Key == VirtualKey.Escape && pointer != null) grip.ReleasePointerCaptures();
            else if (e.Key is VirtualKey.Left or VirtualKey.Right)
            {
                Resize(Current() + (e.Key == VirtualKey.Right == left ? 12 : -12));
                SaveWidth();
            }
            else return;
            e.Handled = true;
        };
    }
}
