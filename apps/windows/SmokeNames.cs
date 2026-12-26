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
        CheckNames("The window with the agent", this, check, "コマンド", "変更案と履歴", "プラグイン", "設定", "ノートを検索", "保管庫のファイル",
            "調べもの 000", "表示モード", "Markdown本文", Tr("Storage and sync"), "AIパネル", "メッセージ", "送信");
        await ToggleAgent();
        await Dialog("コマンド", Palette, "絞り込み", "コマンド", "新規ノート");
        await Dialog("設定", Settings, "外観", "文字サイズ");
        await Dialog("名前を変更", () => { Rename(); return Task.CompletedTask; }, "ファイル名");
        await Until(() => Task.FromResult(!dialogOpen && !navigating), "The form for a new name closes");
        foreach (var (name, provider) in Providers)
            await Dialog(name, () => ConnectProvider(name, provider), "クライアントID");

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
        CheckNames("Sanukite Server", server, check, "招待リンク");
        server.Hide();
        await connecting;

        var item = await vault.Save(new Note("読み上げ.md", "・ 観察", ""));
        var proposal = await vault.Call<Proposal>("command", new() {
            ["path"] = item.Path, ["version"] = item.Version, ["start"] = 0,
            ["end"] = TextMap.ByteAt(item.Text, item.Text.Length), ["command"] = "markdownList" });
        await Dialog("変更を確認", () => ChooseChanges([proposal], false, true), "提案元", "対象ファイル", "読み上げ.md", "表示内容");
        await vault.Run("reject", new() { ["id"] = proposal.Id });

        async Task PreferencesDialog(bool english)
        {
            var opening = Settings();
            var box = await Opened(Tr("Settings"));
            if (english && Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1")
                await CaptureFixture("settings", box);
            T Named<T>(string key) where T : DependencyObject =>
                Inside(box).OfType<T>().First(node => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(node) == Tr(key));
            var font = Named<ComboBox>("Text font");
            var language = Named<ComboBox>("Language");
            var size = Named<NumberBox>("Font size");
            if (english)
            {
                Named<TextBox>("Search settings").Text = Tr("Text font");
                await Until(() => Task.FromResult(((FrameworkElement)VisualTreeHelper.GetParent(language)).Visibility == Visibility.Collapsed),
                    "Filter hides other settings");
                box.UpdateLayout();
                check(font.ActualWidth > 0 && ((FrameworkElement)VisualTreeHelper.GetParent(language)).Visibility == Visibility.Collapsed,
                    "Filtering settings narrows the list to the matching controls");
                Named<TextBox>("Search settings").Text = "";
            }
            font.SelectedItem = english ? "Arial" : Preferences.DefaultFont;
            language.SelectedIndex = english ? 2 : 1;
            size.Value = english ? 22 : 17;
            var apply = Inside(box).OfType<Button>().First(b => b.Content as string == Tr("Apply"));
            ((IInvokeProvider)new ButtonAutomationPeer(apply)).Invoke();
            await opening;
            var label = Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(Query);
            check(label == (english ? "Search notes" : "ノートを検索") &&
                Editor.FontFamily.Source == (english ? "Arial" : Preferences.DefaultFont) && Editor.FontSize == (english ? 22 : 17),
                $"Changing language, font and size applies to the open workspace ({label}, {Editor.FontFamily.Source}, {Editor.FontSize})");
        }
        await PreferencesDialog(true);
        await PreferencesDialog(false);
    }

    private async Task CheckEditorCommands(string folder, Action<bool, string> check)
    {
        var root = Directory.CreateDirectory(Path.Combine(folder, "作業")).FullName;
        await Switch(root);
        await vault.Run("createFolder", new() { ["path"] = "資料" });
        var note = await vault.Save(new("文書.md", "- [x] 記録 🌸\n記録", ""));
        var other = await vault.Save(new("資料/下書き.md", "原文", ""));
        await Refresh();
        await Open(note.Path);
        var rows = (List<Row>)FileList.ItemsSource;
        var directory = rows.Single(row => row.Path == "資料");
        var row = rows.Single(row => row.Path == other.Path);
        bool Has(Row? item, string name) => FileMenu(item).Items.OfType<MenuFlyoutItem>().Any(entry => entry.Text == name);
        check(Has(null, "新規フォルダー") && Has(directory, "新規ノート") && Has(row, "移動…") && Has(row, "複製") && Has(row, "削除…"),
            "Explorer menus distinguish the background, folders and notes");
        FileList.ScrollIntoView(directory);
        FileList.UpdateLayout();
        var folderItem = (ListViewItem)FileList.ContainerFromItem(directory);
        await Until(() => Task.FromResult(folderItem.IsLoaded && folderItem.ActualWidth > 0), "folder row");
        folderItem.Focus(FocusState.Keyboard);
        FrameworkElementAutomationPeer.CreatePeerForElement(folderItem).ShowContextMenu();
        Microsoft.UI.Xaml.Controls.Primitives.Popup? menu = null;
        await Until(() =>
        {
            menu = VisualTreeHelper.GetOpenPopupsForXamlRoot(XamlRoot).FirstOrDefault(p =>
                p.Child != null && Hear(p.Child).Any(item => item.Name == "エクスプローラーで表示"));
            return Task.FromResult(menu != null);
        }, "file tree context menu");
        var labels = Hear(menu!.Child).Select(item => item.Name).ToList();
        check(labels.Contains("新規ノート") && labels.Contains("空のフォルダーを削除…") && current?.Path == note.Path,
            "The requested folder supplies the context menu while a different note stays open");
        menu.IsOpen = false;
        await Navigate(() => RenameNote(other, "資料/改訂.md"));
        check(current?.Path == note.Path && Source() == note.Text && (await vault.Read("資料/改訂.md")).Text == other.Text,
            "Rename on a different row keeps the current editor");
        await Duplicate("資料/改訂.md");
        string copy = current!.Path;
        check(copy != "資料/改訂.md" && Source() == other.Text, "Duplicate opens a copy with the original text");
        await Navigate(() => MoveFolder("資料", "書庫"));
        check(current.Path == copy.Replace("資料/", "書庫/") && session.Tabs.Contains(current.Path), "Moving a folder follows its open tab");
        await ReturnToPrevious();
        check(current.Path == note.Path && forward.Count == 1, "Back remembers the moved copy");
        await Revisit(forward, back);
        string moved = current.Path;
        await CloseTab(moved);
        await ReopenTab();
        check(current.Path == moved && Source() == other.Text, "Reopen closed tab");
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(6, 8);
        FormatSelection("**");
        check(Snapshot() == "- [x] **記録** 🌸\n記録", "Bold wraps the selection as Markdown");
        FormatSelection("**");
        check(Snapshot() == note.Text, "A second bold command removes the markers");
        ShowFind(true);
        Replacement.Text = "観察";
        Locate(1);
        check(doc.Selection.StartPosition == note.Text.LastIndexOf("記録", StringComparison.Ordinal), "Next match crosses an emoji and a line ending");
        ReplaceMatches(true);
        check(Snapshot() == note.Text.Replace("記録", "観察"), "Replace all edits the native Markdown buffer");
        HideFind();
        doc.Undo();
        check(Snapshot() == note.Text, "One Undo restores every replacement");
        int at = note.Text.IndexOf('\n');
        doc.Selection.SetRange(at, at);
        check(ContinueList() && Snapshot() == "- [x] 記録 🌸\n- [ ] \n記録", "Enter continues completed tasks as unchecked tasks");
        check(ContinueList() && Snapshot() == "- [x] 記録 🌸\n\n記録", "Enter on an empty task ends the list");
        await Save();
        await ToggleBookmark(note.Path);
        check(bookmarks.Contains(note.Path) && Has(new Row(note.Path, ""), "ブックマークを解除"),
            "Bookmark action updates the file menu");
        await DailyNote();
        var today = current!.Path;
        Insert("今日の予定");
        await DailyNote();
        check(current.Path == today && Source() == "今日の予定", "Opening today's note twice keeps the first entry");
    }
}
