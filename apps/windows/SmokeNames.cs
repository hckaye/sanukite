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

    private async Task<Grid> SettingsPage()
    {
        await Until(() => Task.FromResult(settingsWindow?.Content is Grid { ActualWidth: > 0 }), "Settings window");
        return (Grid)settingsWindow!.Content;
    }

    private async Task CheckAiPanel(Func<string, Task<ContentDialog>> opened, Func<DependencyObject, IEnumerable<DependencyObject>> inside, Action<bool, string> check)
    {
        static void Invoke(Button button) => ((IInvokeProvider)new ButtonAutomationPeer(button)).Invoke();
        Button ActionOf(UIElement dialog, string title) => inside(dialog).OfType<Button>().First(b => b.Content as string == Tr(title));
        async Task Select(int index)
        {
            AgentProvider.SelectedIndex = index;
            await Until(() => Task.FromResult(AgentProvider.IsEnabled && AgentEffort.IsEnabled && Provider == Agents[index]
                && (index != 3 || EndpointButton.Visibility == Visibility.Visible && SendButton.IsEnabled)), "provider choices");
        }
        await Select(1);
        AgentModel.SelectedItem = "sonnet";
        await Until(() => Task.FromResult(SelectedModel == "sonnet" && AgentEffort.IsEnabled), "Claude model");
        AgentEffort.SelectedIndex = Array.IndexOf(efforts, "high") + 1;
        Prompt.Text = "下書き";
        await Select(2);
        check(AgentEffort.Visibility == Visibility.Collapsed && Prompt.Text == "下書き", "Gemini has no effort control and changing service keeps the unsent message");
        await Select(1);
        check(SelectedModel == "sonnet" && SelectedEffort == "high", "The model and effort follow the provider");

        using var server = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, 0);
        server.Start();
        var endpoint = $"http://{server.LocalEndpoint}/custom/v1";
        async Task<string> Reply(string payload)
        {
            using var client = await server.AcceptTcpClientAsync().WaitAsync(TimeSpan.FromSeconds(10));
            using var stream = client.GetStream();
            using var reader = new StreamReader(stream, System.Text.Encoding.ASCII);
            var path = await reader.ReadLineAsync();
            int length = 0;
            bool auth = false;
            while (await reader.ReadLineAsync() is { Length: > 0 } line)
            {
                if (line.StartsWith("content-length:", StringComparison.OrdinalIgnoreCase)) length = int.Parse(line.Split(':')[1]);
                if (line.Equals("authorization: Bearer local-test-key", StringComparison.OrdinalIgnoreCase)) auth = true;
            }
            var body = new char[length];
            if (length != 0) await reader.ReadBlockAsync(body);
            var bytes = System.Text.Encoding.UTF8.GetBytes(payload);
            await stream.WriteAsync(System.Text.Encoding.ASCII.GetBytes($"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {bytes.Length}\r\nConnection: close\r\n\r\n"));
            await stream.WriteAsync(bytes);
            check(auth, "An explicitly configured API key is sent to the test server");
            return path + "\n" + new string(body);
        }
        check(EndpointButton.Visibility == Visibility.Visible && EndpointButton.IsEnabled, "AI settings are available before switching providers");
        await ToggleAgent();
        var setup = Settings();
        var dialog = await SettingsPage();
        await ConfigureEndpoint();
        check(!dialogOpen && dialog == settingsWindow?.Content, "The panel opens the AI section in the existing settings window");
        T Field<T>(string key) where T : DependencyObject => inside(dialog).OfType<T>()
            .First(n => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(n) == Tr(key));
        var address = Field<TextBox>("Endpoint URL");
        var key = Field<PasswordBox>("API key (optional)");
        dialog.UpdateLayout();
        check(address.ActualWidth > 0, "OpenAI-compatible API is visible from AI settings");
        var model = Field<ComboBox>("Model ID");
        address.Text = endpoint + "/responses";
        await Until(() => Task.FromResult(Field<ComboBox>("API type").SelectedIndex == 1), "infer Responses from URL");
        key.Password = "old";
        address.Text = endpoint + "/chat/completions";
        await Until(() => Task.FromResult(key.Password == "" && Field<ComboBox>("API type").SelectedIndex == 0), "clear the previous endpoint key");
        check(!server.Pending(), "Setting an endpoint does not initiate a request");
        key.Password = "local-test-key";
        var get = Reply("""{"data":[{"id":"local/one"},{"id":"local/two"}]}""");
        Invoke(ActionOf(dialog, "Fetch models"));
        check((await get).StartsWith("GET /custom/v1/models "), "Model discovery uses the configured base URL");
        await Until(() => Task.FromResult(model.Items.Count == 2 && model.IsEnabled), "two API models");
        model.IsDropDownOpen = false;
        model.SelectedIndex = 1;
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1") await CaptureFixture("endpoint", dialog);
        Invoke(ActionOf(dialog, "Save"));
        await setup.WaitAsync(TimeSpan.FromSeconds(15));
        check(AgentPane.Visibility == Visibility.Visible && UsesApi && !File.Exists(Preferences.ApiKeyFile) &&
            SelectedModel == "local/two" && AgentModel.SelectedItem as string == SelectedModel &&
            !System.Text.Json.JsonSerializer.Serialize(prefs, WireJson.Default.Preferences).Contains("local-test-key"),
            "The selected model reaches the panel and the key stays out of session settings");
        AgentEffort.SelectedIndex = Array.IndexOf(efforts, "high") + 1;
        var post = Reply("""{"choices":[{"message":{"content":"接続確認"}}]}""");
        var sendingTest = SendPrompt();
        var confirmation = await opened(Tr("Send to {0}", AgentProvider.SelectedItem));
        Invoke(ActionOf(confirmation, "Send"));
        await sendingTest;
        string sent = await post;
        check(sent.StartsWith("POST /custom/v1/chat/completions ") && sent.Contains("\"model\":\"local/two\"")
            && sent.Contains("\"reasoning_effort\":\"high\""), "The selected API model and effort reach the endpoint");
        await Until(() => Task.FromResult(finished != null), "local API answer");
        check(answer?.Text == "接続確認" && conversation != null, "The API reply is available for review");
        await ClearChat();

        async Task KeepKey(bool keep)
        {
            var saving = ConfigureEndpoint();
            var root = await SettingsPage();
            var remember = inside(root).OfType<CheckBox>().Single(box => box.Content as string == Tr("Save API key on this PC"));
            check(remember.IsChecked == !keep, "Key storage choice is restored");
            remember.IsChecked = keep;
            Invoke(ActionOf(root, "Save"));
            await saving.WaitAsync(TimeSpan.FromSeconds(15));
        }
        await KeepKey(true);
        await Select(0);
        await Select(3);
        check(apiKey == "local-test-key" && SelectedModel == "local/two" &&
            !System.Text.Encoding.UTF8.GetString(File.ReadAllBytes(Preferences.ApiKeyFile)).Contains(apiKey),
            "Only the opted-in key returns from Windows protected storage");
        await KeepKey(false);
        check(!File.Exists(Preferences.ApiKeyFile), "Turning off key storage deletes the saved key");
        await Select(0);
        check(apiKey == "" && AgentModel.SelectedIndex == 0 && SelectedEffort == "", "API credentials and model stay with their provider");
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
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1")
            await CaptureFixture("ai", AgentPane);
        CheckNames("The window with the agent", this, check, "コマンド", "変更案と履歴", "プラグイン", "設定", "ノートを検索", "保管庫のファイル",
            "調べもの 000", "表示モード", "Markdown本文", Tr("Storage and sync"), "AIパネル", "AIサービス", "モデル", "推論量", "メッセージ", "送信");
        await CheckAiPanel(Opened, Inside, check);
        await ToggleAgent();
        await Dialog("コマンド", Palette, "絞り込み", "コマンド", "新規ノート");
        var settings = Settings();
        var options = await SettingsPage();
        CheckNames("設定", options, check, "外観", "文字サイズ", "設定フォルダーを開く", "保存");
        settingsWindow!.Close();
        await settings;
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

        async Task CheckPreferences(bool english)
        {
            var opening = Settings();
            var box = await SettingsPage();
            if (english && Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1")
                await CaptureFixture("settings", box);
            T Named<T>(string key) where T : DependencyObject =>
                Inside(box).OfType<T>().First(node => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(node) == Tr(key));
            var font = Named<ComboBox>("Text font");
            var language = Named<ComboBox>("Language");
            var size = Named<NumberBox>("Font size");
            var limitWidth = Named<ToggleSwitch>("Limit line width");
            check(limitWidth.IsOn == !english && (english ? double.IsPositiveInfinity(Editor.MaxWidth) : Editor.MaxWidth == 880),
                "Editor starts at full width and honors the optional line length limit");
            if (english) limitWidth.IsOn = true;
            else
            {
                var reset = Named<Button>(Tr("Reset {0}", Tr("Limit line width")));
                ((IInvokeProvider)new ButtonAutomationPeer(reset)).Invoke();
                await Until(() => Task.FromResult(!limitWidth.IsOn), "Reset removes the line length limit");
            }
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
            var apply = Inside(box).OfType<Button>().First(b => b.Content as string == Tr("Save"));
            ((IInvokeProvider)new ButtonAutomationPeer(apply)).Invoke();
            await opening;
            var label = Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(Query);
            check(label == (english ? "Search notes" : "ノートを検索") &&
                Editor.FontFamily.Source == (english ? "Arial" : Preferences.DefaultFont) && Editor.FontSize == (english ? 22 : 17),
                $"Changing language, font and size applies to the open workspace ({label}, {Editor.FontFamily.Source}, {Editor.FontSize})");
        }
        await CheckPreferences(true);
        await CheckPreferences(false);
        check(double.IsPositiveInfinity(Editor.MaxWidth), "Reset restores full editor width");
    }

    private async Task CheckExplorerMoves(Note note, Row directory, Action<bool, string> check)
    {
        Row Entry(string path) => visibleRows.Single(r => r.Path == path);
        var source = FileList.ItemsSource;
        FileList.SelectedItem = directory;
        var item = FileList.ContainerFromItem(directory);
        await Refresh();
        check(ReferenceEquals(source, FileList.ItemsSource) && ReferenceEquals(item, FileList.ContainerFromItem(directory))
            && ReferenceEquals(directory, FileList.SelectedItem), "Refreshing the same tree keeps the selected folder and its container");

        async Task Move(string path, Row? target)
        {
            var row = Entry(path);
            Windows.Foundation.Point point = default;
            if (target != null)
            {
                FileList.ScrollIntoView(target);
                FileList.UpdateLayout();
                await Until(() => Task.FromResult(FileList.ContainerFromItem(target) is ListViewItem
                    { IsLoaded: true, ActualHeight: > 0, AllowDrop: true, ContentTemplateRoot: Grid }), "realized folder drop target");
                var hit = (ListViewItem)FileList.ContainerFromItem(target);
                point = hit.TransformToVisual(FileList).TransformPoint(new(2, hit.ActualHeight / 2));
            }
            check(DropTarget(row, target == null, point, out var to, out var zone) &&
                to == (target?.Path ?? "") && zone != null && (target != null || zone == TreeHeader),
                $"A drop on {target?.Path ?? "the tree header"} resolves the destination");
            dragged = row;
            HighlightDrop(zone);
            check(dropHighlight == zone, "The destination is highlighted");
            check(!DropMove(row, false, new(-1, -1)) && dragged == row,
                "An invalid pointer release leaves the native drop available");
            check(DropMove(row, target == null, point) && dragged == null && dropHighlight == null,
                "A valid drop finishes the drag once");
            await Until(() => Task.FromResult(!navigating), "tree move");
            var moved = Entry(JoinPath(to, Path.GetFileName(path)));
            check(FileList.SelectedItem is Row selected && selected.Path == moved.Path && !CanMoveInto(moved, to),
                "The moved row stays selected and cannot move to the same parent");
        }

        await Move(note.Path, directory);
        check(current?.Path == "資料/文書.md" && session.Tabs.Contains(current.Path) && Source() == note.Text,
            "A drop into an expanded folder follows the open note");
        await Move("資料/文書.md", null);
        check(current?.Path == note.Path && (await vault.Read(note.Path)).Text == note.Text,
            "The tree header moves a note back to the vault root");

        await vault.Run("createFolder", new() { ["path"] = "仕分け" });
        await Refresh();
        await Move(note.Path, Entry("仕分け"));
        await Move("仕分け/文書.md", null);
        check(current?.Path == note.Path && Entry("仕分け").IsFolder,
            "A note can move into an empty folder and straight back out");
        SelectRow(Entry(directory.Path));
        var collapsed = Entry(directory.Path);
        check(collapsed.Closed, "The drop target is collapsed");
        await Move("仕分け", collapsed);
        await Refresh();
        check((FileList.SelectedItem as Row)?.Path == "資料/仕分け" && Entry("資料/仕分け").IsFolder && !Entry(directory.Path).Closed &&
            !CanMoveInto(directory, "資料/仕分け") && !CanMoveInto(directory, directory.Path),
            "A folder drop reveals the destination and rejects cycles");
        await Move("資料/仕分け", null);
        await vault.Run("deleteFolder", new() { ["path"] = "仕分け" });
        await Refresh();
        check(current?.Path == note.Path && Source() == note.Text, "Moving a different folder keeps the current note");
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
        var rows = (IEnumerable<Row>)FileList.ItemsSource;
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
        await CheckExplorerMoves(note, directory, check);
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
