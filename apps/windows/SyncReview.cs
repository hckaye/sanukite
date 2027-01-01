using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private string Destination => $"{session.Provider ?? "Sanukite Server"}  ·  {session.Peer}";
    private static string SizeText(long size) => size switch
    {
        >= 1024L * 1024 * 1024 => $"{size / 1073741824.0:N2} GiB",
        >= 1024 * 1024 => $"{size / 1048576.0:N1} MiB",
        >= 1024 => $"{size / 1024.0:N1} KiB",
        _ => $"{size:N0} B"
    };

    private static TextBlock Subheading(string title) => new() {
        Text = title, TextWrapping = TextWrapping.Wrap,
        FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new(3, 6, 3, 0)
    };

    private UIElement PreviewView(SyncPreview plan)
    {
        var body = Column(
            Subheading(Tr("This device  ·  Files: {0}  ·  {1}", (plan.LocalCount).ToString("N0"), SizeText(plan.LocalBytes))),
            Label(vault.Root),
            Subheading(Tr("Sync destination  ·  Files: {0}  ·  {1}", (plan.RemoteCount).ToString("N0"), SizeText(plan.RemoteBytes))),
            Label(Destination));
        if (session.Provider == Official)
            body.Children.Add(Label(Tr("Storage at the sync destination includes encryption and deletion records.")));
        if (plan.Overlap > 0)
        {
            body.Children.Add(Subheading(Tr("Matching names: {0}", (plan.Overlap).ToString("N0"))));
            body.Children.Add(Label(string.Join("\n", plan.Samples.Select(PlainPath)) +
                (plan.Overlap > plan.Samples.Length ? Tr("\n{0} more", (plan.Overlap - plan.Samples.Length).ToString("N0")) : "")));
        }
        body.Children.Add(Label(Tr("Notes and attachments sync both ways, including deletions. Conflicting versions are kept for review.")));
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }

    private async Task ReviewConnection()
    {
        if (syncing || session.Peer == null || closing || closed) return;
        syncTimer.Stop();
        syncing = awaitingReview = true;
        syncLabel = ReviewLabel;
        try
        {
            await Save();
            State.Text = Tr("Checking the sync destination…");
            var plan = await WithCredentials<SyncPreview>("syncPreview");
            lastSyncError = null;
            SyncWorked();
            if (closed || closing || dirty || composing || dialogOpen) return;
            var action = plan.Action switch {
                "create" => Tr("Upload and start"), "open" => Tr("Download and start"), _ => Tr("Merge and start")
            };
            if (await Ask(Tr("Review sync"), PreviewView(plan), action, close:Tr("Later")) != ContentDialogResult.Primary) return;
            await vault.Run("approveSync", new() { ["token"] = plan.Token });
            awaitingReview = false;
            syncLabel = Tr("Checking sync…");
        }
        catch (Exception error)
        {
            // Somebody asked for it, so the notice comes at once.
            lastSyncError = syncNotice = error.Message;
            throw;
        }
        finally
        {
            syncing = false;
            if (!closed && !dirty) State.Text = syncLabel;
        }
        await Synchronize();
    }

    private UIElement QueueView(SyncDetails status)
    {
        var body = Column(Subheading(Destination));
        if (status.Review) body.Children.Add(Label(Tr("Waiting for approval")));
        if (lastSyncError != null) body.Children.Add(Label(lastSyncError));
        body.Children.Add(Subheading(Tr("Waiting to send: {0}   Conflicts: {1}", (status.Pending).ToString("N0"), (status.Conflicts).ToString("N0"))));
        foreach (var item in status.Items)
        {
            if (item.Note != null) { body.Children.Add(Label($"{PlainPath(item.Path)}\n{item.Note}")); continue; }
            var operation = item.Operation switch {
                "delete" => Tr("Delete"), "download" => Tr("Download"), "create" => Tr("New"), _ => Tr("Update")
            };
            var note = item.Reason switch {
                "draft" => Tr("Draft"), "conflict" => Tr("Conflict"), _ => Tr("Waiting to send")
            };
            body.Children.Add(Label($"{PlainPath(item.Path)}\n{operation}   ·   {SizeText(item.Bytes)}   ·   {note}"));
        }
        if (status.Total > status.Items.Length)
            body.Children.Add(Label(Tr("{0} more", (status.Total - status.Items.Length).ToString("N0"))));
        if (status.Outside is { Total: > 0 } outside)
        {
            body.Children.Add(Subheading(outside.Title));
            body.Children.Add(Label(outside.About));
            body.Children.Add(Label(outside.Summary));
            foreach (var item in outside.Items) body.Children.Add(Label($"{PlainPath(item.Path)}\n{item.Note}"));
            if (outside.Total > outside.Items.Length)
                body.Children.Add(Label(Tr("{0} more", (outside.Total - outside.Items.Length).ToString("N0"))));
        }
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }

    private string DisconnectNotice(SyncDetails status) =>
        Tr("{0}\n\nUnsent changes: {1}. Disconnecting removes credentials from this device. Files on this device and at the sync destination remain. Revoke access separately at the service.", Destination, (status.Pending).ToString("N0")) +
        (session.Provider == Official
            ? Tr("\n\nYour subscription continues. Cancel through the store. Export your data within 30 days after expiry.")
            : "");
}
