using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;

namespace Sanukite.Desktop;

// The line above the note that says what happened. News leaves by itself. A problem stays until
// someone closes it or the next message comes.
public sealed partial class Workspace
{
    private readonly DispatcherTimer leaving = new();
    private bool overNotice;

    private void Warn(Exception error) => Message(error is DllNotFoundException
        ? Tr("sanukite.dll not found. Reinstall Sanukite.")
        : error.Message, InfoBarSeverity.Error);

    private void Message(string text, InfoBarSeverity severity = InfoBarSeverity.Informational,
        string? label = null, Func<Task>? action = null, bool stays = false)
    {
        if (closed) return;
        var notice = Notice ?? MakeNotice();
        leaving.Stop();
        bool shown = notice.IsOpen && notice.Message != text, problem = severity is InfoBarSeverity.Warning or InfoBarSeverity.Error;
        notice.Message = text;
        notice.Severity = severity;
        Button? button = null;
        if (action != null)
        {
            button = new Button { Content = label };
            button.Click += (_, _) => { notice.IsOpen = false; Guard(action); };
        }
        notice.ActionButton = button;
        notice.IsOpen = true;
        // A bar that opens tells the screen reader by itself. One that gets other words does not.
        if (shown) Announce(notice, text, problem);
        if (!problem && !stays) Schedule(leaving, action == null ? 6000 : 12_000);
    }

    /// Something that can be taken back.
    private void OfferUndo(string text, Func<Task> back, InfoBarSeverity severity = InfoBarSeverity.Informational)
    {
        var owner = vault;
        Message(text, severity, Tr("Undo"), () => owner == vault ? Navigate(back) : Task.CompletedTask);
    }

    private InfoBar MakeNotice()
    {
        var notice = (InfoBar)FindName(nameof(Notice));
        notice.PointerEntered += (_, _) => overNotice = true;
        notice.PointerExited += (_, _) => overNotice = false;
        notice.Closed += (_, _) => { leaving.Stop(); overNotice = false; KeepFocus(); };
        leaving.Tick += (_, _) =>
        {
            leaving.Stop();
            // It waits while someone is about to use its button.
            if (overNotice || HasFocus(notice)) Schedule(leaving, 2000);
            else notice.IsOpen = false;
        };
        return notice;
    }

    private bool HasFocus(UIElement area)
    {
        for (var node = FocusManager.GetFocusedElement(XamlRoot) as DependencyObject; node != null; node = VisualTreeHelper.GetParent(node))
            if (node == area) return true;
        return false;
    }

    private static void Announce(UIElement source, string text, bool urgent = false) =>
        FrameworkElementAutomationPeer.CreatePeerForElement(source)?.RaiseNotificationEvent(
            urgent ? AutomationNotificationKind.ActionAborted : AutomationNotificationKind.Other,
            urgent ? AutomationNotificationProcessing.ImportantMostRecent : AutomationNotificationProcessing.CurrentThenMostRecent,
            text, "sanukite");
}
