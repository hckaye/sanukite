using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;

namespace Sanukite.Desktop;

// The line that says what happened. News lies over the lower edge of the page and leaves by itself.
// A problem stands above the page and stays until someone closes it or the next message comes.
public sealed partial class Workspace
{
    private readonly DispatcherTimer leaving = new();
    private bool overNotice;

    private void Warn(Exception error) => Message(error is DllNotFoundException
        ? Tr("sanukite.dll not found. Reinstall Sanukite.")
        : error.Message, InfoBarSeverity.Error);

    private void Message(string text, InfoBarSeverity severity = InfoBarSeverity.Informational,
        string? label = null, Func<Task>? action = null, bool stays = false, bool awaits = false,
        (string Label, Action Run)? other = null)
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
        // The bar has room for one button beside the words. Another way out stands below them.
        Button? second = null;
        if (other is var (name, run))
        {
            second = new Button { Content = name, Margin = new(0, 0, 0, 12) };
            second.Click += (_, _) => run();
        }
        notice.Content = second;
        Grid.SetRow(NoticeBox, problem ? 1 : 2);
        NoticeBox.HorizontalAlignment = problem ? HorizontalAlignment.Stretch : HorizontalAlignment.Center;
        NoticeBox.VerticalAlignment = problem ? VerticalAlignment.Stretch : VerticalAlignment.Bottom;
        NoticeBox.MaxWidth = problem ? double.PositiveInfinity : 620;
        NoticeBox.Margin = problem ? new(0) : new(16, 0, 16, 16);
        NoticeBox.BorderThickness = new(problem ? 0 : 1);
        NoticeBox.Visibility = Visibility.Visible;
        notice.IsOpen = true;
        // A bar that opens tells the screen reader by itself. One that gets other words does not.
        if (shown) Announce(notice, text, problem);
        awaitedTime = !problem && !stays ? action == null ? 6000 : 12_000 : 0;
        if (!awaits || windowActive) LeaveSoon();
    }
    // How long the news stays, as long as that time did not begin. What happened to the open note while
    // another window was in front waits for the person to come back.
    private int awaitedTime;
    private void LeaveSoon()
    {
        if (awaitedTime == 0) return;
        Schedule(leaving, awaitedTime);
        awaitedTime = 0;
    }

    // Only the notice that says this. Another one stays for whoever has to read it.
    private void CloseNotice(string text)
    {
        if (Notice is { IsOpen: true } notice && notice.Message == text) notice.IsOpen = false;
    }

    /// Something that can be taken back.
    private void OfferUndo(string text, Func<Task> back, InfoBarSeverity severity = InfoBarSeverity.Informational, bool awaits = false,
        (string Label, Action Run)? other = null)
    {
        var owner = vault;
        Message(text, severity, Tr("Undo"), () => owner == vault ? Navigate(back) : Task.CompletedTask, awaits: awaits, other: other);
    }

    private InfoBar MakeNotice()
    {
        FindName(nameof(NoticeBox));
        var notice = Notice;
        notice.PointerEntered += (_, _) => overNotice = true;
        notice.PointerExited += (_, _) => overNotice = false;
        notice.Closed += (_, _) =>
        {
            if (notice.IsOpen) return;
            leaving.Stop();
            awaitedTime = 0;
            overNotice = false;
            NoticeBox.Visibility = Visibility.Collapsed;
            KeepFocus();
        };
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
