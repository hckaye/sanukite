using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // One control as UI Automation describes it to a screen reader.
    private sealed record Spoken(AutomationControlType Type, string Name, bool Keyboard);

    private static List<Spoken> Hear(UIElement root)
    {
        var heard = new List<Spoken>();
        void Walk(AutomationPeer peer)
        {
            heard.Add(new(peer.GetAutomationControlType(), peer.GetName(), peer.IsKeyboardFocusable()));
            foreach (var child in peer.GetChildren() ?? []) Walk(child);
        }
        // A panel has no peer of its own. The controls in it do.
        void Visit(DependencyObject node)
        {
            if (node is UIElement { Visibility: Visibility.Collapsed }) return;
            if (node is UIElement element && FrameworkElementAutomationPeer.CreatePeerForElement(element) is { } peer) Walk(peer);
            else for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++) Visit(VisualTreeHelper.GetChild(node, i));
        }
        Visit(root);
        return heard;
    }

    // Every list and every control for the keyboard needs a name with a letter in it. A record
    // without a name of its own gives the names of its fields, and symbols say nothing.
    private static void CheckNames(string where, UIElement root, Action<bool, string> check, params string[] expected)
    {
        var heard = Hear(root).Where(item => item.Keyboard || item.Type == AutomationControlType.List).ToArray();
        var nameless = heard.Where(item => !item.Name.Any(char.IsLetterOrDigit) || item.Name.Contains(" { "))
            .Select(item => $"{item.Type} \"{item.Name}\"")
            .Concat(expected.Where(name => !heard.Any(item => item.Name.StartsWith(name, StringComparison.Ordinal))).Select(name => $"missing {name}"))
            .ToArray();
        check(heard.Length > 0 && nameless.Length == 0,
            $"{where}: {heard.Length} controls have a name for a screen reader" + (nameless.Length == 0 ? "" : ", except " + string.Join(", ", nameless)));
    }

    private async Task CheckSpoken(Action<bool, string> check)
    {
        async Task<ContentDialog> Opened(string title)
        {
            ContentDialog? dialog = null;
            await Until(() =>
            {
                dialog = VisualTreeHelper.GetOpenPopupsForXamlRoot(XamlRoot).Select(popup => popup.Child)
                    .OfType<ContentDialog>().FirstOrDefault(shown => shown.Title as string == title);
                return Task.FromResult(dialog != null && Hear(dialog).Any(item => item.Keyboard));
            }, title);
            return dialog!;
        }
        async Task Dialog(string title, Func<Task> open, params string[] expected)
        {
            var running = open();
            var dialog = await Opened(title);
            CheckNames(title, dialog, check, expected);
            dialog.Hide();
            await running;
        }

        await ToggleAgent();
        CheckNames("The window with the agent", this, check, "コマンド", "提案と変更履歴", "JavaScript 拡張", "設定", "ノートを検索", "Vault のノート",
            "調べもの 000", "表示モード: ", "Markdown 本文", State.Text, "AI エージェント", "依頼内容", "送信");
        await ToggleAgent();
        await Dialog("コマンド", Palette, "絞り込み", "コマンド", "新規ノート");
        await Dialog("設定", Settings, "外観", "文字サイズ");
        await Dialog("名前・場所を変更", () => { Rename(); return Task.CompletedTask; }, "サブフォルダー");
        await Until(() => Task.FromResult(!dialogOpen && !navigating), "The form for a new name closes");
        foreach (var (name, provider) in Providers)
            await Dialog(name, () => ConnectProvider(name, provider), "アプリのクライアント ID");

        // The form of a Server opens from the list of places to synchronize with.
        var connecting = SyncPanel();
        var places = await Opened("同期先を選択");
        CheckNames("同期先を選択", places, check, "同期先を選択", "この端末のみ", "Sanukite Server");
        IEnumerable<DependencyObject> Inside(DependencyObject node) => Enumerable.Range(0, VisualTreeHelper.GetChildrenCount(node))
            .Select(i => VisualTreeHelper.GetChild(node, i)).SelectMany(child => Inside(child).Prepend(child));
        Inside(places).OfType<ListView>().Single().SelectedIndex = 2;
        var select = Inside(places).OfType<Button>().Single(button => button.Content as string == "選択");
        ((IInvokeProvider)new ButtonAutomationPeer(select)).Invoke();
        var server = await Opened("Sanukite Server");
        CheckNames("Sanukite Server", server, check, "招待文字列");
        server.Hide();
        await connecting;

        var item = await vault.Save(new Note("読み上げ.md", "・ 観察", ""));
        var proposal = await vault.Call<Proposal>("command", new() {
            ["path"] = item.Path, ["version"] = item.Version, ["start"] = 0,
            ["end"] = TextMap.ByteAt(item.Text, item.Text.Length), ["command"] = "markdownList" });
        await Dialog("変更を確認", () => ChooseChanges([proposal], false, true), "提案元", "変更するノート", "読み上げ.md", "表示する内容");
        await vault.Run("reject", new() { ["id"] = proposal.Id });
    }
}
