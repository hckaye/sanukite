using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // What happens while something else is still on its way: a save, a file that is copied, names for a link.
    private async Task CheckMeanwhile(string folder, Action<bool, string> check)
    {
        const string text = "一行目\n二行目\n三行目\n四行目\n五行目\n";
        SelectMode("live");
        var doc = Editor.TextDocument;
        async Task<int> Drafts(string path) => (await vault.Call<Revision[]>("drafts")).Count(d => d.Path == path);

        // Another program writes another line of the same note.
        var note = await vault.Save(new("合わせる.md", text, ""));
        await Open(note.Path);
        doc.Selection.SetRange(text.Length, text.Length);
        Insert("六行目");
        await Task.Yield();
        await vault.Save(note with { Text = "外の" + text });
        doc.Selection.SetRange(4, 7);
        await Save();
        check(Source() == "外の" + text + "六行目" && !dirty && blockedReason == null && (await vault.Read(note.Path)).Text == Source(),
            "Changes to different lines are joined without a question");
        check(doc.Selection.StartPosition == 6 && doc.Selection.EndPosition == 9 && await Drafts(note.Path) == 0, "The selection stays at its words, and no draft stays");
        doc.Undo();
        check(Source() == text + "六行目", "What came from outside is one step of Undo");
        doc.Redo();
        await Task.Yield();
        await Save();

        // Somebody writes on while the save is on its way.
        note = current!;
        await vault.Save(note with { Text = note.Text.Replace("二行目", "二行目。") });
        doc.Selection.SetRange(Source().Length, Source().Length);
        Insert("、つ");
        await Task.Yield();
        var saving = Save();
        Insert("づき");
        await Task.Yield();
        await saving;
        check(dirty && Source().EndsWith("六行目、つづき"), "What is written during a save stays");
        await Save();
        check(!dirty && Source() == "外の" + text.Replace("二行目", "二行目。") + "六行目、つづき" && (await vault.Read(note.Path)).Text == Source() &&
            await Drafts(note.Path) == 0, "The next save joins it with the changes of the other side");

        // Both changed the same line. It is tried again until it works, and then the notice goes.
        note = current!;
        await vault.Save(note with { Text = note.Text.Replace("五行目", "五行目？") });
        doc.Selection.SetRange(Source().IndexOf("五行目", StringComparison.Ordinal) + 3, Source().IndexOf("五行目", StringComparison.Ordinal) + 3);
        Insert("！");
        await Task.Yield();
        string mine = Source();
        await CheckExternal();
        check(dirty && Source() == mine && Notice is { IsOpen: true, ActionButton: Button { Content: "別のノートに保存…" } } &&
            Notice.Message.StartsWith("書いているあいだに") && autosave.IsEnabled && Recovery.Visibility == Microsoft.UI.Xaml.Visibility.Visible,
            "A change of the same line asks, and the save is tried again");
        Notice.IsOpen = false;
        await SaveOrTell(finished: false, asked: false);
        check(!Notice.IsOpen, "The timer does not say the same again");
        await File.WriteAllTextAsync(Path.Combine(vault.Root, note.Path), note.Text);
        await SaveOrTell(finished: false, asked: false);
        check(!dirty && blockedReason == null && (await vault.Read(note.Path)).Text == mine, "A save that failed works later");
        await Until(() => Task.FromResult(Recovery.Visibility == Microsoft.UI.Xaml.Visibility.Collapsed), "The button of the drafts leaves");

        // A file that takes long stands where it was dropped.
        check(TextChange.Moved(TextChange.Parts("ab", "aXb"), 1, first: true) == 1 && TextChange.Moved(TextChange.Parts("ab", "aXb"), 1) == 2,
            "A place can stay in front of what is written there");
        await Open((await vault.Save(new("待つ.md", "前：後", ""))).Path);
        doc.Selection.SetRange(2, 2);
        var found = new TaskCompletionSource<List<Incoming>>(TaskCreationOptions.RunContinuationsAsynchronously);
        var attaching = AttachAll(() => found.Task);
        Insert("続き");
        await Task.Yield();
        doc.Selection.SetRange(0, 0);
        Insert("頭");
        await Task.Yield();
        string outside = Path.Combine(folder, "別の場所", "待った.pdf");
        Directory.CreateDirectory(Path.GetDirectoryName(outside)!);
        await File.WriteAllTextAsync(outside, "%PDF-1.7\n%3\n");
        found.SetResult([new("待った.pdf", outside)]);
        await attaching;
        check(Source() == $"頭前：![[{session.AttachmentFolder}/待った.pdf]]続き後" && doc.Selection.StartPosition == 1 && landings.Count == 0,
            "A file lands where it was dropped, and the caret stays where someone writes");
        await Save();
        doc.Selection.SetRange(1, 1);
        found = new(TaskCreationOptions.RunContinuationsAsynchronously);
        attaching = AttachAll(() => found.Task);
        await Open(note.Path);
        found.SetResult([new("待った.pdf", outside)]);
        await attaching;
        check(landings.Count == 1 && !Source().Contains("待った"), "The link waits for its note");
        await Open("待つ.md");
        await Until(() => Task.FromResult(landings.Count == 0 && Source().StartsWith("頭![[")), "It is written when the note comes back");
        await Save();

        // The names belong to the letters that stand before the caret when the key comes.
        doc.Selection.SetRange(0, 0);
        Insert("[[合");
        await Task.Yield();
        candidates = [new("外から", "外から", "", "note")];
        (linkStart, candidatesAt) = (2, (2, serial - 1));
        check(!NamesFit && InName(), "Names for fewer letters are out of date");
        await CompleteNewest(VirtualKey.Enter);
        check(Source().StartsWith("[[合わせる]]"), "Enter takes the name for the letters that stand there");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();
    }

    // Rows and columns of a table, lines that change places, and the keys for them.
    private async Task CheckRows(Action<bool, string> check)
    {
        const string text = "前\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n1. 一\n2. 二\n3. 三\n\n- [ ] [[文書]] を読む";
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        SelectMode("live");
        await Open((await vault.Save(new("行と列.md", text, ""))).Path);
        var doc = Editor.TextDocument;
        void Does(string action, int at, string from, string to, string title)
        {
            doc.Selection.SetRange(at, at);
            string now = text.Replace(from, to);
            check(Format(action) && Snapshot() == now && now != text, title);
            doc.Undo();
            check(Snapshot() == text, title + ", and one Undo takes it back");
        }
        Does("rowBelow", At("1 |") + 1, "| 1 | 2 |", "| 1 | 2 |\n|  |  |", "A row below the caret");
        Does("columnDelete", At("2 |"), "| a | b |\n| --- | --- |\n| 1 | 2 |", "| a |\n| --- |\n| 1 |", "A column goes");
        Does("alignRight", At("a |"), "| --- | --- |", "| --: | --- |", "A column stands to the right");
        Does("lineDown", At("一") + 1, "1. 一\n2. 二", "1. 二\n2. 一", "A line changes places with the one below, and the numbers stay");
        Does("lineUp", At("三"), "2. 二\n3. 三", "2. 三\n3. 二", "A line goes up");
        Does("indent", At("二"), "2. 二\n3. 三", "    1. 二\n2. 三", "The items below an indented one close up");
        check(OneMore("a\nb\nc", 2, 3) == (0, 5) && OneMore("a", 0, 1) == (0, 1) && OneMore("a\n", 0, 1) == (0, 2), "The line above and the one below come along");
        doc.Selection.SetRange(0, 0);
        check(!InTable() && !Format("rowBelow") && !Format("lineUp") && Snapshot() == text, "Outside of a table and at the edge of the note nothing happens");
        doc.Selection.SetRange(At("1 |"), At("1 |"));
        check(InTable(), "The caret is in a table");
        var menu = (TextCommandBarFlyout)Editor.ContextFlyout;
        menu.ShowAt(Editor);
        await Until(() => Task.FromResult(menu.SecondaryCommands.OfType<AppBarButton>().Any(item => item is { Label: "表", Flyout: MenuFlyout { Items.Count: 11 } })),
            "The menu of the text has the rows and the columns of a table");
        menu.Hide();
        await Until(() => Task.FromResult(!menu.IsOpen), "The menu of the text closes");
        doc.Selection.SetRange(At("文書"), At("文書"));
        await Until(async () => { await Render(); return parsedAt == serial; }, "Parse of the task");
        check(TickLine() && Snapshot() == text.Replace("[ ]", "[x]"), "Ctrl+L ticks a task, also on a link");
        doc.Undo();
        string Keys(string id) => shortcuts.Single(pair => pair.Value.Id == id).Key.Display();
        check(Keys("Toggle task   Ctrl+Enter") == "Ctrl+L" && Keys("Move line up") == "Alt+↑" && Keys("Move line down") == "Alt+↓", "The new commands have their keys");
        await Task.Yield();
        await Save();
    }

    // A line of very many letters, and a picture that is written into the note.
    private async Task CheckLongLines(Action<bool, string> check)
    {
        string data = "data:image/png;base64," + new string('A', 90_000), many = string.Concat(Enumerable.Repeat("長い行", 20_000));
        check(LongLines.Brief($"a ![]({data}) b") == "a ![](data:image/png…) b" && LongLines.Brief("data:text/plain,a") == "data:text/plain,a" &&
            LongLines.Brief(data + "\n" + data) == "data:image/png…\ndata:image/png…", "Data in an address is cut behind its kind");
        string text = $"**前**\n\n**{many}**\n\n![図]({data})\n\n![]({data})\n\n**後**";
        string mode = prefs.Mode;
        SelectMode("live");
        var clock = System.Diagnostics.Stopwatch.StartNew();
        await Open((await vault.Save(new("長い行.md", text, ""))).Path);
        Editor.TextDocument.Selection.SetRange(1, 1);
        await Until(async () => { await Render(); return parsedAt == serial; }, "Live preview of long lines");
        check(!InlineStyles.Children.OfType<Grid>().Any(box => box.Tag is DrawnLine line && line.Text.Length > 8000), "A long line has no looks in live preview");
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of long lines");
        string said = string.Concat(Preview.Blocks.OfType<Microsoft.UI.Xaml.Documents.Paragraph>().SelectMany(p => p.Inlines)
            .OfType<Microsoft.UI.Xaml.Documents.Run>().Select(run => run.Text));
        check(said.Contains("**" + many + "**") && said.Contains("data:image/png…") && !said.Contains("AAAA") && said.EndsWith("後"),
            $"The reading view shows a long line as it is written, without the letters of a picture ({clock.ElapsedMilliseconds} ms)");
        check(Snapshot() == text && !dirty, "The note keeps every letter");
        SelectMode(mode);
        await CloseTab(current!.Path);
    }

    // Notes that other programs take away, and the tabs of notes and of pages beside each other.
    private async Task CheckPages(string folder, Action<bool, string> check)
    {
        string root = Directory.CreateDirectory(Path.Combine(folder, "起動")).FullName;
        var place = new Vault(root);
        var (one, two, three) = (await place.Save(new("一.md", "一", "")), await place.Save(new("二.md", "二", "")), await place.Save(new("三.md", "三", "")));
        var last = new VaultSession { Root = root, Active = two.Path, Tabs = [one.Path, two.Path, three.Path] };
        check((await place.FirstNote(last))?.Path == two.Path, "A vault opens with its last note");
        File.Delete(Path.Combine(root, two.Path));
        check((await place.FirstNote(last))?.Path == three.Path, "Without it the tab beside it opens");
        last.Tabs = [two.Path];
        check(await place.FirstNote(last) is { } other && other.Path != two.Path, "Without a tab the first note opens");
        File.Delete(Path.Combine(root, one.Path));
        File.Delete(Path.Combine(root, three.Path));
        check(await place.FirstNote(last) == null, "A vault without notes opens with a blank one");

        foreach (string name in new[] { "頁1.css", "頁2.css" }) await File.WriteAllTextAsync(Path.Combine(vault.Root, name), "a {}");
        var note = await vault.Save(new("頁の間.md", "# 間", ""));
        await Refresh();
        await OpenSheet("頁1.css");
        await Open(note.Path);
        await OpenSheet("頁2.css");
        int count = session.Tabs.Count;
        await CloseTab(note.Path);
        check(sheetVisible && sheet!.Path == "頁2.css" && current!.Path != note.Path && session.Tabs.Count == count - 1, "Closing the note behind a page leaves the page in front");
        await CloseOthers("頁2.css");
        check(sheetVisible && session.Tabs.SequenceEqual(["頁2.css"]) && Unwritten, "A page can be the only tab");
        await OpenSheet("頁1.css");
        check(session.Tabs.SequenceEqual(["頁2.css", "頁1.css"]), "A note without words has no tab behind a page");
        await CloseTab("頁1.css");
        check(sheetVisible && sheet!.Path == "頁2.css", "Without a note behind it a page gives way to the page beside it");
        File.Delete(Path.Combine(vault.Root, "頁1.css"));
        await OpenSheet("頁1.css");
        check(sheetVisible && sheet!.Path == "頁2.css" && Notice.Message == "「頁1.css」は削除されました。", "A page that is gone leaves the open one in place");
        Notice.IsOpen = false;
        await CloseTab("頁2.css");
        check(!sheetVisible && session.Tabs.Count == 1 && current!.Path == session.Tabs[0], "The new note gets its tab when it is shown");
        await Open(note.Path);
        await OpenSheet("頁2.css");
        await Open(note.Path);
        await CloseTab(note.Path);
        check(sheetVisible && sheet!.Path == "頁2.css", "A page beside a closed note opens");
        await CloseTab("頁2.css");
        File.Delete(Path.Combine(vault.Root, "頁2.css"));
        await Refresh();

        // The page that is read belongs to the note, whatever its name is now.
        string mode = prefs.Mode;
        await Open(note.Path);
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view before a new name");
        await Navigate(() => RenameNote(current!, "頁の後.md"));
        check(TopOf(true, PageView(true)!) != null && LineOn(true, PageView(true)!, 0) != null, "A renamed note can be searched and followed in the reading view");
        Notice.IsOpen = false;
        SelectMode(mode);
    }
}
