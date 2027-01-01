using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // The page keeps about 420 for its text and the room around it.
    private const int MinimumLeftWidth = 200, MinimumRightWidth = 160, MinimumPageWidth = 460;
    private static int PanelWidth(bool left, double desired, double available)
    {
        int min = left ? MinimumLeftWidth : MinimumRightWidth;
        return (int)Math.Round(Math.Clamp(desired, min, Math.Max(min, available)));
    }

    // How wide the panels are that shall be seen, and which of them lie over the text, because it
    // would get too narrow beside them. 0 for a panel that is not shown.
    private readonly record struct Sides(int Left, bool LeftOver, int Right, bool RightOver);
    private static Sides Arrange(double width, bool left, bool right, double leftWidth, double rightWidth)
    {
        double space = width - MinimumPageWidth;
        bool leftOver = left && space < MinimumLeftWidth, beside = left && !leftOver;
        bool rightOver = right && space - (beside ? MinimumLeftWidth : 0) < MinimumRightWidth;
        int second = right ? PanelWidth(false, rightWidth, rightOver ? width * 0.85 : space - (beside ? MinimumLeftWidth : 0)) : 0;
        int first = left ? PanelWidth(true, leftWidth, leftOver ? width * 0.85 : space - (rightOver ? 0 : second)) : 0;
        return new(first, leftOver, second, rightOver);
    }

    private bool PanelOver => sides is { LeftOver: true } or { RightOver: true };
    private Sides sides;
    // Puts away a panel that lies over the text. One that stands beside it stays.
    private bool LeavePanel()
    {
        if (!PanelOver) return false;
        showNarrowRail = showNarrowDetails = false;
        Layout();
        FocusText();
        return true;
    }
    private void PressShade(object sender, PointerRoutedEventArgs e) => e.Handled = LeavePanel();

    private void FocusText()
    {
        if (closed || dialogOpen) return;
        if (sheetVisible) { if (SourceEditor.Visibility == Visibility.Visible) SourceEditor.Focus(FocusState.Programmatic); }
        else if (prefs.Mode == "read") Preview?.Focus(FocusState.Programmatic);
        else FocusEditor();
    }

    // Escape goes back one step: the search in the note, a panel that lies over the text, focus mode.
    // From a panel beside the text the keyboard comes back to the text.
    private bool StepBack()
    {
        if (!ready || closed || dialogOpen || composing || sourceComposing || composingFind || composingQuery) return false;
        if (Finding) HideFind();
        else if (LeavePanel()) { }
        else if (focused) ToggleFocus();
        else if (new UIElement?[] { Rail, Inspector, AgentPane }.Any(panel => panel is { Visibility: Visibility.Visible } && HasFocus(panel))) FocusText();
        else return false;
        return true;
    }

    // A button that stops working hands the keyboard on, which would stand nowhere otherwise.
    private static void Enable(Control button, bool enabled, Action next)
    {
        bool leaves = !enabled && button.IsEnabled && button.FocusState != FocusState.Unfocused;
        button.IsEnabled = enabled;
        if (leaves) next();
    }

    // The control of the window that had the keyboard last. A press on a button with the mouse does
    // not take the place of the text that someone writes.
    private Control? lastFocus;
    private int asked;
    private void ConfigureFocus() => Shell.GotFocus += (_, e) =>
    {
        if (e.OriginalSource is Control control && Keeps(control)) lastFocus = control;
    };
    private bool Keeps(Control control) => control != EarlyKeys && control != KeyRest &&
        control is not Microsoft.UI.Xaml.Controls.Primitives.ButtonBase { FocusState: FocusState.Pointer };
    // The event about the keyboard comes a little after it moved, so the window is asked first.
    private Control? HoldsKeys() =>
        FocusManager.GetFocusedElement(XamlRoot) is Control control && Keeps(control) && HasFocus(Shell) ? control : lastFocus;
    // After a dialog or a panel, back to where the keyboard was before.
    private void ReturnFocus()
    {
        if (closed || dialogOpen) return;
        if (resting) { KeyRest.Focus(FocusState.Programmatic); return; }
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
