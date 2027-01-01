using System.Security.AccessControl;
using System.Security.Principal;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // Explicit integration-test process. Use an isolated temporary vault and skip session persistence.
    internal static readonly bool IsSmoke = Environment.GetCommandLineArgs().Contains("--smoke");
    // The startup measurement with its window on the screen, where frames are drawn.
    internal static readonly bool MeasuresVisible = IsSmoke && Environment.GetEnvironmentVariable("SANUKITE_MEASURE_VISIBLE") == "1";

    private async void Smoke()
    {
        var output = new List<string>();
        int code = 1;
        void Check(bool value, string title)
        {
            if (!value) throw new InvalidOperationException(title);
            output.Add(title);
        }
        try
        {
            Check(Preferences.Home.StartsWith(Path.Combine(Path.GetTempPath(), "sanukite-settings-"), StringComparison.Ordinal) && WebData.StartsWith(Preferences.Home, StringComparison.Ordinal),
                "The test has settings of its own");
            // The window is hidden during the test. Its size follows the same limits as on the screen.
            Check(AppWindow.Size.Width == opened.Width && AppWindow.Size.Height == opened.Height,
                "The window opens with the size made for the screen");
            AppWindow.Resize(new(100, 100));
            var shrunk = AppWindow.Size;
            AppWindow.Resize(opened);
            Check(shrunk.Width == smallest.Width && shrunk.Height == smallest.Height && AppWindow.Size.Width == opened.Width &&
                AppWindow.Size.Height == opened.Height, "The window does not shrink below its smallest size");
            var screen = new Windows.Graphics.RectInt32(100, 0, 1000, 800);
            Check(OnScreen(new(300, 200, 600, 500), screen, 8) == new Windows.Graphics.RectInt32(300, 200, 600, 500) &&
                OnScreen(new(92, 0, 516, 808), screen, 8) == new Windows.Graphics.RectInt32(92, 0, 516, 808) &&
                OnScreen(new(5000, -900, 600, 500), screen, 8) == new Windows.Graphics.RectInt32(508, 0, 600, 500) &&
                OnScreen(new(0, 700, 3000, 2000), screen, 8) == new Windows.Graphics.RectInt32(92, 0, 1016, 808),
                "The window comes back where it was, and always on a screen");
            string folder = Directory.CreateTempSubdirectory("sanukite-win-").FullName;
            string slow = Path.Combine(folder, "slow");
            string fallback = Path.Combine(folder, "local");
            var pending = new TaskCompletionSource<Note?>(TaskCreationOptions.RunContinuationsAsynchronously);
            prefs.Select(slow).Active = "元のノート.md";
            resume = new(prefs, slow, pending.Task);
            await RestoreFirst(fallback);
            Insert("端末に残すメモ");
            pending.SetResult(new Note("元のノート.md", "遅れて返った元データ", "previous"));
            await Task.Yield();
            Check(vault.Root == fallback && Source() == "端末に残すメモ" && dirty &&
                prefs.Vaults[0].Active == "元のノート.md", "Late provider cannot replace local input");
            await Save();
            Check((await vault.Read(current!.Path)).Text == "端末に残すメモ", "Offline fallback saved");
            Check(Notice.Message.Contains(slow), "The notice names the vault that did not answer");

            // The folder of the last vault is gone at the start, and comes back.
            string away = Path.Combine(folder, "away");
            prefs.Select(away);
            resume = new(prefs, away, new Vault(away).FirstNote(prefs.Vaults[0]));
            await RestoreFirst(Vault.OfflineFolder);
            Check(vault.IsOfflineFolder && Notice is { IsOpen: true, Severity: InfoBarSeverity.Warning, ActionButton: Button { Content: "再試行" }, Content: Button { Content: "保管庫を切り替え…" } } &&
                Notice.Message == $"フォルダーが見つかりません：{away}\n中のノートは失われていません。開けるまでは「オフラインメモ」に書けます。",
                "The start says which folder is missing and offers two ways on");
            Insert("留守のメモ\n");
            await Until(() => Task.FromResult(dirty), "The text control tells that it changed");
            await Save();
            Check(current!.Path == "留守のメモ.md", $"Writing goes on while the vault is away: {current.Path}");
            Check(prefs.Vaults[0].Root == away && prefs.Vaults[^1].Root == vault.Root,
                $"The vault that is away is the one to open next time: {string.Join(", ", prefs.Vaults.Select(known => Path.GetFileName(known.Root)))}");
            void Retry() => ((Microsoft.UI.Xaml.Automation.Provider.IInvokeProvider)
                new Microsoft.UI.Xaml.Automation.Peers.ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
            Notice.Message = "";
            Retry();
            await Until(() => Task.FromResult(!navigating && Notice.IsOpen && Notice.Message.Contains(away)), "A vault that is still away is offered again");
            Directory.CreateDirectory(away);
            Retry();
            await Until(() => Task.FromResult(!navigating && vault.Root == away), "The vault opens once its folder is back");
            // The last note cannot be read, and its vault is fine.
            await File.WriteAllBytesAsync(Path.Combine(away, "読めない.md"), [0x82, 0xa0]);
            prefs.Select(away).Active = "読めない.md";
            var unread = new Vault(away).FirstNote(prefs.Vaults[0]);
            await Task.WhenAny(unread);
            resume = new(prefs, away, unread);
            bool Told() => vault.Root == away && current is { Version: "", Text: "" } && !Editor.IsReadOnly && Notice is { IsOpen: true, Severity: InfoBarSeverity.Warning,
                Message: "読めない: このファイルは UTF-8 の文章ではありません。", ActionButton: null };
            await RestoreFirst(Vault.OfflineFolder);
            Check(Told(), "A vault whose last note cannot be read opens with a new one and the reason");
            await Switch(fallback);
            Check(!Notice.IsOpen, "The reason belongs to its vault");
            prefs.Vaults.Single(known => known.Root == away).Active = "読めない.md";
            // Nothing else in the vault can be read either, so the open one stays.
            var (shut, kept) = (new DirectoryInfo(away), current);
            var rights = shut.GetAccessControl();
            var rule = new FileSystemAccessRule(WindowsIdentity.GetCurrent().User!, FileSystemRights.ListDirectory, AccessControlType.Deny);
            rights.AddAccessRule(rule);
            shut.SetAccessControl(rights);
            string failure = "";
            try { await Switch(away); }
            catch (IOException e) { failure = e.Message; }
            finally
            {
                rights.RemoveAccessRule(rule);
                shut.SetAccessControl(rights);
            }
            Check(failure.StartsWith($"{away}: 読めない: ") && vault.Root == fallback && ReferenceEquals(current, kept),
                $"A vault that does not show its notes does not open: {failure}");
            await Switch(away);
            await Task.Yield();
            Check(Told(), "The reason stays when the vault is chosen from the list");
            await Switch(fallback);
            prefs.Vaults.RemoveAll(known => known.Root == away || known.Root == Vault.OfflineFolder);
            Notice.IsOpen = false;
            folder = Directory.CreateDirectory(Path.Combine(folder, "active")).FullName;
            var linked = prefs.Select(folder);
            linked.Peer = "Existing connection";
            bool refused = false;
            try { await Switch(folder + Path.DirectorySeparatorChar, osFolder: true); }
            catch (IOException e) when (e.Message == Tr("Another sync service is connected.")) { refused = true; }
            Check(refused && vault.Root == fallback && !session.OsFolder && !linked.OsFolder,
                "OS folder selection leaves a connected vault and the open vault unchanged");
            linked.Peer = null;
            await Switch(folder, osFolder: true);
            Check(session.OsFolder && vault.Root == folder, "Only the selected folder uses OS sync");
            session.OsFolder = false;
            var longText = @"{\rtf1\ansi{\field \par}\object}" + new string('あ', 65535)
                + "\n\n# 見出し 👨🏽‍💻\n\n- [ ] \t**[[資料]] 🌸**\n\n";
            var original = new Note("長文.md", longText.Replace("🌸", "🌷"), "before");
            LoadNote(original);
            LoadNote(original with { Text = longText, Version = "after" }, Here);
            Check(!dirty && Editor.TextDocument.CanUndo() && Source() == longText,
                "Long note update keeps RTF-like markup, supplementary Unicode, tabs and trailing newlines");
            var late = await vault.Parse(longText, current!.Path);
            var link = late.Links.Single();
            int bracket = longText.IndexOf("[ ]", StringComparison.Ordinal);
            Check(late.Headings.Single().Start == longText.IndexOf('#') &&
                longText[link.Start..link.End] == "[[資料]]" &&
                late.Within(bracket, bracket + 3).Single().Kind == "task" &&
                !late.Within(bracket + 1, bracket + 3).Any(), "UTF-16 offsets in nested markup near the end of a long note");
            ToggleTask(bracket, serial);
            Check(Snapshot() == longText.Replace("[ ]", "[x]"), "Edit after long note load");
            Editor.TextDocument.Undo();
            Check(Snapshot() == longText && Source() == longText, "Undo invalidates delayed render and save snapshot");
            Editor.TextDocument.Undo();
            Check(Source() == original.Text && !Editor.TextDocument.CanUndo(), "A long note from outside is one step of Undo");
            session.Tabs.Remove(original.Path);
            LoadNote(Blank());
            var place = current!.Path;
            Insert("買い物");
            await Task.Yield();
            await Save(finished: false);
            Check(dirty && current!.Path == place && !(await vault.Call<string[]>("list")).Contains(place) &&
                (await vault.Call<Revision[]>("drafts")).Any(d => d.Path == place && d.Text == "買い物"),
                "An unfinished first line stays a draft");
            Insert("\n");
            await Task.Yield();
            await Save(finished: false);
            Check(!dirty && current!.Path == "買い物.md" && !session.Tabs.Contains(place), "A line break names the note");
            await vault.Run("delete", new() { ["path"] = current.Path, ["version"] = current.Version });
            session.Tabs.Remove(current.Path);
            LoadNote(Blank());
            string sample = "# 会議 🌸\n\n・ 資料\n・ 目標\n\n[[次回]]\n";
            Check(Source() == "", "Empty RichEditBox text");
            Insert(sample);
            await Task.Yield();
            Check(Source() == sample, "LF + Japanese + supplementary Unicode + final newline");
            Check(dirty, "TextChanging");
            await Save();
            var note = current!;
            Check(note.Path == "会議 🌸.md" && session.Tabs.Contains(note.Path), "The first line names a new note");
            Check((await vault.Read(note.Path)).Text == sample, "Save round trip");
            await Open(note.Path, query: "資料");
            await ReturnToPrevious();
            Check(Editor.TextDocument.CanUndo() && Source() == sample, "Back inside the same note preserves Undo");
            Editor.TextDocument.Selection.SetRange(7, 7);
            var headingLink = await vault.Parse("[会議](#会議%20🌸)", note.Path);
            await Follow(headingLink.Links.Single().Target);
            Check(Here.Caret == 0 && BackButton.IsEnabled, "A percent-encoded fragment opens this heading");
            await ReturnToPrevious();
            Check(Here.Caret == 7 && Editor.TextDocument.CanUndo(), "Back from a heading restores the insertion point");
            await vault.Save(new Note("次回.md", "# 次回", ""));
            await Refresh();
            Check(files.Length == 2, "List");
            Query.Text = "資料";
            await Search();
            Check(FileList.Items.Count == 1, "FTS short query");
            composingQuery = true;
            Query.Text = "・ 目標";
            await CommitSearch();
            Check(displayedQuery == "資料" && !lookup.IsEnabled, "IME preedit leaves the current results intact");
            composingQuery = false;
            RequestSearch();
            await CommitSearch();
            Check(displayedQuery == "・ 目標" && FileList.SelectedItem is Row hit && hit.Path == note.Path &&
                hit.Detail.IndexOf("・ 目標", StringComparison.Ordinal) is >= 0 and < 10 && hit.Found == "・ 目標" && TreeTitle.Text == "検索結果（1件）",
                "Search commit selects the right note and keeps the matching phrase in view");
            ToggleReading();
            await Render();
            Check(Preview.Blocks.Count > 0 && Outline.Items.Count > 0, "Native preview");
            ToggleReading();
            Check(prefs.Mode == "live" && Source() == sample, "Read toggle returns to original editing mode");
            SelectMode("source");
            Check(parsed?.Links.FirstOrDefault()?.Target == "次回", "Link parser");
            await Open("次回.md");
            Check(Source() == "# 次回", "No synthetic newline");
            var document = Editor.TextDocument;
            await Open(note.Path);
            Query.Text = "次回";
            var superseded = Search();
            Query.Text = "会議";
            await Task.WhenAll(superseded, Search());
            Check(displayedQuery == "会議" && FileList.Items.Count == 1 && !NeedsLookup(),
                $"Latest query wins ({displayedQuery}, {FileList.Items.Count})");
            document.Selection.SetRange(3, 3);
            Query.Text = "次回";
            await Search();
            await Open("次回.md", query: "次回");
            Query.Text = "";
            await Search();
            await ReturnToPrevious();
            Check(current?.Path == note.Path && Here.Caret == 3 && displayedQuery == "次回" &&
                (FileList.SelectedItem as Row)?.Path == "次回.md", "Back restores note, cursor, query and result");
            for (int i = 0; i < PageSize + 3; ++i)
                await File.WriteAllTextAsync(Path.Combine(folder, $"調べもの {i:D3}.md"), "採集地点");
            await Refresh();
            Query.Text = "採";
            await Search();
            Check(FileList.Items.Count == PageSize && NextPage.IsEnabled && !PreviousPage.IsEnabled && TreeTitle.Text == $"検索結果（{PageSize}+件）",
                "Short Japanese search shows first page");
            await MovePage(true);
            var later = (Row)FileList.Items[1];
            await Open(later.Path, query: Query.Text);
            Query.Text = "";
            await Search();
            await ReturnToPrevious();
            Check(FileList.Items.Count == 3 && !NextPage.IsEnabled && PreviousPage.IsEnabled &&
                (FileList.SelectedItem as Row)?.Path == later.Path && Here.Caret == 3,
                "Back returns to the selected result on a later page");
            await MovePage(false);
            Check(FileList.Items.Count == PageSize && !PreviousPage.IsEnabled, "Previous result page");
            Query.Text = "";
            await Search();
            foreach (string name in new[] { "朝.md", "昼.md", "夜.md" })
            {
                // The one that is deleted is no copy of the others, or it would be looked for among them.
                await File.WriteAllTextAsync(Path.Combine(folder, name), name == "昼.md" ? "# 昼" : "# 記録");
                await Open(name);
            }
            await Open("朝.md");
            await Navigate(() => RenameTo("夜明け.md"));
            File.Delete(Path.Combine(folder, "昼.md"));
            await ReturnToPrevious();
            Check(current?.Path == "夜.md", "Back after a rename");
            await ReturnToPrevious();
            Check(current?.Path == "夜明け.md", "Back passes over a deleted note and finds a renamed one");
            await Open("夜.md");
            back.Clear();
            RememberBack();
            LoadNote(await vault.Read("夜明け.md"));
            File.Delete(Path.Combine(folder, "夜.md"));
            await ReturnToPrevious();
            Check(current?.Path == "夜明け.md" && back.Count == 0 && !BackButton.IsEnabled,
                "Back stays at the open note when the ones before are deleted");
            await CloseTab("夜明け.md");
            Check(current is { Version.Length: > 0 } && File.Exists(Path.Combine(folder, current.Path)),
                "Closing a tab opens one whose note is still there");
            Check(!(await vault.Call<string[]>("missingNotes")).Contains("朝.md"), "A renamed note is not missing under its old name");
            var morning = await vault.Read("夜明け.md");
            await vault.Run("delete", new() { ["path"] = morning.Path, ["version"] = morning.Version });
            var absent = await vault.Call<string[]>("missingNotes");
            var previousMorning = await vault.Call<Note>("missingNote", new() { ["path"] = "夜明け.md" });
            var restoredMorning = await vault.Call<Note>("restoreMissing",
                new() { ["path"] = previousMorning.Path, ["version"] = previousMorning.Version });
            Check(absent.Contains("夜明け.md") && restoredMorning.Text == "# 記録" &&
                (await vault.Read("夜明け.md")).Text == restoredMorning.Text, "Restore a deleted note under its last name");
            await Open(restoredMorning.Path);
            await vault.Run("delete", new() { ["path"] = restoredMorning.Path, ["version"] = restoredMorning.Version });
            await CheckExternal();
            Check(current is { Version.Length: > 0 } && current.Path != restoredMorning.Path && session.Active == current.Path &&
                !session.Tabs.Contains(restoredMorning.Path) && Notice is { IsOpen: true, Message: "「夜明け」は削除されました。" },
                "A confirmed deletion closes the clean note and opens the one beside it");
            Notice.IsOpen = false;
            await Open(note.Path);
            document.Selection.SetRange(sample.Length, sample.Length);
            // The note was written here, so its steps came back with it.
            bool undoable = document.CanUndo();
            SelectMode("live");
            await Render();
            Check(InlineStyles.Children.Count >= 1 && undoable && document.CanUndo() && !document.CanRedo() && !dirty && Source() == sample,
                "Live styles preserve clean Unicode note and native history");
            await Open("次回.md");
            var beforeStyle = serial;
            Check(!document.CanUndo() && !document.CanRedo() && !dirty, "Pristine native document");
            SelectMode("live");
            await Render();
            Check(!InlineStyles.Children.OfType<Microsoft.UI.Xaml.Controls.Grid>().Any() && !document.CanUndo() && !dirty && serial == beforeStyle,
                "Live cursor reveals source without history or dirty state");
            const string flowing = "# 次回\n潮位は[[観察日誌|日誌]]と**足元**を確認\n- [x] 済み";
            var flow = await vault.Parse(flowing, "");
            string Drawn(int from, int to) => string.Concat(LivePieces(flowing, flow, from, to).Select(p => p.Task ? "☑" : p.Text));
            int linkLine = flowing.IndexOf("潮位"), taskLine = flowing.IndexOf("- [x]");
            Check(Drawn(linkLine, taskLine - 1) == "潮位は日誌と足元を確認" && Drawn(taskLine, flowing.Length) == "☑ 済み" &&
                LivePieces(flowing, flow, linkLine, taskLine - 1).All(p => flowing.AsSpan(p.Start).StartsWith(p.Text)),
                "Live preview leaves no gap around links and bold text");
            document.Selection.SetRange(4, 4);
            Insert("\n\n- [x] 記録 🌸\n\n");
            await Task.Delay(90);
            await Render();
            Check(InlineStyles.Children.Count == 2 && document.CanUndo() && Source().EndsWith("記録 🌸\n\n"),
                "Native inline heading and task");
            document.Undo();
            await Task.Yield();
            await Render();
            Check(Source() == "# 次回" && !document.CanUndo() && document.CanRedo(),
                "Single undo restores input, preserves redo");
            document.Redo();
            Check(Source().EndsWith("記録 🌸\n\n"), "Redo text, never decoration");
            int marker = Source().IndexOf("[x]", StringComparison.Ordinal);
            long prior = serial;
            ToggleTask(marker, prior);
            ToggleTask(marker, prior);
            Check(Source().Contains("- [ ] 記録 🌸"), "Task toggle ignores a stale second tap");
            await Save();
            var tasks = await vault.Call<System.Text.Json.JsonElement>("command", new() {
                ["path"] = current!.Path, ["version"] = current.Version, ["start"] = 0,
                ["end"] = TextMap.ByteAt(current.Text, current.Text.Length), ["command"] = "taskList" });
            var items = tasks.GetProperty("items");
            PluginList(items).Measure(new(400,380));
            Check(items.GetArrayLength() == 1 && items[0].GetProperty("title").GetString() == "記録 🌸" &&
                (await vault.Call<Proposal[]>("proposals")).Length == 0 && Source() == current.Text,
                "Read-only task list keeps native text, history and proposals intact");
            document.Undo();
            Check(Source().Contains("- [x] 記録 🌸"), "Task toggle is one undo step");
            document.Undo();
            await Save();
            await vault.Run("attach", new() { ["path"] = "添付/pixel.png", ["base64"] = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=" });
            const string embeds = "![[添付/pixel.png]]\n\n![external](https://invalid.example/remote.png)";
            var media = await vault.Parse(embeds, current!.Path);
            SelectMode("read");
            syntax.Stop();
            previewState = default;
            await DrawPreview(embeds, media);
            var slots = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>()
                .SelectMany(p => p.Inlines.OfType<Microsoft.UI.Xaml.Documents.InlineUIContainer>()).ToArray();
            Check(slots.Length == 1 && slots[0].Child is Microsoft.UI.Xaml.Controls.Image,
                "Local image decoded, no remote image control");
            string quote = $"![[./{note.Path}#会議 🌸]]";
            previewState = default;
            var beforeQuote = Source();
            await DrawPreview(quote, await vault.Parse(quote, current.Path));
            var quoted = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines).ToArray();
            var quotedRuns = quoted.OfType<Microsoft.UI.Xaml.Documents.Run>().ToArray();
            Check(quotedRuns.Any(r => r.Text.Trim() == "会議 🌸" && r.FontSize > Editor.FontSize) &&
                quoted.OfType<Microsoft.UI.Xaml.Documents.Hyperlink>().Any(l => l.Inlines is [Microsoft.UI.Xaml.Documents.Run { Text: "次回" }]) &&
                !quotedRuns.Any(r => r.Text.Contains('#') || r.Text.Contains("[[")) && previewAreas is [{ Kind: "embed" }]
                && Source() == beforeQuote, "A note embed displays its section in the looks of the reading view without changing the editor");
            await vault.Run("attach", new() { ["path"] = "添付/動き.gif", ["base64"] = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7" });
            await vault.Run("attach", new() { ["path"] = "添付/図.svg", ["base64"] = Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\" fill=\"#2a7\"/></svg>")) });
            await vault.Run("attach", new() { ["path"] = "資料/報告.pdf", ["base64"] = Convert.ToBase64String("%PDF-1.7\n"u8) });
            const string formats = "![[動き.gif]]\n\n![[添付/図.svg]]\n\n![[報告.pdf]]\n\n![[ない.png]]";
            var mixed = await vault.Parse(formats, current!.Path);
            previewState = default;
            await DrawPreview(formats, mixed);
            var inlines = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines).ToArray();
            slots = inlines.OfType<Microsoft.UI.Xaml.Documents.InlineUIContainer>().ToArray();
            Check(slots.Length == 3 && slots[0].Child is Microsoft.UI.Xaml.Controls.Image &&
                slots[1].Child is Microsoft.UI.Xaml.Controls.Image { Source: SvgImageSource } &&
                slots[2].Child is Microsoft.UI.Xaml.Controls.TextBlock &&
                inlines.OfType<Microsoft.UI.Xaml.Documents.Hyperlink>().Single() is { Inlines: [Microsoft.UI.Xaml.Documents.Run { Text: "報告.pdf" }] } &&
                ((Microsoft.UI.Xaml.Controls.TextBlock)slots[2].Child).Inlines is [Microsoft.UI.Xaml.Documents.Run { Text: "ない.png" }, Microsoft.UI.Xaml.Documents.Run { Text: "  画像がありません。" }],
                "GIF and SVG render inline, a PDF is a link with its name, and a missing image says so beside its name");
            const string page = "# 表\n\n- **一**\n  - 二\n\n| 名前 | 数 |\n|:--|--:|\n| [[次回]] | 2 |\n\n---\n\n本文[^1]\n\n[^1]: 脚注";
            previewState = default;
            await DrawPreview(page, await vault.Parse(page, current!.Path));
            var shown = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines).ToArray();
            string words = string.Concat(shown.OfType<Microsoft.UI.Xaml.Documents.Run>().Select(r => r.Text));
            slots = shown.OfType<Microsoft.UI.Xaml.Documents.InlineUIContainer>().ToArray();
            Check(slots.Length == 2 &&
                slots[0].Child is Microsoft.UI.Xaml.Controls.ScrollViewer { Content: Microsoft.UI.Xaml.Controls.Grid { Children.Count: 4 } } &&
                words.Contains("• 一") && words.Contains("• 二") && !words.Contains("**") && !words.Contains('|') && !words.Contains("[^"),
                "The reading view shows a table, a list, a rule and a footnote without their Markdown");
            const string listing = "```js\nlet x = 'a' // 注\n```\n";
            previewState = default;
            await DrawPreview(listing, await vault.Parse(listing, current!.Path));
            var tones = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines)
                .OfType<Microsoft.UI.Xaml.Documents.Run>().ToLookup(r => r.Text.Trim(), r => r.Foreground);
            Check(tones["let"].Single() == Themed("CodeKeywordBrush") && tones["'a'"].Single() == Themed("CodeStringBrush") &&
                tones["// 注"].Single() == Themed("CodeCommentBrush"), "The reading view colours a code block");
            Check(PreviewAreas.Children is [Microsoft.UI.Xaml.Controls.Grid { Children.Count: 0 } ground] && ground.Background == Themed("PanelBrush") &&
                Preview.Blocks[0] is Microsoft.UI.Xaml.Documents.Paragraph { Inlines: [Microsoft.UI.Xaml.Documents.Run { Text: "let" }, ..] }, "Code has its ground, without an empty line above it");
            const string inside = "- a\n  ```\n  b\n  c\n  ```\n\n> ```\n> d\n> ```\n\n    e\n    f\n";
            previewState = default;
            await DrawPreview(inside, await vault.Parse(inside, current!.Path));
            string Code(PreviewArea area) => string.Concat(area.First.Inlines.OfType<Microsoft.UI.Xaml.Documents.Run>().Select(r => r.Text)).Trim();
            Check(previewAreas.Select(area => (area.Kind, Code(area).Replace(" ", ""), area.First == area.Last)).SequenceEqual([("block", "b\nc", true), ("quote", "d", true), ("block", "d", true), ("block", "e\nf", true)]),
                "Code in a list, in a quote and behind spaces has one ground for all of its lines, and the quote its bar");
            const string fenced = "```\na\n\nb\n```\n";
            var fence = new Span("block", 0, fenced.Length - 1);
            Check(Enumerable.Range(0, fenced.Length).Where(at => fenced[at] == '\n' && Fences(fenced, fence, at)).SequenceEqual([3, 8]), "The lines of its fences are left out");
            const string study = "式 $x^2$ と $\\no$\n\n> [!warning] 注意\n> 本文\n\n$$\n\\frac{1}{2}\n$$\n";
            previewState = default;
            await DrawPreview(study, await vault.Parse(study, current!.Path));
            var lines = Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().ToArray();
            var drawn = lines.SelectMany(p => p.Inlines).OfType<Microsoft.UI.Xaml.Documents.InlineUIContainer>().ToArray();
            string rest = string.Concat(lines.SelectMany(p => p.Inlines).OfType<Microsoft.UI.Xaml.Documents.Run>().Select(r => r.Text));
            Check(drawn.Length == 2 && drawn[0].Child is Microsoft.UI.Xaml.Controls.Image { Height: > 5 } &&
                drawn[1].Child is Microsoft.UI.Xaml.Controls.Grid && rest.Contains("$\\no$") && !rest.Contains("frac"),
                "The reading view draws formulas and keeps the source of one that it cannot read");
            Check(PreviewAreas.Children.Count == 1 && rest.Contains("注意") && !rest.Contains("[!"), "A callout has its title and its area");
            var paper = await MakePdf(vault, note.Path, "# 題\n\n![[動き.gif]] ![[添付/図.svg]] ![[ない.png]] $x^2$\n");
            Check(paper.Pdf.AsSpan().StartsWith("%PDF-"u8) && paper is { Pages: 1, Unknown: "" } && paper.Name.EndsWith(".pdf") &&
                paper.Missing.Contains("ない.png") && !paper.Missing.Contains("動き.gif"), "A note becomes a PDF");
            var report = await LocateAttachment("報告.pdf#page=2");
            Check(report.Path == "資料/報告.pdf" && report.Type == "pdf" && report.Size == 9 &&
                File.ReadAllBytes(report.File).AsSpan().SequenceEqual("%PDF-1.7\n"u8),
                "Attachment link resolves to a checked file inside the Vault");
            string typing = "参照 [[次";
            var suggested = await LinkCandidates(vault, typing, LinkQueryStart(typing, typing.Length), typing.Length);
            var otherNote = await LinkCandidates(vault, "[[次回#", 2, 5);
            string row = "| a |\n| [[夜更";
            await vault.Save(new Note("別名.md", "---\naliases: [夜更かし]\n---\n", ""));
            await vault.Run("index");
            Check((await LinkCandidates(vault, row, LinkQueryStart(row, row.Length), row.Length)).Any(c => c.Insert.EndsWith("\\|夜更かし")), "A name for a link in a table does not end its cell");
            string unsaved = "# 下書きの見出し\n[[#下書";
            var ownNote = await LinkCandidates(vault, unsaved, LinkQueryStart(unsaved, unsaved.Length), unsaved.Length);
            Check(LinkQueryStart(typing, typing.Length) == 5 && LinkQueryStart("[[a]] b", 7) == -1 &&
                suggested.Any(c => c.Insert == "次回") && otherNote is [{ Insert: "次回#次回" }] && ownNote is [{ Insert: "#下書きの見出し" }],
                "Link candidates include notes and headings of another note and of unsaved text");
            SelectMode("source");
            FocusEditor();
            if (Editor.FocusState != FocusState.Unfocused)
            {
                var beforeLink = Source();
                document.Selection.SetRange(beforeLink.Length, beforeLink.Length);
                Insert("\n参照 [[次");
                await Render();
                for (int n = 0; n < 50 && CompletionBox is not { IsOpen: true }; ++n) await Task.Delay(40);
                Check(CompletionBox is { IsOpen: true, HorizontalOffset: > 0 } box && box.VerticalOffset > 0 &&
                    box.VerticalOffset < Panes.ActualHeight && Completions.Items.Count == candidates.Length,
                    "Link candidates open inside the editor, next to the caret");
                Complete(candidates[0].Insert);
                Check(Source().EndsWith($"参照 [[{suggested[0].Insert}]]") && !CompletionBox!.IsOpen, "A chosen candidate completes the link");
                while (document.CanUndo() && Source() != beforeLink) document.Undo();
                Check(Source() == beforeLink, "Completing a link can be undone");
                document.Selection.SetRange(beforeLink.Length, beforeLink.Length);
                Insert("\n[[まだ書いていない話");
                await Render();
                for (int n = 0; n < 50 && CompletionBox is not { IsOpen: true }; ++n) await Task.Delay(40);
                Check(candidates is [{ Kind: "new", Insert: "まだ書いていない話", Label: "新しいノートへのリンク：まだ書いていない話" }],
                    "A name without a note can be linked");
                CloseCompletions();
                while (document.CanUndo() && Source() != beforeLink) document.Undo();
                document.Selection.SetRange(beforeLink.Length, beforeLink.Length);
                Insert("\n\n```\nm = [[次");
                await Render();
                for (int n = 0; n < 50 && parsedAt != serial; ++n) await Task.Delay(40);
                await UpdateCompletions(Snapshot(), document.Selection.StartPosition);
                Check(parsedAt == serial && suggests && candidates.Length == 0 && CompletionBox is not { IsOpen: true } && !EditKey(Windows.System.VirtualKey.Enter),
                    "Brackets in code offer no names, and Enter breaks the line");
                while (document.CanUndo() && Source() != beforeLink) document.Undo();
            }
            var backlinks = await vault.Call<string[]>("backlinks", new() { ["path"] = "次回.md" });
            Check(backlinks.Contains(note.Path), "Backlinks");
            var linking = await LinkedMentions(vault, "次回.md", "", 10);
            Check(linking.Notes == backlinks.Length && linking.Items.Any(m => m.Path == note.Path && m.Name != "" &&
                m.Snippet == m.Lead + m.Name + m.Tail && m.Selection(sample) is { Length: > 0 }),
                "The sentence of a backlink");
            var proposal = await vault.Call<Proposal>("command", new() { ["path"] = note.Path, ["version"] = note.Version, ["start"] = TextMap.ByteAt(sample, sample.IndexOf('・')), ["end"] = TextMap.ByteAt(sample, sample.Length), ["command"] = "markdownList" });
            Check(proposal.After.Contains("- 資料") && (await vault.Read(note.Path)).Text == sample, "Selection byte offsets and JS proposal");
            var approved = await vault.Call<Note>("approve", new() { ["id"] = proposal.Id });
            Check(approved.Text == proposal.After && (await vault.Call<Note>("undo", new() { ["id"] = proposal.Id })).Text == sample, "Approve and undo");
            async Task<Proposal> ProposeList(string path)
            {
                var item = await vault.Save(new Note(path, "・ 観察", ""));
                return await vault.Call<Proposal>("command", new() {
                    ["path"] = path, ["version"] = item.Version, ["start"] = 0,
                    ["end"] = TextMap.ByteAt(item.Text, item.Text.Length), ["command"] = "markdownList" });
            }
            var first = await ProposeList("調査A.md");
            var second = await ProposeList("調査B.md");
            var third = await ProposeList("調査C.md");
            await vault.Save(new Note(third.Path, "承認前に変更", third.Version));
            Outcome[] processed = [];
            await Navigate(async () => { processed = await ProcessChanges([first,second,third], ReviewAction.Approve); });
            Check(processed.Length == 3 && processed[0].Success && processed[1].Success && !processed[2].Success
                && (await vault.Read(third.Path)).Text == "承認前に変更", "Batch approval preserves changed file");
            approvals.Clear();
            var history = await vault.Call<Proposal[]>("appliedProposals");
            await vault.Save((await vault.Read(first.Path)) with { Text = "承認後に変更" });
            await Navigate(async () => { processed = await ProcessChanges(history, ReviewAction.Undo); });
            Check(history.Length == 2 && processed.Count(x => x.Success) == 1 &&
                (await vault.Read(first.Path)).Text == "承認後に変更" && (await vault.Read(second.Path)).Text == second.Before,
                "Batch undo from disk preserves later edits");
            await Navigate(async () => { processed = await ProcessChanges([third], ReviewAction.Reject); });
            Check(processed.Length == 1 && processed[0].Success && (await vault.Call<Proposal[]>("proposals")).Length == 0,
                "Reject remaining proposal");
            var availability = await vault.Call<AgentList>("agentAvailability");
            ConfigureAgent();
            Check(availability != null && AgentProvider.Items.Count == 4, "Local AI availability, no prompts sent");
            await CheckAgents();
            Check((AgentSetup.Visibility == Visibility.Visible) == (availability is { Codex: false, Claude: false, Gemini: false }) &&
                AgentInput.Visibility != AgentSetup.Visibility, "Without any AI the panel says what it needs");
            if (providerMissing)
            {
                Prompt.Text = "問い";
                await SendPrompt();
                Check(AgentSetup.Visibility == Visibility.Visible && ThreadScroll.Visibility == Visibility.Collapsed && Prompt.Text == "問い" && !dialogOpen,
                    "Sending to an AI that is not there says what it needs and keeps the message");
                Prompt.Text = "";
                await CheckAgents();
            }
            var delayedApproval = new TaskCompletionSource<Token>(TaskCreationOptions.RunContinuationsAsynchronously);
            CancellationToken request = default;
            var login = await WaitForLogin("QR ログイン", Label("確認中"), (dialog, cancel) =>
            {
                request = cancel;
                DispatcherQueue.TryEnqueue(() => dialog.Hide());
                return delayedApproval.Task;
            }, TimeSpan.FromSeconds(4));
            delayedApproval.SetResult(new Token("ignored", "ignored"));
            Check(request.IsCancellationRequested && login == null && !dialogOpen, "Cancelled QR login discards a late approval");
            var accepted = await WaitForLogin("QR ログイン", Label("確認中"), (_, _) => Task.FromResult(new Token("new", "")));
            Check(accepted?.Access == "new" && !dialogOpen, "New login can finish after cancellation");
            await CheckSpoken(Check);
            await CheckApps(folder, Check);
            if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_SERVER") == "1")
                await CheckFirstSync(folder, Check);
            await CheckEditorCommands(folder, Check);
            if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_PREVIEW") == "1")
                await RenderFixture(folder);
            // The look at the folder that a new name asks for would come in the middle of what follows.
            monitor.Stop();
            await vault.Save(current! with { Text = "外部" });
            await CheckExternal();
            Check(Source() == "外部", "External update");
            await vault.Save(current! with { Text = "リモート" });
            Insert("ローカル");
            try { await Save(); } catch (IOException) { }
            Check(dirty && (await vault.Call<Revision[]>("drafts")).Length > 0, "Conflicting save preserves draft");
            await CheckUnsaved(folder, Check);
            code = 0;
        }
        catch (Exception ex) { output.Add(ex.ToString()); }
        finally
        {
            File.WriteAllLines(Path.Combine(Path.GetTempPath(), $"sanukite-smoke-{Environment.ProcessId}.txt"), output);
            Environment.Exit(code);
        }
    }

    private async Task CheckFirstSync(string folder, Action<bool,string> check)
    {
        var exe = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "sanukite-server.exe"));
        var start = new System.Diagnostics.ProcessStartInfo(exe) {
            UseShellExecute = false, RedirectStandardOutput = true, CreateNoWindow = true,
            ArgumentList = { "--data", Path.Combine(folder, ".local-server"), "--bind", "127.0.0.1", "--port", "0", "--show-invite" }
        };
        using var server = System.Diagnostics.Process.Start(start) ?? throw new IOException("Local server failed");
        try
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            string? invite;
            do { invite = await server.StandardOutput.ReadLineAsync(timeout.Token) ?? throw new IOException("Missing invitation"); }
            while (!invite.StartsWith("sanukite://pair#v1|https://127.0.0.1:", StringComparison.Ordinal));
            using var host = System.Diagnostics.Process.GetCurrentProcess();
            long hostBytes = host.WorkingSet64;
            var tree = BenchMemory.Tree(host);
            check(tree.Count >= 2 && tree.WorkingSet > hostBytes, "Memory sample includes local Server");
            // The part of the form for a camera, given pictures of codes in place of a camera.
            // A picture of the QR code of a text. With `cut`, that many points of its white edge are
            // left out, so that the width is no multiple of four points.
            async Task<SoftwareBitmap> Code(string text, uint cut = 0)
            {
                var drawn = await vault.Call<System.Text.Json.JsonElement>("qr", new() { ["text"] = text });
                using var stream = new MemoryStream(drawn.GetProperty("png").GetBytesFromBase64(), writable: false);
                using var random = stream.AsRandomAccessStream();
                var decoder = await BitmapDecoder.CreateAsync(random);
                var part = new BitmapTransform
                {
                    Bounds = new BitmapBounds { Width = decoder.PixelWidth - cut, Height = decoder.PixelHeight - cut }
                };
                return await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, part,
                    ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.DoNotColorManage);
            }
            string? scanned = null;
            var scanner = new InviteScanner(DispatcherQueue, code => scanned = code);
            await scanner.Prepare();
            check(scanner.Offered == (scanner.Cameras > 0), "Scan button is offered only with a camera ("
                + (scanner.Unlisted == null ? $"{scanner.Cameras} listed" : $"none listed: {scanner.Unlisted}") + ")");
            using (var blank = new SoftwareBitmap(BitmapPixelFormat.Bgra8, 640, 480, BitmapAlphaMode.Premultiplied))
                await scanner.Feed(blank);
            check(scanned == null && scanner.Status == "", "A picture without a QR code changes nothing");
            using (var other = await Code("https://example.com/"))
                await scanner.Feed(other);
            check(scanned == null && scanner.Status == "Sanukite Server の招待 QR コードではありません。",
                "A QR code that is no invitation is refused");
            using (var code = await Code(invite, 3))
            using (var opaque = SoftwareBitmap.Convert(code, BitmapPixelFormat.Bgra8, BitmapAlphaMode.Ignore))
            {
                check(opaque.PixelWidth % 4 == 1, "Picture of an invitation with a width that is no multiple of four");
                await scanner.Feed(opaque);
            }
            check(scanned == invite, "Invitation read from a picture of its QR code");
            var origin = await vault.InviteOrigin(scanned!);
            var pair = await vault.Call<Pairing>("pair", new() { ["invite"] = scanned, ["device"] = "WinUI test", ["review"] = true });
            check(origin == pair.Origin && origin.StartsWith("https://127.0.0.1:"), "Local invitation preview matches TLS destination");
            var queued = await vault.Call<SyncDetails>("syncDetails");
            var held = await vault.Call<SyncResult>("sync", new() { ["credentials"] = pair.Credentials });
            var plan = await vault.Call<SyncPreview>("syncPreview", new() { ["credentials"] = pair.Credentials });
            session.Peer = pair.Origin;
            QueueView(queued).Measure(new(440,380));
            PreviewView(plan).Measure(new(440,380));
            check(queued.Review && queued.Items.Length > 0 && held.Review && held.Sent == 0 && plan.Action == "create"
                && plan.RemoteCount == 0 && plan.LocalCount > 1 && plan.LocalBytes > 0 && plan.Token.Length > 0,
                "WinUI pending queue and first sync review over loopback TLS");
            await vault.Run("approveSync", new() { ["token"] = plan.Token });
            var result = await vault.Call<SyncResult>("sync", new() { ["credentials"] = pair.Credentials });
            check(!result.Review && result.Sent == plan.LocalCount && result.Pending == 0 && result.Conflicts == 0,
                "Only approved initial transfer reaches server");
            await vault.Run("disconnect");
        }
        finally
        {
            session.Peer = null;
            if (!server.HasExited) server.Kill();
            await server.WaitForExitAsync();
        }
    }

    // This fixture renders only the XAML tree backed by the temporary test Vault.
    private async Task RenderFixture(string folder)
    {
        string root = Path.Combine(folder, "研究ノート");
        Directory.CreateDirectory(root);
        await Switch(root);
        var sample = new Dictionary<string,string> {
            ["プロジェクト/企画.md"] = "# 企画のメモ\n\n[[海辺のフィールドワーク]]",
            ["プロジェクト/海辺のフィールドワーク.md"] = "# 海辺のフィールドワーク\n\n日の出前の浜辺を歩く。風の向きが変わるころ、砂浜に残る小さな足跡を記録する。\n\n## 観察のポイント\n\n潮位と光の変化を [[観察日誌]] に書く。\n岩場では **足元の安全** を確認する。\n\n## 持ちもの\n\n- [x] 筆記用具とスケッチブック\n- [ ] 双眼鏡\n- [ ] 潮汐表のコピー\n\n次の調査は [[企画]] を参照。\n",
            ["資料/文献リスト.md"] = "# 文献リスト", ["資料/用語集.md"] = "# 用語集",
            ["観察日誌.md"] = "# 観察日誌\n\n[[海辺のフィールドワーク]]",["週の予定.md"] = "# 週の予定"
        };
        foreach (var (path,text) in sample) await vault.Save(new Note(path,text,""));
        await Refresh();
        await Open("観察日誌.md");
        await Open("プロジェクト/海辺のフィールドワーク.md");
        SelectMode("live");
        Editor.TextDocument.Selection.SetRange(current!.Text.Length, current.Text.Length);
        await Render();
        await UpdateBacklinks();
        await CaptureFixture("preview");
        Shell.RequestedTheme = ElementTheme.Light;
        UpdateTitle();
        SelectMode("read");
        await Render();
        await CaptureFixture("reading");
        Query.Text = "小さな足跡";
        await CommitSearch();
        await Open(current.Path, query: Query.Text);
        await Render();
        await CaptureFixture("search");
        SelectMode("source");
    }
    private async Task CaptureFixture(string mode, UIElement? target = null)
    {
        await Task.Delay(250);
        Shell.UpdateLayout();
        var surface = new RenderTargetBitmap();
        await surface.RenderAsync(target ?? Shell);
        var pixels = await surface.GetPixelsAsync();
        var bytes = new byte[pixels.Length];
        using (var reader = DataReader.FromBuffer(pixels)) reader.ReadBytes(bytes);
        string preview = Path.Combine(Path.GetTempPath(), $"sanukite-{mode}-{Environment.ProcessId}.png");
        using var file = File.Open(preview,FileMode.Create,FileAccess.ReadWrite);
        using var dest = file.AsRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId,dest);
        encoder.SetPixelData(BitmapPixelFormat.Bgra8,BitmapAlphaMode.Premultiplied,
            (uint)surface.PixelWidth,(uint)surface.PixelHeight,96,96,bytes);
        await encoder.FlushAsync();
    }
}
