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
            Subheading($"この端末   {plan.LocalCount:N0} 件   ·   {SizeText(plan.LocalBytes)}"),
            Label(vault.Root),
            Subheading($"同期先   {plan.RemoteCount:N0} 件   ·   {SizeText(plan.RemoteBytes)}"),
            Label(Destination));
        if (session.Provider == Official)
            body.Children.Add(Label("同期先は暗号化後の容量で、削除記録も含みます。"));
        if (plan.Overlap > 0)
        {
            body.Children.Add(Subheading($"同名のファイル   {plan.Overlap:N0} 件"));
            body.Children.Add(Label(string.Join("\n", plan.Samples) +
                (plan.Overlap > plan.Samples.Length ? $"\nほか {plan.Overlap - plan.Samples.Length:N0} 件" : "")));
        }
        body.Children.Add(Label("Markdown と対応する添付を双方向に同期します。同名で内容が異なる場合は両方を保持し、確認を求めます。開始後の変更や削除は接続した端末に反映されます。"));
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
            State.Text = "同期先を確認中";
            var plan = await WithCredentials<SyncPreview>("syncPreview");
            lastSyncError = null;
            if (closed || closing || dirty || composing || dialogOpen) return;
            var action = plan.Action switch {
                "create" => "送信して開始", "open" => "受信して開始", _ => "統合して開始"
            };
            if (await Ask("同期する内容を確認", PreviewView(plan), action, close:"後で") != ContentDialogResult.Primary) return;
            await vault.Run("approveSync", new() { ["token"] = plan.Token });
            awaitingReview = false;
            syncLabel = "同期を確認中";
        }
        catch (Exception error) { lastSyncError = error.Message; throw; }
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
        if (status.Review) body.Children.Add(Label("確認が終わるまで送受信は始まりません。"));
        if (lastSyncError != null) body.Children.Add(Label(lastSyncError));
        body.Children.Add(Subheading($"送信待ち   {status.Pending:N0} 件      要確認   {status.Conflicts:N0} 件"));
        foreach (var item in status.Items)
        {
            var operation = item.Operation switch {
                "delete" => "削除", "download" => "受信", "create" => "新規", _ => "更新"
            };
            var note = item.Reason switch {
                "draft" => "下書きの確認待ち", "conflict" => "両方に変更あり", _ => "送信待ち"
            };
            body.Children.Add(Label($"{item.Path}\n{operation}   ·   {SizeText(item.Bytes)}   ·   {note}"));
        }
        if (status.Total > status.Items.Length)
            body.Children.Add(Label($"ほか {status.Total - status.Items.Length:N0} 件"));
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }

    private string DisconnectNotice(SyncDetails status) =>
        $"{Destination}\n\n送信待ち {status.Pending:N0} 件。端末のファイルは残ります。接続先のデータは削除されません。未送信の変更はこの接続先に届きません。\n\n端末から認証情報を削除します。接続先でも端末の登録やアクセス権を解除してください。" +
        (session.Provider == Official
            ? "\n\n契約は継続します。解約する場合は購入元で自動更新を止めてください。契約満了後 30 日以内に書き出してください。"
            : "");
}
