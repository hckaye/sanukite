using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.System;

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

    // A folder that is not there holds back no other value of the settings, and its field says so.
    private async Task CheckOptions(Action<bool, string> check)
    {
        var before = await vault.Call<NoteOptions>("noteOptions");
        var edits = new OptionEdits(before) { Wanted = new("ない場所", "", "", "YYYYMMDD") };
        check(await KeepOptions(vault, edits) && edits.Refused is { Count: 1 } && edits.Refused["Daily notes folder"] == "フォルダーが見つかりません。" &&
            await vault.Call<NoteOptions>("noteOptions") is { DailyFolder: var kept, DateFormat: "YYYYMMDD" } && kept == before.DailyFolder,
            "A wrong folder is refused by name, and the other values are kept");
        check(await KeepOptions(vault, edits) && edits.Refused.Count == 1, "A refused value is sent again");
        string folder = Directory.CreateDirectory(Path.Combine(vault.Root, "消える場所")).FullName;
        edits.Wanted = edits.Wanted with { DailyFolder = "消える場所" };
        check(await KeepOptions(vault, edits) && edits.Refused.Count == 0 && edits.Kept == edits.Wanted, "The right folder is taken");
        Directory.Delete(folder);

        var opening = ShowSettings("Daily notes and templates");
        var page = await SettingsPage();
        T Named<T>(string name) where T : DependencyObject =>
            Inside(page).OfType<T>().First(node => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(node) == name);
        var field = Named<AutoSuggestBox>(Tr("Daily notes folder"));
        Named<ComboBox>(Tr("Date format")).SelectedIndex = 0;
        await Until(() => Task.FromResult(!savingSettings && field.Description is "フォルダーが見つかりません。"), "The field of the folder that is gone says so");
        ((IInvokeProvider)new ButtonAutomationPeer(Named<Button>(Tr("Reset {0}", Tr("Daily notes folder"))))).Invoke();
        await Until(async () => !savingSettings && field.Description == null &&
            await vault.Call<NoteOptions>("noteOptions") is { DailyFolder: "", DateFormat: "YYYY-MM-DD" }, "Another folder lets the values through");
        settingsWindow!.Close();
        await opening;
        edits = new(await vault.Call<NoteOptions>("noteOptions")) { Wanted = before };
        check(await KeepOptions(vault, edits) && edits.Kept == before, "The settings of the daily notes are as before");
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

    private static IEnumerable<DependencyObject> Inside(DependencyObject node) =>
        Enumerable.Range(0, VisualTreeHelper.GetChildrenCount(node))
            .Select(i => VisualTreeHelper.GetChild(node, i)).SelectMany(child => Inside(child).Prepend(child));

    private async Task<ContentDialog> Opened(string title)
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

    private async Task CheckSpoken(Action<bool, string> check)
    {
        async Task Dialog(string title, Func<Task> open, params string[] expected)
        {
            var running = open();
            var dialog = await Opened(title);
            CheckNames(title, dialog, check, expected);
            dialog.Hide();
            await running;
        }

        // The button that sends needs a command of the chosen service. The fixture stands in for it
        // on a computer without one.
        string search = Environment.GetEnvironmentVariable("PATH") ?? "";
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_AGENTS") is { Length: > 0 } agents)
            Environment.SetEnvironmentVariable("PATH", agents);
        try { await ToggleAgent(); }
        finally { Environment.SetEnvironmentVariable("PATH", search); }
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1")
            await CaptureFixture("ai", AgentPane);
        // The panel leaves room for a part of the list, which need not begin at the first note.
        if (visibleRows.FirstOrDefault(row => row.Path == "調べもの 000.md") is { } listed)
        {
            bool Heard() => Hear(FileList).Any(item => item.Keyboard && item.Name.StartsWith("調べもの 000", StringComparison.Ordinal));
            for (int turn = 0; turn < 40 && !Heard(); turn++)
            {
                FileList.ScrollIntoView(listed);
                FileList.UpdateLayout();
                await Task.Delay(50);
            }
            var place = FileList.ContainerFromItem(listed) as FrameworkElement;
            check(Heard(), $"The list reads the note out: {listed}, height {place?.ActualHeight} in {FileList.ActualHeight}, " +
                string.Join(", ", Hear(FileList).Take(14).Select(item => $"{item.Type} {item.Keyboard} \"{item.Name}\"")));
        }
        else check(false, $"The note is in the list ({Query.Text}, {displayedQuery}, {visibleRows.Count}: {string.Join(", ", visibleRows.Take(12).Select(row => row.Path))})");
        CheckNames("The window with the agent", this, check, "コマンド", "変更の提案", "設定", "ノートを検索", "保管庫のファイル",
            "調べもの 000", "表示モード", "Markdown 本文", Tr("Sync"), "AI パネル", "AI サービス", "モデル", "推論量", "メッセージ", "送信");
        await CheckAiPanel(Opened, Inside, check);
        await ToggleAgent();
        Query.Focus(FocusState.Keyboard);
        bool typing = Query.FocusState != FocusState.Unfocused;
        await Dialog("コマンド", Palette, "絞り込み", "コマンド", "新規ノート");
        check(!typing || HasFocus(Query), "The keyboard returns to its place after a dialog");
        var settings = Settings();
        var options = await SettingsPage();
        CheckNames("設定", options, check, "外観", "文字サイズ", "設定フォルダーを開く", "ヘルプ");
        await ShowSettings("Help");
        options.UpdateLayout();
        CheckNames("ヘルプ", options, check, "使い方", "キーボードショートカット", "使用しているソフトウェアのライセンス");
        var manual = Inside(options).OfType<Button>().Single(button => button.Content as string == "使い方");
        ((IInvokeProvider)new ButtonAutomationPeer(manual)).Invoke();
        await Until(() => Task.FromResult(launched == Manual), "The manual opens in the browser");
        await ShowSettings("Keyboard shortcuts");
        options.UpdateLayout();
        CheckNames("キーボードショートカット", options, check, "新規ノート");
        settingsWindow!.Close();
        await settings;
        await Dialog("名前を変更", () => { Rename(); return Task.CompletedTask; }, "ファイル名");
        await Until(() => Task.FromResult(!dialogOpen && !navigating), "The form for a new name closes");
        foreach (var (name, provider) in Providers)
            await Dialog(name, () => ConnectProvider(name, provider), "クライアント ID");

        // The form of a Server opens from the list of places to synchronize with.
        var connecting = SyncPanel();
        var places = await Opened("同期先を選択");
        CheckNames("同期先を選択", places, check, "同期先を選択", "この端末のみ", "Sanukite Server");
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
        await Dialog("変更を確認", () => ChooseChanges([proposal], false, true), "提案元", "ファイル", "読み上げ", "表示");
        await CountSuggestions();
        int waiting = ChangesCount.Value;
        check(waiting > 0 && ChangesCount.Visibility == Visibility.Visible &&
            Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(ChangesButton).Contains(waiting.ToString()),
            "The button of the suggested changes tells how many wait");
        await vault.Run("reject", new() { ["id"] = proposal.Id });
        await CountSuggestions();
        check(ChangesCount.Value == waiting - 1 && ChangesCount.Visibility == (waiting > 1 ? Visibility.Visible : Visibility.Collapsed),
            "A rejected change no longer counts");

        var commands = Commands();
        var graph = commands.Single(c => c.Id == "Graph");
        var shortcutsError = new TextBlock();
        var keyEditor = new ShortcutEditor(commands, prefs, shortcutsError);
        var shortcutButton = keyEditor.EditorFor(graph);
        keyEditor.Set(graph, shortcutButton, new KeyChord(VirtualKey.N, VirtualKeyModifiers.Control));
        check(!keyEditor.Customized(graph) && shortcutsError.Visibility == Visibility.Visible,
            "A shortcut already used for New note cannot replace another assignment");
        var alternate = new KeyChord(VirtualKey.G, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift);
        keyEditor.Set(graph, shortcutButton, alternate);
        prefs.KeyBindings = keyEditor.Changes;
        ConfigureShortcuts();
        check(new KeyChord((VirtualKey)191, VirtualKeyModifiers.Control) is { } slash && slash.CanAssign() && slash.Display() == "Ctrl+/" &&
            shortcuts[slash].Id == "Keyboard shortcuts", "Ctrl+/ shows the shortcuts");
        check(new[] { VirtualKey.B, VirtualKey.E, VirtualKey.J, VirtualKey.L, VirtualKey.R, VirtualKey.Number1, VirtualKey.Number5, (VirtualKey)187 }
            .All(key => StylesText(new(key, VirtualKeyModifiers.Control)) && !StylesText(new(key, VirtualKeyModifiers.None))) &&
            StylesText(new(VirtualKey.L, CtrlShift)) && !StylesText(new(VirtualKey.C, VirtualKeyModifiers.Control)) && !StylesText(new(VirtualKey.V, CtrlShift)),
            "The keys for rich text never reach the text control");
        check(KeyChord.Sign('@', '`') == "@" && KeyChord.Sign(':', ';') == ":" && KeyChord.Sign('-', '-') == "−" && KeyChord.Sign(0x80000060, '/') == "`" && KeyChord.Sign(0, ';') == ";",
            "A key is called by what it writes on the keyboard");
        check(Commands().Where(c => c.Key != VirtualKey.None).All(c => Get(c.Caption).EndsWith("  " + prefs.KeyBindings.GetValueOrDefault(c.Id, c.Default).Display())),
            "The label of every command names the key that works");
        check(shortcuts[alternate].Id == graph.Id && !shortcuts.ContainsKey(graph.Default) &&
            Tr("Graph    Ctrl+G").EndsWith("Ctrl+Shift+G"), "Rebinding updates the shortcut and the visible menu hint");
        keyEditor.Reset(graph, shortcutButton);
        ConfigureShortcuts();
        check(shortcuts.ContainsKey(graph.Default) && !shortcuts.ContainsKey(alternate) &&
            new ActionItem("Tools   /   Count", () => { }).Title == "Tools   /   Count", "Reset restores the binding and plugin labels keep the command name");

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
            var dateFormat = Named<ComboBox>("Date format");
            check(dateFormat.SelectedIndex == (english ? 0 : 1), "Daily note format persists for this vault");
            dateFormat.SelectedIndex = english ? 1 : 0;
            var limitWidth = Named<ToggleSwitch>("Limit line width");
            check(limitWidth.IsOn == !english && (english ? double.IsPositiveInfinity(Editor.MaxWidth) : Editor.MaxWidth == 880),
                "Editor starts at full width and honors the optional line length limit");
            var names = Named<ListView>("Settings sections");
            bool Whole(object item) => item is ListViewItem { Content: StackPanel { Children: [_, TextBlock { ActualWidth: > 0 } name] } } &&
                name.TransformToVisual(names).TransformPoint(new(name.ActualWidth, 0)).X <= names.ActualWidth - 4;
            check(names.Items.All(Whole), "The names of the sections of the settings are not cut");
            check(Named<ListView>("Settings sections").Items.Cast<ListViewItem>().Select(Microsoft.UI.Xaml.Automation.AutomationProperties.GetName)
                .SequenceEqual(new[] { "Appearance", "Editor", "Files and links", "Daily notes and templates", "Sync", "AI", "Keyboard shortcuts", "Help" }
                    .Select(key => Tr(key))), "The settings have the groups of the other clients");
            var wrap = Named<ToggleSwitch>("Wrap long lines");
            check(wrap.IsOn == english && Editor.TextWrapping == (english ? TextWrapping.Wrap : TextWrapping.NoWrap), "Long lines wrap until someone changes it");
            wrap.IsOn = !english;
            var delay = Named<ComboBox>("Auto-save delay");
            check(delay.SelectedIndex == (english ? 1 : 3) && prefs.AutoSaveDelay == (english ? 450 : 2000),
                "A delay of an earlier version stays and is shown as the nearest step");
            delay.SelectedIndex = english ? 3 : 0;
            var view = Named<ComboBox>("Default view");
            view.SelectedIndex = english ? 1 : 0;
            await Until(() => Task.FromResult(prefs.Mode == (english ? "source" : "live") && prefs.DefaultView == prefs.Mode), "Another default view shows at once");
            var spacing = Named<NumberBox>("Line spacing");
            string written = Source();
            bool undoable = Editor.TextDocument.CanUndo(), unsaved = dirty;
            spacing.Value = english ? 1.8 : Preferences.DefaultLineSpacing;
            await Until(() => Task.FromResult(Math.Abs(Editor.TextDocument.GetRange(0, 0).ParagraphFormat.LineSpacing - (english ? 1.2 : 1)) < 0.02),
                "Another distance between the lines");
            check(Source() == written && Editor.TextDocument.CanUndo() == undoable && (unsaved || !dirty), "The distance of the lines changes neither the text nor its steps of Undo");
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
            size.Value = english ? 22 : 17;
            await Until(() => Task.FromResult(Editor.FontSize == (english ? 22 : 17) && !savingSettings), "Settings apply without a button");
            if (english)
            {
                var background = box.Background;
                Named<ComboBox>("Theme").SelectedIndex = Shell.ActualTheme == ElementTheme.Dark ? 1 : 2;
                await Until(() => Task.FromResult(box.Background != background), "The settings take the colours of the new theme");
                check(box.ActualTheme == Shell.ActualTheme, "The theme changes in both windows");
                Named<ComboBox>("Theme").SelectedIndex = 0;
            }
            string saved = prefs.ApiEndpoint;
            if (english)
            {
                Named<TextBox>("Endpoint URL").Text = "http://localhost:9/v1";
                await Until(() => Task.FromResult(Named<ComboBox>("AI provider").SelectedIndex == 3), "An address chooses the API");
                Named<PasswordBox>("API key (optional)").Password = "half";
            }
            language.SelectedIndex = english ? 2 : 1;
            await Until(() => Task.FromResult(settingsWindow?.Content is Grid { ActualWidth: > 0 } next && next != box), "Settings in the new language");
            box = (Grid)settingsWindow!.Content;
            check(settingsWindow.Title.StartsWith(english ? "Settings" : "設定") && Named<NumberBox>("Font size").Value == (english ? 22 : 17),
                "The open settings change their language and keep the values");
            check(!english || Named<TextBox>("Endpoint URL").Text == "http://localhost:9/v1" && Named<PasswordBox>("API key (optional)").Password == "half" &&
                Named<ComboBox>("AI provider").SelectedIndex == 3 && prefs.ApiEndpoint == saved, "Another language keeps a connection that is not saved yet");
            settingsWindow.Close();
            await opening;
            var label = Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(Query);
            check(label == (english ? "Search notes" : "ノートを検索") &&
                Editor.FontFamily.Source == (english ? "Arial" : Preferences.DefaultFont) && Editor.FontSize == (english ? 22 : 17),
                $"Changing language, font and size applies to the open workspace ({label}, {Editor.FontFamily.Source}, {Editor.FontSize})");
        }
        var (mode, wait) = (prefs.Mode, prefs.AutoSaveDelay);
        prefs.AutoSaveDelay = 450;
        prefs.DefaultView = "live";
        await CheckPreferences(true);
        await CheckPreferences(false);
        await CheckOptions(check);
        prefs.AutoSaveDelay = wait;
        SelectMode(mode);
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
        await Refresh();
        check(EmptyList.Visibility == Visibility.Visible && FirstSteps.Visibility == Visibility.Visible && EmptyText.Text.StartsWith("右側に"),
            "An empty vault says what to do and offers the first steps");
        await CheckVaults(folder, check);
        await CheckSecondStart(check);
        await vault.Run("createFolder", new() { ["path"] = "資料" });
        var note = await vault.Save(new("文書.md", "- [x] 記録 🌸\n記録", ""));
        var other = await vault.Save(new("資料/下書き.md", "原文", ""));
        await Refresh();
        await Open(note.Path);
        var rows = (IEnumerable<Row>)FileList.ItemsSource;
        var directory = rows.Single(row => row.Path == "資料");
        var row = rows.Single(row => row.Path == other.Path);
        check(EmptyList.Visibility == Visibility.Collapsed, "The first steps leave with the first entry");
        bool Has(Row? item, string name) => FileMenu(item).Items.OfType<MenuFlyoutItem>().Any(entry => entry.Text == name);
        check(Has(null, "新規フォルダー") && Has(directory, "新規ノート") && Has(row, "移動…") && Has(row, "複製") && Has(row, "削除…"),
            "Explorer menus distinguish the background, folders and notes");
        FileList.ScrollIntoView(directory);
        FileList.UpdateLayout();
        var folderItem = (ListViewItem)FileList.ContainerFromItem(directory);
        await Until(() => Task.FromResult(folderItem.IsLoaded && folderItem.ActualWidth > 0), "folder row");
        var noteItem = (ListViewItem)FileList.ContainerFromItem(row);
        check(FrameworkElementAutomationPeer.CreatePeerForElement(folderItem).GetLevel() == 1 &&
            FrameworkElementAutomationPeer.CreatePeerForElement(noteItem).GetLevel() == 2 &&
            directory.ToString().EndsWith("開いたフォルダー") && (directory with { Closed = true }).ToString().EndsWith("閉じたフォルダー"),
            "The list tells how deep a row stands and whether a folder is open");
        var small = new FrameworkElement[] { Rail, NoteTools, EditingTools, StatusBar }.SelectMany(Inside)
            .OfType<Microsoft.UI.Xaml.Controls.Primitives.ButtonBase>()
            .Where(button => button is Button or CheckBox && button.ActualWidth > 0 && (button.ActualWidth < 32 || button.ActualHeight < 32))
            .Select(button => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(button)).ToArray();
        check(small.Length == 0 && folderItem.ActualHeight >= 32 && noteItem.ActualHeight >= 32,
            "Every button and every row is large enough to hit" + (small.Length == 0 ? "" : ", except " + string.Join(", ", small)));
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
        check(labels.Contains("新規ノート") && labels.Contains("削除…") && current?.Path == note.Path,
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
        await CheckLinks(check);
        await CheckPlaces(check);
        await CheckBlocks(check);
        await CheckLooks(check);
        await CheckOutline(check);
        await CheckSteps(check);
        await CheckFolds(check);
        await CheckChanges(check);
        await CheckNaming(check);
        await CheckUndo(check);
        await CheckFolders(check);
        await CheckPasting(check);
        await CheckPresses(check);
        await CheckPast(check);
        await CheckVersions(check);
        await CheckAttachments(folder, check);
        await CheckMeanwhile(folder, check);
        await CheckTags(check);
        await CheckRows(check);
        await CheckLongLines(check);
        await CheckPictures(check);
        await CheckLongPage(check);
        await CheckUnnamed(check);
        await CheckVanished(check);
        await CheckUnreadable(check);
        CheckSyncNotices(check);
        CheckMerges(check);
        await CheckSyncTimes(check);
        await CheckListed(check);
        await CheckSorting(check);
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(6, 8);
        Format("bold");
        check(Snapshot() == "- [x] **記録** 🌸\n記録" && doc.Selection.StartPosition == 8 && doc.Selection.EndPosition == 10,
            "Bold wraps the selection as Markdown");
        Format("bold");
        check(Snapshot() == note.Text, "A second bold command removes the markers");
        await CheckFormatting(note.Text, check);
        var (words, characters) = CountText("one, two\nthree 😀");
        check((words, characters) == (3, 15), $"The status bar counts words and characters: {words}, {characters}");
        ShowFind(true);
        Replacement.Text = "観察";
        Locate(1);
        check(doc.Selection.StartPosition == note.Text.LastIndexOf("記録", StringComparison.Ordinal), "Next match crosses an emoji and a line ending");
        ReplaceMatches(true);
        check(Snapshot() == note.Text.Replace("記録", "観察"), "Replace all edits the native Markdown buffer");
        HideFind();
        doc.Undo();
        check(Snapshot() == note.Text, "One Undo restores every replacement");
        ShowFind(true);
        WholeWords.IsChecked = true;
        Needle.Text = "記";
        Locate(0);
        check(!ReplaceAllButton.IsEnabled, "A word search skips part of a Japanese word");
        WholeWords.IsChecked = false;
        UseRegex.IsChecked = true;
        Needle.Text = "[";
        Locate(0);
        check(!ReplaceAllButton.IsEnabled && FindCount.Text == Tr("Invalid regex"), "Invalid patterns cannot replace text");
        Needle.Text = @"\[(.)\] (記録)";
        Replacement.Text = "$2 ($1)";
        ReplaceMatches(true);
        check(Snapshot() == "- 記録 (x) 🌸\n記録", "Regex replacement uses the selected capture groups");
        UseRegex.IsChecked = false;
        HideFind();
        doc.Undo();
        check(Snapshot() == note.Text, "Regex replacement is a single undo step");
        int at = note.Text.IndexOf('\n');
        doc.Selection.SetRange(at, at);
        check(ContinueList() && Snapshot() == "- [x] 記録 🌸\n- [ ] \n記録", "Enter continues completed tasks as unchecked tasks");
        check(ContinueList() && Snapshot() == "- [x] 記録 🌸\n\n\n記録", "Enter on an empty task ends the list and leaves a line empty");
        await Save();
        await ToggleBookmark(note.Path);
        check(bookmarks.Contains(note.Path) && Has(new Row(note.Path, ""), "ブックマークを解除"),
            "Bookmark action updates the file menu");
        await DailyNote();
        var today = current!.Path;
        Insert("今日の予定");
        await DailyNote();
        check(current.Path == today && Source() == "今日の予定", "Opening today's note twice keeps the first entry");
        await CheckOrganization(check);
        await CheckPages(folder, check);
    }

    private async Task CheckVaults(string folder, Action<bool, string> check)
    {
        static string Name(DependencyObject item) => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(item);
        prefs.Vaults.Add(new() { Root = Path.Combine(folder, "留守") });
        var list = ShowVaults();
        await Until(() => Task.FromResult(list.IsOpen), "The list of vaults opens");
        var lines = ((StackPanel)list.Content).Children;
        var names = lines.OfType<Grid>().SelectMany(line => line.Children).Select(Name).ToArray();
        check(names[0] == "作業、開いています" && names.Contains("active") && names.Contains("active を一覧から外す"),
            "The list shows the vaults by name and marks the open one");
        var absent = (Button)lines.OfType<Grid>().Single(line => Name(line.Children[0]).StartsWith("留守")).Children[0];
        await Until(() => Task.FromResult(Name(absent).Contains("見つかりません：")), "The list tells which vault is not there");
        check(absent.IsEnabled && lines.OfType<Grid>().All(line => ((Button)line.Children[0]).IsEnabled),
            "A vault that is not there can be tried again, and the keyboard never begins at a button that removes one");
        prefs.Vaults.RemoveAll(v => v.Root == Path.Combine(folder, "留守"));
        int count = lines.Count;
        var remove = lines.OfType<Grid>().SelectMany(line => line.Children).OfType<Button>().Single(b => Name(b) == "active を一覧から外す");
        ((IInvokeProvider)new ButtonAutomationPeer(remove)).Invoke();
        await Until(() => Task.FromResult(lines.Count == count - 1), "A vault leaves the list");
        list.Hide();
        var known = prefs.Vaults.Single(v => v.Root == folder);
        check(known.Hidden && Directory.Exists(folder), "A vault taken off the list keeps its files and its settings");
        known.Hidden = false;

        var making = NewVault();
        var dialog = await Opened("新しい保管庫");
        CheckNames("新しい保管庫", dialog, check, "名前", "場所");
        var create = Inside(dialog).OfType<Button>().Single(button => button.Content as string == "作成");
        var field = Inside(dialog).OfType<TextBox>().Single();
        field.Text = "作業";
        await Until(() => Task.FromResult(create.IsEnabled), "A name is there");
        ((IInvokeProvider)new ButtonAutomationPeer(create)).Invoke();
        await Until(() => Task.FromResult(Inside(dialog).OfType<TextBlock>().Any(line => line.Text.Contains("はすでにあります"))),
            "An existing folder is not made again");
        dialog.Hide();
        await making;
        check(vault.Root == Path.Combine(folder, "作業"), "The open vault stays");
    }

    private static async Task CheckSecondStart(Action<bool, string> check)
    {
        string name = "sanukite-smoke-" + Environment.ProcessId;
        var heard = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
        var first = Running.Claim(name);
        check(first != null && Running.Claim(name) == null, "Only one process has the settings");
        first!.Listen(folder => heard.TrySetResult(folder));
        bool handed = false;
        for (int i = 0; i < 10 && !handed; ++i) handed = await Running.HandOver(name, @"C:\資料 1");
        check(handed && await heard.Task.WaitAsync(TimeSpan.FromSeconds(5)) == @"C:\資料 1", "A second start hands its folder to the first");
        first.Dispose();
        using var next = Running.Claim(name);
        check(next != null, "The next start does not wait for an app that has closed");
    }

    private async Task CheckUndo(Action<bool, string> check)
    {
        void Undo() => ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
        var note = await vault.Save(new("取り消し.md", "残す文章", ""));
        await Refresh();
        await Open(note.Path);
        await Navigate(() => RenameNote(current!, "改名.md"));
        check(Notice.IsOpen && Notice.Message == "名前を「改名」に変えました。" && leaving.IsEnabled, "A renamed note offers its old name");
        Undo();
        await Until(() => Task.FromResult(!navigating && current?.Path == note.Path), "Undo gives a note its name back");
        await Navigate(() => MoveInto(new Row(note.Path, ""), "書庫"));
        check(Notice.Message == "「書庫」に移動しました。" && current?.Path == "書庫/取り消し.md", "A moved note says where it went");
        Undo();
        await Until(() => Task.FromResult(!navigating && current?.Path == note.Path), "Undo brings a note back to its folder");

        var linking = await vault.Save(new("取り消しへ.md", "[[取り消し]]", ""));
        async Task<string> Linked() => (await vault.Read(linking.Path)).Text;
        async Task<int> Waiting() => (await vault.Call<Proposal[]>("proposals")).Count(item => item.Path == linking.Path);
        await Navigate(() => RenameNote(current!, "別の名前.md"));
        check(!dialogOpen && await Linked() == "[[別の名前]]" && await Waiting() == 0 && Notice is { Severity: InfoBarSeverity.Informational, Content: null } &&
            Notice.Message == "「別の名前」の名前を変え、1件のノートのリンクを直しました。", "The links follow a new name without a question");
        Undo();
        await Until(async () => !navigating && current?.Path == note.Path && await Linked() == "[[取り消し]]", "Undo takes the links back too");
        await CheckLinksMoved(note, linking, check);
        var deleting = FromTree(() => DeleteEntry(new Row(note.Path, "")));
        var dialog = await Opened("ノートを削除");
        check(dialog.DefaultButton == ContentDialogButton.Primary && Inside(dialog).OfType<TextBlock>().Any(line =>
            line.Text == "「取り消し」を削除しますか？\n1件のノートがリンクしています。\n\n「削除したノートを復元」で元に戻せます。" && !line.IsTextSelectionEnabled),
            "The question before a deletion says what links to the note and how it comes back");
        ((IInvokeProvider)new ButtonAutomationPeer(Inside(dialog).OfType<Button>().Single(b => b.Content as string == "削除"))).Invoke();
        await deleting;
        check(!File.Exists(Path.Combine(vault.Root, note.Path)) && current?.Path != note.Path && justDeleted &&
            Notice.Message == "「取り消し」を削除しました。", "A deleted note is offered back, and the Delete key waits for another choice");
        justDeleted = false;
        Undo();
        await Until(() => Task.FromResult(!navigating && current?.Path == note.Path), "Undo restores a deleted note");
        check(Source() == note.Text && File.Exists(Path.Combine(vault.Root, note.Path)), "The restored note has its text");
        await vault.Run("delete", new() { ["path"] = linking.Path, ["version"] = (await vault.Read(linking.Path)).Version });
        Message("失敗", InfoBarSeverity.Error);
        check(!leaving.IsEnabled && Notice.ActionButton == null, "A problem stays until it is closed");
        Notice.IsOpen = false;
    }

    private async Task CheckPast(Action<bool, string> check)
    {
        const string text = "一行目 🌸\n二行目\n";
        var note = await vault.Save(new("履歴.md", text, ""));
        var other = await vault.Save(new("履歴の隣.md", "隣", ""));
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(text.IndexOf('\n'), text.IndexOf('\n'));
        Insert("\n間の行");
        doc.Selection.SetRange(Source().Length, Source().Length);
        Insert("終わり");
        string all = Source();
        doc.Undo();
        string some = Source();
        await Task.Yield();
        await Save();
        await Open(other.Path);
        check(!doc.CanUndo() && !doc.CanRedo(), "Another tab does not take over the steps of Undo");
        await Open(note.Path);
        check(Source() == some && !dirty && doc.CanUndo() && doc.CanRedo(), "The steps of Undo come back with their tab");
        doc.Redo();
        check(Source() == all, "Redo works in a tab that was left");
        while (doc.CanUndo()) doc.Undo();
        check(Source() == text, "Undo goes back to the text that the tab opened with");
        await Task.Yield();
        await Save();
        await Open(other.Path);
        await vault.Save((await vault.Read(note.Path)) with { Text = "外で変更" });
        await Open(note.Path);
        check(Source() == "外で変更" && !doc.CanUndo() && !doc.CanRedo(), "A file that changed in the meantime starts without steps");
        await CloseTab(other.Path);
        check(pasts.Count == 0 || pasts.All(past => past.Path != other.Path), "A closed tab keeps no steps");
    }

    // The open note cannot be saved: another program changed its file.
    private async Task CheckUnsaved(string folder, Action<bool, string> check)
    {
        static void Press(object? button) => ((IInvokeProvider)new ButtonAutomationPeer((Button)button!)).Invoke();
        async Task<bool> Kept(string at, string words) =>
            (await vault.Call<Revision[]>("drafts")).Any(d => d.Path == at && d.Text == words);
        string text = Source(), path = current!.Path;
        await SaveOrTell(finished: false);
        check(Notice.Severity == InfoBarSeverity.Error && Notice.ActionButton is Button { Content: "別のノートに保存…" } && State.Text == "保存できません",
            "A failed save says why and offers another note");
        bool went = false;
        await Navigate(() => { went = true; return Task.CompletedTask; });
        check(went && !dialogOpen && dirty && Source() == text && await Kept(path, text) && Notice.ActionButton is Button { Content: "確認" } &&
            Notice.Message.StartsWith("保存できませんでした：") && Notice.Message.EndsWith("「下書きと履歴」から戻せます。"),
            "A note that cannot be saved keeps its draft and holds nobody");

        var goal = await vault.Save(new("行き先.md", "# 行き先", ""));
        int number = 0;
        async Task Leave(string way, Func<Task> go)
        {
            string from = $"書きかけ {++number}.md";
            var note = await vault.Save(new(from, "初め", ""));
            await Open(goal.Path);
            await Open(from);
            await vault.Save(note with { Text = "外" });
            Insert("続き");
            await Task.Yield();
            string words = Source();
            Notice.IsOpen = false;
            await go();
            await Until(() => Task.FromResult(!navigating && Notice.IsOpen), $"The notice after leaving by {way}");
            check(current?.Path != from && !dialogOpen && !dirty && await Kept(from, words) &&
                Notice.Severity == InfoBarSeverity.Error && Notice.ActionButton is Button { Content: "確認" }, $"Unsaved text holds nobody: {way}");
        }
        await Leave("the list", () => { SelectRow(new Row(goal.Path, "行き先")); return Task.CompletedTask; });
        await Leave("a tab", () => OpenTab(goal.Path));
        await Leave("a link", () => Follow("行き先"));
        await Leave("back", ReturnToPrevious);
        await Leave("a new note", () => CreateNote(""));
        await Leave("closing its tab", () => CloseTab(current!.Path));
        Press(Notice.ActionButton);
        var drafts = await Opened("下書きと履歴");
        CheckNames("下書きと履歴", drafts, check, "下書きと履歴");
        drafts.Hide();
        await Until(() => Task.FromResult(!navigating && !dialogOpen), "The drafts close");

        var again = await vault.Save(new("書き直し.md", "初め", ""));
        await Open(again.Path);
        await vault.Save(again with { Text = "外" });
        Insert("続き");
        await Task.Yield();
        (text, path) = (Source(), again.Path);
        await SaveOrTell(finished: false);
        await SaveAsAnother();
        check(!dirty && current.Path != path && Source() == text && !await Kept(path, text),
            "The text becomes a note of its own, and its draft leaves");
        WriteNew(folder, "退避.md", "一");
        WriteNew(folder, "退避.md", "二");
        check(File.ReadAllText(Path.Combine(folder, "退避.md")) == "一" && File.ReadAllText(Path.Combine(folder, "退避 2.md")) == "二",
            "Text saved to a folder replaces no file");
    }

    private async Task CheckVersions(Action<bool, string> check)
    {
        string old = "# 版\n\n" + string.Concat(Enumerable.Repeat("最初に書いた文章。", 12)), text = "# 版\n\n書き直した文章";
        var note = await vault.Save(new("版.md", old, ""));
        note = await vault.Save(note with { Text = text });
        await Open(note.Path);
        var browsing = Versions();
        var dialog = await Opened("下書きと履歴");
        var back = Inside(dialog).OfType<Button>().Single(button => button.Content as string == "この版に戻す");
        await Until(() => Task.FromResult(back.IsEnabled), "The first version is compared");
        CheckNames("下書きと履歴", dialog, check, "下書きと履歴", "表示", "この版に戻す", "別のノートに保存");
        bool Compared()
        {
            var lines = Inside(dialog).OfType<TextBlock>().Select(line => line.Text).ToArray();
            return lines.Contains("− 書き直した文章") && lines.Any(line => line.StartsWith("+ 最初に書いた文章。"));
        }
        await Until(() => Task.FromResult(Compared()), "The differences to an earlier version have marks beside their colours");
        ((IInvokeProvider)new ButtonAutomationPeer(back)).Invoke();
        await browsing;
        check(Source() == old && (await vault.Read(note.Path)).Text == old && Notice.Message == "以前の版に戻しました。", "Return to an earlier version in place");
        ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
        await Until(() => Task.FromResult(!navigating && Source() == text), "Undo takes the newer text back");

        var item = await vault.Call<Proposal>("command", new() {
            ["path"] = (await vault.Save(new("提案.md", "・ 観察\n終わり", ""))).Path, ["version"] = (await vault.Read("提案.md")).Version,
            ["start"] = 0, ["end"] = TextMap.ByteAt("・ 観察", 4), ["command"] = "markdownList" });
        var choosing = ChooseChanges([item], false, false);
        var review = await Opened("変更を確認");
        await Until(() => Task.FromResult(Inside(review).OfType<TextBlock>().Any(line => line.Text == "+ - 観察")), "A proposal shows its lines");
        check(Inside(review).OfType<TextBlock>().Any(line => line.Text == "− ・ 観察") && Inside(review).OfType<TextBlock>().Any(line => line.Text == "   終わり"),
            "A proposal is compared line by line");
        review.Hide();
        await choosing;
        await vault.Run("reject", new() { ["id"] = item.Id });
        await CheckDeciding(check);
    }

    // Suggestions are decided one after another, and one of a note that is gone says so.
    private async Task CheckDeciding(Action<bool, string> check)
    {
        async Task<Proposal> Suggest(string path)
        {
            var saved = await vault.Save(new(path, "・ 観察", ""));
            return await vault.Call<Proposal>("command", new() { ["path"] = path, ["version"] = saved.Version, ["start"] = 0,
                ["end"] = TextMap.ByteAt(saved.Text, saved.Text.Length), ["command"] = "markdownList" });
        }
        Proposal[] items = [await Suggest("提案 1.md"), await Suggest("提案 2.md"), await Suggest("提案 3.md")];
        check(NextOf(items, [items[0]])?.Id == items[1].Id && NextOf(items, [items[2]])?.Id == items[1].Id && NextOf(items, items) == null &&
            Others(items, [items[1]]).Length == 2, "After a suggestion comes the next one that is left");
        var deciding = Navigate(() => Review(items));
        var first = await Opened("変更を確認");
        CheckBox Box(ContentDialog dialog, string name) =>
            Inside(dialog).OfType<CheckBox>().Single(box => box.Content as string == name || box.Content is TextBlock { Text: var text } && text == name);
        await Until(() => Task.FromResult(Inside(first).OfType<CheckBox>().Count() == 4), "Every suggestion has its box");
        Box(first, "提案 2").IsChecked = true;
        check(Box(first, "この提案元をすべて選択").IsChecked == null && first.IsPrimaryButtonEnabled, "Some of them are chosen");
        ((IInvokeProvider)new ButtonAutomationPeer(Inside(first).OfType<Button>().Single(button => button.Content as string == first.PrimaryButtonText))).Invoke();
        await Until(() => Task.FromResult(openDialog is { } shown && shown != first && Inside(shown).OfType<CheckBox>().Count() == 3), "The others are shown after one is approved");
        var second = openDialog!;
        check(Box(second, "この提案元をすべて選択").IsChecked == false && !second.IsPrimaryButtonEnabled && Inside(second).OfType<ListView>().Single().SelectedIndex == 1 &&
            Inside(second).OfType<TextBlock>().Any(line => line.Text == "提案 2    承認済み"), "Nothing is chosen, and the next suggestion is shown with the word about the last");
        second.Hide();
        await deciding;
        check((await vault.Read("提案 2.md")).Text == items[1].After && Notice.Message == "承認済み", "The approved one can be taken back at the end");
        ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
        await Until(async () => !navigating && (await vault.Read("提案 2.md")).Text == items[1].Before, "Undo takes an approved suggestion back");

        Proposal[] more = [await Suggest("続き 1.md"), await Suggest("続き 2.md"), await Suggest("続き 3.md")];
        deciding = Navigate(() => Review(more));
        first = await Opened("変更を確認");
        await Until(() => Task.FromResult(Inside(first).OfType<CheckBox>().Count() == 4), "Every new suggestion has its box");
        Box(first, "続き 1").IsChecked = true;
        Box(first, "続き 2").IsChecked = true;
        ((IInvokeProvider)new ButtonAutomationPeer(Inside(first).OfType<Button>().Single(button => button.Content as string == first.PrimaryButtonText))).Invoke();
        await Until(() => Task.FromResult(openDialog is { } shown && shown != first && Inside(shown).OfType<TextBlock>().Any(line => line.Text == "完了 2件   保留 1件")),
            "The word about several says how many still wait");
        openDialog!.Hide();
        await deciding;
        ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
        await Until(async () => !navigating && (await vault.Read("続き 1.md")).Text == more[0].Before && (await vault.Read("続き 2.md")).Text == more[1].Before,
            "Undo takes both back");
        await vault.Run("reject", new() { ["id"] = more[2].Id });

        File.Delete(Path.Combine(vault.Root, "提案 3.md"));
        Outcome[] decided = [];
        await Navigate(async () => { decided = await ProcessChanges([items[2]], ReviewAction.Approve); });
        check(decided is [{ Success: false, Detail: "「提案 3」は削除されました。" }], "A suggestion for a note that is gone says so");
        foreach (var left in new[] { items[0], items[2] }) await vault.Run("reject", new() { ["id"] = left.Id });
        Notice.IsOpen = false;
    }

    private async Task CheckAttachments(string folder, Action<bool, string> check)
    {
        var note = await vault.Save(new("添付の確認.md", "絵：", ""));
        await Open(note.Path);
        Editor.TextDocument.Selection.SetRange(2, 2);
        string outside = Directory.CreateDirectory(Path.Combine(folder, "別の場所")).FullName, place = Path.Combine(outside, "報告.pdf");
        File.WriteAllText(place, "%PDF-1.7\n");
        await AttachAll([new("報告.pdf", place)]);
        File.WriteAllText(place, "%PDF-1.7\n%2\n");
        await AttachAll([new("報告.pdf", place), new("外.md", Path.Combine(outside, "外.md")), new("絵.png", null, Problem: "読めません。")]);
        check(Snapshot() == "絵：![[添付/報告.pdf]]![[添付/報告 2.pdf]]" && File.ReadAllText(Path.Combine(vault.Root, "添付/報告.pdf")) == "%PDF-1.7\n",
            "Another file of the same name gets a number");
        check(Notice.IsOpen && leaving.IsEnabled && Notice.Message.StartsWith("外.md: ") && Notice.Message.EndsWith("\n絵.png: 読めません。"),
            "Each file that cannot be attached is named with the reason, and the news leaves by itself");
        while (Editor.TextDocument.CanUndo()) Editor.TextDocument.Undo();
        await AttachAll([new("報告.pdf", Path.Combine(vault.Root, "添付", "報告.pdf")), new("版.md", Path.Combine(vault.Root, "版.md"))]);
        check(Snapshot().Contains("![[添付/報告.pdf]]\n[[./版]]"), "A file of the vault is linked where it is");
        await Save();

        // Tables and code that the links meet stay whole.
        const string one = "![[添付/報告.pdf]]", two = "![[添付/報告 2.pdf]]", grid = "| a | b |\n| --- | --- |\n| 甲 | 乙 |";
        List<Incoming> both = [.. new[] { "報告.pdf", "報告 2.pdf" }.Select(name => new Incoming(name, Path.Combine(vault.Root, "添付", name)))];
        var doc = Editor.TextDocument;
        async Task Write(string marked)
        {
            doc.GetRange(0, Source().Length).SetText(Microsoft.UI.Text.TextSetOptions.None, marked.Replace("^", ""));
            await Task.Yield();
            doc.Selection.SetRange(marked.IndexOf('^'), marked.IndexOf('^'));
        }
        bool Stands(string marked) => Source() == marked.Replace("^", "") && doc.Selection.StartPosition == marked.IndexOf('^') && doc.Selection.EndPosition == marked.IndexOf('^');
        foreach (var (before, after) in new[]
        {
            (grid.Replace("甲", "甲^") + "\n", grid.Replace("甲", $"甲 {one} {two}^") + "\n"),
            (grid + "^", $"{grid}\n\n{one}\n{two}^"),
            (grid + "\n^", $"{grid}\n\n{one}\n{two}^"),
            ("```\nx\n```^\n続き", $"```\nx\n```\n{one}\n{two}^\n続き")
        })
        {
            await Write(before);
            await AttachAll(both);
            check(Stands(after), $"Several files at: {before}");
            doc.Undo();
            check(Source() == before.Replace("^", ""), "The links are one step of Undo");
            await Task.Yield();
        }
        await Write(grid + "^\n終わり");
        DropLink(new Row("版.md", ""), grid.Length);
        check(Stands($"{grid}\n\n[[./版]]^\n終わり"), "A note of the list that is dropped on the end of a table stands below it");
        await Task.Yield();
        await Write(grid + "\n\n終わり^");
        PutLinks(one, 0, 0);
        check(Stands($"{grid.Replace("| a", $"| {one}a")}\n\n終わり^"), "A caret elsewhere stays at its words");
        await Task.Yield();

        // The clipboard of a test belongs to whoever uses the computer, so the package is read directly.
        byte[] pixel = Convert.FromBase64String("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=");
        using var stream = new Windows.Storage.Streams.InMemoryRandomAccessStream();
        using (var writer = new Windows.Storage.Streams.DataWriter(stream.GetOutputStreamAt(0)))
        {
            writer.WriteBytes(pixel);
            await writer.StoreAsync();
        }
        var package = new Windows.ApplicationModel.DataTransfer.DataPackage();
        package.SetBitmap(Windows.Storage.Streams.RandomAccessStreamReference.CreateFromStream(stream));
        check(Brings(package.GetView()), "A picture of the clipboard is taken");
        var picture = (await ReadIncoming(package.GetView())).Single();
        await AttachAll([picture]);
        check(picture.Name.StartsWith("画像 ") && Snapshot().Contains($"![[添付/{picture.Name}]]") &&
            File.ReadAllBytes(Path.Combine(vault.Root, "添付", picture.Name)).AsSpan().StartsWith(new byte[] { 0x89, 0x50, 0x4E, 0x47 }),
            "A pasted picture becomes a file and a link");
        package.SetText("表");
        check(!Brings(package.GetView()), "Text goes before a picture of the same text");
        await Save();
    }

    private async Task CheckSorting(Action<bool, string> check)
    {
        foreach (int number in new[] { 10, 2, 1 })
        {
            await vault.Save(new($"並び/{number}.md", "並べる", ""));
            File.SetLastWriteTimeUtc(Path.Combine(vault.Root, "並び", $"{number}.md"), new DateTime(2026, 1, number == 2 ? 20 : number, 0, 0, 0, DateTimeKind.Utc));
        }
        async Task Shows(FileOrder order, string expected)
        {
            SortBy(order);
            await Refresh();
            string Listed() => string.Join(" ", visibleRows.Where(row => row.Path.StartsWith("並び/")).Select(row => row.Title));
            // Another reading of the folder that began meanwhile brings the list a little later.
            await Until(() => Task.FromResult(Listed() == expected), $"The list in the order {order}");
            check(Sorting == order, $"The list in the order {order}");
        }
        await Shows(FileOrder.Descending, "10 2 1");
        await Shows(FileOrder.Modified, "2 10 1");
        await Shows(FileOrder.Name, "1 2 10");
        CollapseAll();
        check(visibleRows.All(row => !row.Path.Contains('/')), "Collapse all shows the top of the vault");
        ExpandAll();
        check(visibleRows.Count(row => row.Path.StartsWith("並び/")) == 3 && FileMenu(null).Items.OfType<MenuFlyoutItem>().Any(item => item.Text == "すべて展開"),
            "Expand all opens every folder");
    }

    private async Task CheckLinks(Action<bool, string> check)
    {
        const string text = "🌸 [頁](https://example.com/a) と https://example.org/b\n- [ ] 切符\n\n| 表 |\n|--|\n| https://example.net/c |\n";
        var note = await vault.Save(new("リンク.md", text, ""));
        await Open(note.Path);
        await Until(async () => { await Render(); return parsed != null && parsedAt == serial; }, "Parse the note with addresses");
        check(parsed!.Web.Select(w => text[w.Start..w.End]).SequenceEqual(["[頁](https://example.com/a)", "https://example.org/b", "https://example.net/c"]) &&
            text[parsed.Tables[0].Rows[1][0].Start..parsed.Tables[0].Rows[1][0].End].Trim() == "https://example.net/c",
            "The addresses of a note follow the text, also behind an emoji and in a table");
        await LinkAt(text.IndexOf('頁'))!();
        check(launched == "https://example.com/a" && LinkAt(0) == null && LinkAt(text.IndexOf('切')) == null, "A web link opens in the browser");
        Editor.TextDocument.Selection.SetRange(text.IndexOf("org", StringComparison.Ordinal), text.IndexOf("org", StringComparison.Ordinal));
        check(ActivateLine() && launched == "https://example.org/b", "Ctrl+Enter opens an address without Markdown");
        launched = null;
        int plain = text.IndexOf("\n\n", StringComparison.Ordinal) + 1;
        Editor.TextDocument.Selection.SetRange(plain, plain);
        check(!ActivateLine() && launched == null && Source() == text, "On a line without a link or a task it does nothing");
        await OpenWeb("file:///C:/Windows");
        check(launched == null, "No other kind of address leaves the note");

        string mode = prefs.Mode;
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial; }, "Reading view of the tasks");
        var links = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines)
            .OfType<Microsoft.UI.Xaml.Documents.Hyperlink>().ToArray();
        var box = links.Select(l => l.Inlines[0]).OfType<Microsoft.UI.Xaml.Documents.Run>().Single(run => run.Text == TaskMark("[ ]").Text);
        check(links.Length == 3, "The reading view has the web links and the box of the task");
        TickPreview(box, text.IndexOf("[ ]", StringComparison.Ordinal));
        check(Snapshot() == text.Replace("[ ]", "[x]") && dirty && box.Text == TaskMark("[x]").Text && previewState.Serial == serial,
            "A task can be ticked in the reading view, and the page stays as it is");
        await Save();
        check((await vault.Read(note.Path)).Text == text.Replace("[ ]", "[x]"), "The tick is saved");
        SelectMode(mode);
    }

    // Where the page stands after a jump, another view and writing at the end.
    private async Task CheckPlaces(Action<bool, string> check)
    {
        check(Moved("ab\ncd", "ab\nXcd", 4) == 5 && Moved("ab\ncd", "ab\nXcd", 0) == 0 && Moved("abcd", "ad", 2) == 1,
            "A place of the text follows what is written before it");
        var moved = MoveSpans([new("heading1", 10, 14), new("strong", 12, 14)], 10, "# あい", "# あいう");
        check(moved[0] is { Start: 10, End: 15 } && moved[1] is { Start: 12, End: 14 } &&
            MoveSpans([new("strong", 11, 13)], 10, "a**b", "Xa**b").Single() is { Start: 12, End: 14 },
            "The styles of a line follow the writing until the next parse");

        string text = "# 初め\n\n" + string.Concat(Enumerable.Range(1, 200).Select(i => $"{i} 行目の文章\n\n")) + "## 途中\n\n" +
            string.Concat(Enumerable.Range(201, 200).Select(i => $"{i} 行目の **文章**\n\n")) + "[[どこにもない先]] と [[文書]]";
        int heading = text.IndexOf("## 途中", StringComparison.Ordinal);
        var note = await vault.Save(new("長いノート.md", text, ""));
        string mode = prefs.Mode;
        SelectMode("live");
        await Open(note.Path);
        double Part(bool reading, int at) => PageView(reading) is { } page && LineOn(reading, page, at) is { } line ? line.Below / page.ViewportHeight : -1;
        bool High(bool reading, int at) => Part(reading, at) is > 0.04 and < 0.3;
        Jump(heading);
        await Until(() => Task.FromResult(High(false, heading) && holds[0] == null), "A jump shows its place near the top and leaves it there");
        Keep(false, new(heading, Aim.At, 0.4));
        await Until(() => Task.FromResult(holds[0] == null), "The page rests");
        double before = Scroller(Editor)!.VerticalOffset;
        Keep(false, new(heading, Aim.Show, 0.1));
        await Until(() => Task.FromResult(holds[0] == null), "The page rests again");
        check(Math.Abs(Scroller(Editor)!.VerticalOffset - before) < 1, "A place that can be seen well does not move the page");
        Jump(heading);
        await Until(() => Task.FromResult(High(false, heading) && holds[0] == null), "Back near the top");

        SelectMode("read");
        await Until(async () => { await Render(); return High(true, heading) && holds[1] == null; }, "The reading view opens at the same line");
        SelectMode("live");
        await Until(async () => { await Render(); return High(false, heading) && holds[0] == null; }, "The editor comes back to that line");
        await Open("文書.md");
        await Open(note.Path);
        await Until(async () => { await Render(); return High(false, heading) && holds[0] == null; }, "A tab comes back to its line");

        var doc = Editor.TextDocument;
        doc.Selection.SetRange(text.Length, text.Length);
        KeyPressed();
        FollowCaret();
        await Until(() => Task.FromResult(holds[0] == null), "The page follows the caret");
        var end = LineOn(false, PageView(false)!, text.Length)!.Value;
        double height = PageView(false)!.ViewportHeight + Editor.Padding.Bottom - UsualRoom;
        check(end.Below + end.Height * 2.5 <= height + 1, $"The line that is written keeps room below it ({end.Below}, {end.Height}, {height})");

        await Until(async () => { await Render(); return missing.SetEquals(["どこにもない先"]); }, "A link without a note is told from the others");
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of the links");
        check(previewLinks.Single(l => l.Target == "文書").Words.Foreground == Themed("JadeBrush") &&
            previewLinks.Single(l => l.Target == "どこにもない先").Words.Foreground == Themed("MutedBrush"), "A link that leads nowhere yet is muted");
        SelectMode("live");

        const string styled = "**太い** 文\n\n- [ ] **下** の行";
        var small = await vault.Save(new("字の形.md", styled, ""));
        await Open(small.Path);
        doc.Selection.SetRange(8, 8);
        await Until(async () => { await Render(); return parsedAt == serial && InlineStyles.Children.OfType<Grid>().Any(box => box.Tag is DrawnLine); }, "Live preview of a short note");
        check(activeViews.Count > 0 && !doc.CanUndo() && Source() == styled, "The line with the caret keeps its bold words and its source");
        Insert("字");
        syntax.Stop();
        FollowEdit();
        syntax.Stop();
        check(activeViews.Count > 0 && InlineStyles.Children.OfType<Grid>().Select(box => box.Tag).OfType<DrawnLine>().Single().Start ==
            Source().IndexOf("- [ ]", StringComparison.Ordinal), "The lines keep their look while someone writes");
        doc.Selection.SetRange(Source().Length, Source().Length);
        await Until(async () => { await Render(); return parsedAt == serial; }, "The parse of the changed line");
        DrawInline(Snapshot(), parsed!);
        check(InlineStyles.Children.OfType<Grid>().Any(box => box.Tag is not DrawnLine), "The box of a task stays drawn until the caret touches it");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();
        SelectMode(mode);
    }

    // Blocks that live preview draws over their lines.
    private async Task CheckBlocks(Action<bool, string> check)
    {
        const string text = "最初の行 $x^2$ と[^1]\n\n| 場所 | メモ |\n|:--|--:|\n| **北** | [[文書]]と `x` |\n| 南 |\n\n" +
            "> [!warning] 注意 **人**\n>\n> 本文\n\n- 点\n\n---\n\n```js\nlet x = 1\n```\n\n$$y$$\n\n[^1]: 脚注";
        var note = await vault.Save(new("ブロック.md", text, ""));
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        string mode = prefs.Mode;
        // Small letters, so that the whole note can be seen in any window.
        double size = prefs.FontSize;
        while (prefs.FontSize > 11) ResizeText(-1);
        Notice.IsOpen = false;
        SelectMode("live");
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(0, 0);
        Grid[] Boxes() => [.. InlineStyles.Children.OfType<Grid>().Where(box => box.Tag is DrawnLine)];
        DrawnLine? On(string words) => Boxes().Select(box => (DrawnLine)box.Tag).FirstOrDefault(line => line.Text.Contains(words));
        await Until(async () => { await Render(); return parsedAt == serial && On("場所") is DrawnTable; }, "Live preview draws a table");
        var piece = LivePieces(text, parsed!, At("> [!"), At("\n>\n"));
        check(piece.Select(p => p.Text).SequenceEqual(["注意 ", "人"]) && piece.All(p => p.Look is { Tone: "callout-orange", Bold: true, Muted: false }),
            "The title of a callout has its colour and no marks");
        string Words(string line) => string.Concat(LivePieces(text, parsed!, At(line), At(line) + line.Length).Select(p => p.Text));
        check(Words("- 点") == "• 点" && Words("> 本文") == "本文" && Words("```js") == "" && Words("let x = 1") == "let x = 1" &&
            Words("最初の行 $x^2$ と[^1]") == "最初の行 $x^2$ と1", "Bullets, quotes, fences and footnotes lose their marks, and a formula without a picture stays");

        var table = (DrawnTable)On("場所")!;
        var box = Boxes().Single(b => b.Tag == table);
        double tall = Letter(table.End - 1).Bottom - Letter(table.Start).Y;
        check(Math.Abs(box.Height - tall) < 0.5 && Math.Abs(table.Rows.Height * 3 + 1 - tall) < 0.5 && Math.Abs(table.Top - Letter(table.Start).Y) < 0.5,
            "A drawn table is as high as its source");
        Windows.Foundation.Point In(int row, double x) => new(x, (row + 0.5) * table.Rows.Height + 1);
        check(table.SourceAt(In(1, 5)) == At("**北**") + 5 && table.SourceAt(In(1, 9999)) == At("`x`") + 3 &&
            table.SourceAt(In(2, 5)) == At("| 南") + 3 && table.SourceAt(In(2, 9999)) <= table.End, "A click in a drawn table goes to the end of the cell");
        bool[] ways = [.. Enumerable.Range(0, 200).Select(i => WayIn(table, In(1, i * 3)) != null)];
        check(ways.Contains(true) && !ways[0] && ways.Count(way => way) < 60 && !Enumerable.Range(0, 200).Any(i => WayIn(table, In(0, i * 3)) != null),
            "Only the linked words of a drawn table lead somewhere");
        check(liveFrames.Count == 2 && LiveAreas.Children.Count == 2 && On("---") != null && On("let x") != null && On("本文") != null,
            "Live preview has the grounds of a callout and of code, and a rule");
        await Until(async () => { await Render(); return Boxes().Any(b => b.Children.OfType<Image>().Any()); }, "Live preview draws a display formula");
        check(InlineStyles.Children.OfType<Grid>().Any(b => b.Tag == null && b.Children.OfType<Image>().Any()),
            "A formula in the line of the caret stays drawn until the caret touches it");

        var grid = liveTables.Single().Grid;
        DrawInline(Snapshot(), parsed!);
        check(liveTables.Single().Grid == grid && Boxes().Count(b => b.Children.Contains(grid)) == 1, "A table that did not change is not made again");
        doc.Selection.SetRange(0, 0);
        Insert("字");
        syntax.Stop();
        FollowEdit();
        syntax.Stop();
        check(On("場所") is DrawnTable { Start: var moved } && moved == table.Start + 1 && Source()[moved] == '|' &&
            liveFrames.Select(frame => Source()[frame.Start..].Split('\n')[0]).SequenceEqual(["> [!warning] 注意 **人**", "```js"]),
            "Tables and grounds move along with the text");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        int cell = At("| 南") + 3;
        doc.Selection.SetRange(cell, cell);
        await Until(async () => { await Render(); return parsedAt == serial && On("場所") is not DrawnTable && liveTables.Count == 0; }, "A table shows its source while the caret is in it");
        doc.Selection.SetRange(At("$x^2$") + 2, At("$x^2$") + 2);
        await Until(async () => { await Render(); return parsedAt == serial && On("場所") is DrawnTable; }, "The table is drawn again after the caret has left it");
        check(!InlineStyles.Children.OfType<Grid>().Any(b => b.Tag == null && b.Children.OfType<Image>().Any()), "The caret opens a formula in a sentence");
        await Save();
        check(Snapshot() == text && !doc.CanUndo() && (await vault.Read(note.Path)).Text == text, "Drawing blocks changes neither the note nor its history");
        string wide = "| a | b |\n|--|--|\n| " + new string('長', 300) + " | x |\n\n文";
        await Open((await vault.Save(new("広い表.md", wide, ""))).Path);
        doc.Selection.SetRange(wide.Length, wide.Length);
        await Until(async () => { await Render(); return parsedAt == serial; }, "Parse of the wide table");
        DrawInline(Snapshot(), parsed!);
        check(liveTables.Count == 0 && On("| a | b |") is null, "A table that is wider than the page stays source");

        SelectMode("read");
        await Open(note.Path);
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewTables.Count == 1; }, "Reading view of the table");
        var cells = previewTables[0].Grid.Children.OfType<Border>().Select(b => (TextBlock)(b.Child is Grid pair ? pair.Children[^1] : b.Child)).ToArray();
        check(cells[2].Inlines is [Microsoft.UI.Xaml.Documents.Run { Text: "北", FontWeight.Weight: 700 }] &&
            cells[3].Inlines[0] is Microsoft.UI.Xaml.Documents.Hyperlink && cells[3].Inlines[1] is Microsoft.UI.Xaml.Documents.Run { Text: "と " } &&
            cells[3].Inlines.OfType<Microsoft.UI.Xaml.Documents.Hyperlink>().Count() == 1, "In a cell only the linked words are a link, and bold words stay bold");
        check(cells[3].Parent is Grid { Children: [Canvas { Children: [Border { ActualWidth: > 4 } code] }, _] } && code.Background == Themed(CodePen), "Code in a cell has its ground");
        while (prefs.FontSize < size) ResizeText(1);
        Notice.IsOpen = false;
        SelectMode(mode);
    }

    private async Task CheckNaming(Action<bool, string> check)
    {
        var naming = NewFolder("");
        var dialog = await Opened("新規フォルダー");
        var input = Inside(dialog).OfType<TextBox>().Single();
        var create = Inside(dialog).OfType<Button>().Single(button => button.Content as string == "作成");
        bool Says(string words) => Inside(dialog).OfType<TextBlock>().Any(line => line.Text == words && line.Visibility == Visibility.Visible);
        input.Text = "何?";
        await Until(() => Task.FromResult(!create.IsEnabled && Says("名前に「?」は使えません。")), "A name that cannot be used says why");
        input.Text = "資";
        input.Text = "書庫";
        await Until(() => Task.FromResult(!create.IsEnabled && Says("その名前は使用中です。")), "A name that is taken says so");
        check(input.Text == "書庫" && dialogOpen, "What was typed stays");
        input.Text = "新しい名前";
        await Until(() => Task.FromResult(create.IsEnabled && !Says("その名前は使用中です。")), "A name that can be used is accepted");
        dialog.Hide();
        await naming;
        await Until(() => Task.FromResult(!navigating), "The dialog closes");

        await Refresh();
        Query.Text = "行目の文章";
        await Search();
        check(TreeTitle.Text == "検索結果（1件）" && FileList.SelectedItem is Row { Found: "行目の文章", Title: "長いノート" }, "The list says how many it found and marks the words");
        Query.Text = "文";
        await Search();
        int count = FileList.Items.Count;
        FileList.SelectedIndex = 0;
        StepResult(1);
        check(count > 1 && FileList.SelectedIndex == 1 && Query.Text == "文", "The arrows choose a result while the words stay in the field");
        StepResult(-1);
        StepResult(-1);
        check(FileList.SelectedIndex == 0, "The first result is the first");
        Query.Text = "";
        await Search();
    }

    private async Task CheckFormatting(string text, Action<bool, string> check)
    {
        var doc = Editor.TextDocument;
        int below = text.IndexOf('\n') + 1;
        void Does(string action, int from, int to, string expected, string title)
        {
            doc.Selection.SetRange(from, to);
            check(Format(action) && Snapshot() == expected, title);
            doc.Undo();
            check(Snapshot() == text, title + ", and one Undo takes it back");
        }
        Does("heading2", below, below, "- [x] 記録 🌸\n## 記録", "A heading");
        Does("bullets", below + 1, below + 1, "- [x] 記録 🌸\n- 記録", "A bulleted list");
        Does("text", 8, 8, "記録 🌸\n記録", "A task becomes a paragraph");
        Does("quote", 0, text.Length, "> - [x] 記録 🌸\n> 記録", "Both lines of a selection become a quote");
        Does("codeblock", below, text.Length, "- [x] 記録 🌸\n```\n記録\n```", "A code block");
        Does("weblink", below, text.Length, "- [x] 記録 🌸\n[記録]()", "A web link around the selection");
        doc.Selection.SetRange(6, 6);
        check(Format("indent") && Snapshot() == text, "The first item of a list has nothing to stand under");
        doc.Selection.SetRange(below, below);
        string listed = "- [x] 記録 🌸\n- 記録";
        check(Format("bullets") && Snapshot() == listed && Format("indent") && Snapshot() == "- [x] 記録 🌸\n    - 記録", "Tab indents an item");
        doc.Undo();
        check(Snapshot() == listed, "Tab indents an item, and one Undo takes it back");
        doc.Undo();
        check(Snapshot() == text, "The list is a paragraph again");
        doc.Selection.SetRange(below, below);
        check(!Format("outdent") && Snapshot() == text, "Shift+Tab keeps its own meaning on a line without indentation");
        doc.Selection.SetRange(text.Length, text.Length);
        check(!ContinueList() && Snapshot() == text, "Enter on a line of prose is left to the text control");
        string broken = text.Insert(below - 1, "\n");
        async Task Breaks(Action act, string title)
        {
            doc.Selection.SetRange(below - 1, below - 1);
            act();
            await Until(() => Task.FromResult(Source() == broken && Snapshot() == broken), title);
            while (doc.CanUndo() && Source() != text) doc.Undo();
            await Until(() => Task.FromResult(Snapshot() == text), title + ", and Undo takes it back");
        }
        bool taken = false;
        await Breaks(() => taken = EditKey(new KeyChord(VirtualKey.Enter, VirtualKeyModifiers.Shift)), "Shift+Enter in a list is a plain line break");
        check(taken, "Shift+Enter never reaches the text control");
        await Breaks(() => doc.Selection.SetText(Microsoft.UI.Text.TextSetOptions.None, "\v"), "A line break inside a paragraph is one of the note");
        check(Block("前\n\n- a\n- b\n- c\n \n後", 7, 10) == (3, 14) && Block("a\n", 2, 2) == (0, 2) && Block("\n\n", 1, 1) == (1, 1),
            "Enter and Tab know the list around the line");
        double size = prefs.FontSize;
        ResizeText(1);
        check(Editor.FontSize == size + 1, "The text gets larger");
        ResizeText(0);
        check(Editor.FontSize == Preferences.DefaultFontSize, "The text gets its default size back");
        var keys = shortcuts.Where(pair => pair.Value.Id is "Heading 1" or "Bulleted list" or "Web link").Select(pair => pair.Key.Display());
        check(keys.Order().SequenceEqual(["Ctrl+Alt+1", "Ctrl+Shift+8", "Ctrl+Shift+K"]), "The formats have their shortcuts");
        string[] formats = FormatMenu().Items.OfType<MenuFlyoutItem>().Select(entry => entry.Text).ToArray();
        check(formats.Length == 16 && formats[0] == "太字" && formats.Contains("見出し 1"), "The menu of formats");
        doc.Selection.SetRange(6, 8);
    }

    private async Task CheckOrganization(Action<bool, string> check)
    {
        var (left, right, narrow) = (prefs.Left, prefs.Right, showNarrowRail);
        foreach (bool shown in new[] { true, false })
        {
            prefs.Left = shown;
            ToggleFocus();
            check(focused && Rail.Visibility == Visibility.Collapsed, "Focus mode hides the sidebar");
            ToggleLeft();
            check(!focused && Rail.Visibility == Visibility.Visible && prefs.Right == right, "The button of the sidebar shows it in focus mode");
        }
        (prefs.Left, showNarrowRail) = (left, narrow);
        Layout();
        static double Light(Brush brush)
        {
            var color = ((SolidColorBrush)brush).Color;
            static double Part(byte part) => part <= 10 ? part / 255d / 12.92 : Math.Pow((part / 255d + 0.055) / 1.055, 2.4);
            return 0.2126 * Part(color.R) + 0.7152 * Part(color.G) + 0.0722 * Part(color.B) + 0.05;
        }
        static double Contrast(Brush one, Brush other) => Math.Max(Light(one), Light(other)) / Math.Min(Light(one), Light(other));
        foreach (string shade in new[] { "Light", "Default" })
        {
            string[] faint = [.. new[] { "MutedBrush", "JadeBrush", "WarningBrush", "CodeCommentBrush", "CodeRemovedBrush" }
                .Where(key => Contrast(Toned(key, shade), Toned("PanelBrush", shade)) < 4.5),
                .. new[] { "SidebarMutedBrush", "SidebarDetailBrush" }.Where(key => Contrast(Toned(key, shade), Toned("SidebarBrush", shade)) < 4.5)];
            check(faint.Length == 0 && Contrast(Toned("SidebarDropBrush", shade), Toned("SidebarBrush", shade)) >= 3,
                $"The colours stand out from their ground, {shade}" + (faint.Length == 0 ? "" : ", except " + string.Join(", ", faint)));
        }
        State.Text = Tr("Cannot save");
        check(StateIcon.Glyph == "\uE7BA" && Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(SyncButton).EndsWith("保存できません"),
            "The state has a sign and stands in the name of its button");
        UpdateTitle();
        var original = session.Tabs.ToArray();
        MoveActiveTab(-1);
        check(session.Tabs.IndexOf(ActiveTab!) == original.Length - 2, "Move the active tab to the left");
        MoveActiveTab(1);
        check(session.Tabs.SequenceEqual(original), "Moving the tab back restores the original order");
        await SelectTab(1);
        check(ActiveTab == original[0], "Numbered tab switch");
        await SelectTab(9);
        check(ActiveTab == original[^1], "The last tab has its own shortcut");
        var entries = ((MenuFlyout)((StackPanel)Tabs.Children[0]).ContextFlyout).Items.OfType<MenuFlyoutItem>().Select(item => item.Text).ToArray();
        check(entries[0] == "タブを閉じる" && entries[1] == "他のタブを閉じる" && entries.Contains("タブを固定") && entries.Contains("リンクをコピー"), "The menu of a tab");
        TogglePin(original[0]);
        var names = Hear(Tabs).Select(item => item.Name).ToArray();
        check(names.Contains($"{NoteTitle(original[0])}、固定") && names.Contains($"{NoteTitle(original[^1])}、開いています") &&
            names.Contains($"「{NoteTitle(original[0])}」を閉じる"), "The tabs tell which one is open and which one is pinned");
        TabStrip.Width = 90;
        await Until(() => Task.FromResult(TabList.Visibility == Visibility.Visible), "Tabs that do not fit offer their list");
        var every = ListTabs();
        check(every.Items.Count == session.Tabs.Count && every.Items.OfType<RadioMenuFlyoutItem>().Single(item => item.IsChecked) is { } here &&
            session.Tabs[every.Items.IndexOf(here)] == ActiveTab, "The list has every open tab and marks the one in front");
        every.Hide();
        // There are as many tabs as the checks before have opened.
        TabStrip.Width = Tabs.ActualWidth + 10;
        await Until(() => Task.FromResult(TabList.Visibility == Visibility.Collapsed), "Tabs that fit need no list");
        TabStrip.Width = double.NaN;
        await CloseOthers(original[^1]);
        check(session.Tabs.SequenceEqual([original[0], original[^1]]), "Closing the other tabs keeps the pinned one");
        TogglePin(original[0]);
        await ReopenTab();
        check(session.Tabs.Count == 3, "A tab closed with the others comes back");
        var note = await vault.Save(new("旅行.md", "---\naliases: [家族のお出かけ]\n---\n[[文書]] 🌸 #旅/大阪\n- [ ] 切符を買う", ""));
        await Refresh();
        var opening = QuickOpen();
        var dialog = await Opened(Tr("Open note"));
        Inside(dialog).OfType<TextBox>().Single().Text = "家族";
        await Until(() => Task.FromResult(Inside(dialog).OfType<ListView>().Single().SelectedItem as string == note.Path),
            "Quick switcher matches aliases");
        check(Inside(dialog).OfType<ListView>().Single().Items.Last() as string == "「家族」を作成", "A name without a note can be made, below the notes that are alike");
        var select = Inside(dialog).OfType<Button>().Single(button => button.Content as string == Tr("Select"));
        ((IInvokeProvider)new ButtonAutomationPeer(select)).Invoke();
        await opening;
        check(current?.Path == note.Path && Snapshot() == note.Text, "Open a note by its alias");
        opening = QuickOpen();
        dialog = await Opened(Tr("Open note"));
        var switcher = Inside(dialog).OfType<ListView>().Single();
        check(switcher.Items.Count > 1 && switcher.Items[0] as string == back.Peek().Path, "The notes that were open last come first");
        Inside(dialog).OfType<TextBox>().Single().Text = "旅行";
        await Until(() => Task.FromResult(switcher.Items.FirstOrDefault() as string == note.Path), "A note by its name");
        check(!switcher.Items.Any(item => ((string)item).EndsWith("を作成")), "A name that has a note is not made again");
        Inside(dialog).OfType<TextBox>().Single().Text = "まだない名前";
        await Until(() => Task.FromResult(switcher.SelectedItem as string == "「まだない名前」を作成"), "A new name");
        ((IInvokeProvider)new ButtonAutomationPeer(Inside(dialog).OfType<Button>().Single(button => button.Content as string == Tr("Select")))).Invoke();
        await opening;
        check(current?.Path == "まだない名前.md", "The quick switcher makes a note with the typed name");
        await CloseTab(current!.Path);
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(note.Text.Length, note.Text.Length);
        string updated = await PropertyChange(vault, note.Text, "人数", "number", "3", null);
        ApplyPropertyChange(note.Text, updated);
        check(Snapshot() == updated && doc.Selection.StartPosition == updated.Length, "Property edits keep the cursor in the body");
        var fields = await vault.Call<NoteProperty[]>("properties", new() { ["text"] = Snapshot() });
        check(fields.Any(p => p.Name == "人数" && p.Kind == "number" && p.Value == "3"), "Read typed note properties");
        doc.Undo();
        ApplyPropertyChange(updated, updated + "stale");
        check(Snapshot() == note.Text, "One undo reverts the property and a stale form cannot apply");
        await Save();
        var tags = await vault.Call<TagCount[]>("tags");
        var results = await vault.Call<Match[]>("search", new() { ["query"] = "task-todo:切符 tag:#旅" });
        check(tags.Any(t => t.Tag == "旅" && t.Count == 1) && results.Length == 1 && results[0].Path == note.Path &&
            results[0].Selection(note.Text) == (note.Text.IndexOf("切符", StringComparison.Ordinal), 2),
            "Nested tags and task search select text after an emoji");
        await ShowGraph(true);
        Button? target = null;
        await Until(() =>
        {
            if (graphWindow?.Content is Grid panel)
                target = Inside(panel).OfType<Button>().FirstOrDefault(b => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == "文書");
            return Task.FromResult(target != null);
        }, "Local graph shows the linked note");
        check(Inside(graphWindow!.Content).OfType<Button>().Count(b => b.BorderThickness.Left == 2 &&
            Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == Tr("{0}, open now", "旅行")) == 1,
            "A ring and its name mark the open note in the graph");
        ((IInvokeProvider)new ButtonAutomationPeer(target!)).Invoke();
        await Until(() => Task.FromResult(!navigating && current?.Path == "文書.md"), "Open a linked note from the graph");
        var theme = (prefs.Theme, Shell.RequestedTheme);
        Shell.RequestedTheme = prefs.Theme = Shell.ActualTheme == ElementTheme.Dark ? ElementTheme.Light : ElementTheme.Dark;
        await Until(() => Task.FromResult(graphWindow?.Content is Grid { ActualTheme: var now } page && now == Shell.ActualTheme &&
            page.Background == Themed("CanvasBrush")), "An open graph follows the theme");
        (prefs.Theme, Shell.RequestedTheme) = theme;
        graphWindow!.Close();
        await ReturnToPrevious();
        await vault.Save(new("夏休み.md", "🌸 [[旅行]] 家族のお出かけ", ""));
        await UpdateBacklinks();
        var linking = References.Children.OfType<Button>().Single(b =>
            Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == "🌸 旅行 家族のお出かけ");
        ((IInvokeProvider)new ButtonAutomationPeer(linking)).Invoke();
        await Until(() => Task.FromResult(!navigating && current?.Path == "夏休み.md"), "Open a linking sentence");
        doc.Selection.GetText(Microsoft.UI.Text.TextGetOptions.None, out var link);
        check(link == "[[旅行]]", "Select the link inside its sentence");
        await ReturnToPrevious();
        await LoadMentions();
        var mention = MentionList.Children.OfType<Button>().Single();
        ((IInvokeProvider)new ButtonAutomationPeer(mention)).Invoke();
        await Until(() => Task.FromResult(!navigating && current?.Path == "夏休み.md"), "Open an unlinked mention");
        doc.Selection.GetText(Microsoft.UI.Text.TextGetOptions.None, out var selected);
        check(selected == "家族のお出かけ", "Select the alias in prose, skipping the preceding link and emoji");
    }
}
