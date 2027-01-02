using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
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
        check(!Copying && !Source().Contains("待った") && (await vault.Read("待つ.md")).Text.StartsWith($"頭![[{session.AttachmentFolder}/待った.pdf]]前"), "A note that was left gets its link in the file");
        await Open("待つ.md");
        check(Source().StartsWith("頭![[") && !dirty, "It is there when the note comes back");
        const string grid = "| a | b |\n| --- | --- |\n| 1 | 2 |";
        await Open((await vault.Save(new("表だけ.md", grid, ""))).Path);
        doc.Selection.SetRange(grid.Length, grid.Length);
        found = new(TaskCreationOptions.RunContinuationsAsynchronously);
        attaching = AttachAll(() => found.Task);
        await Open("待つ.md");
        string below = Path.Combine(folder, "別の場所", "表の下.pdf");
        await File.WriteAllTextAsync(below, "%PDF-1.7\n%5\n");
        found.SetResult([new("表の下.pdf", below), new("表の下.pdf", below)]);
        await attaching;
        string link = $"![[{session.AttachmentFolder}/表の下.pdf]]";
        check((await vault.Read("表だけ.md")).Text == $"{grid}\n\n{link}\n{link}", "Links come below the table of a note that was left");
        string provisional = Blank().Path;
        LoadNote(new(provisional, "", ""));
        found = new(TaskCreationOptions.RunContinuationsAsynchronously);
        attaching = AttachAll(() => found.Task);
        await Open("待つ.md");
        found.SetResult([new("待った.pdf", outside)]);
        await attaching;
        check(!Copying, "The link is written");
        await Until(async () =>
        {
            await vault.Run("index");
            return (await vault.Call<string[]>("backlinks", new() { ["path"] = $"{session.AttachmentFolder}/待った.pdf" })).Length == 2;
        }, "A new note that was left without words begins with its file");
        LoadNote(Blank());
        var late = new TaskCompletionSource<List<Incoming>>(TaskCreationOptions.RunContinuationsAsynchronously);
        found = new(TaskCreationOptions.RunContinuationsAsynchronously);
        attaching = AttachAll(() => found.Task);
        var second = AttachAll(() => late.Task);
        await Open("待つ.md");
        string other = Path.Combine(folder, "別の場所", "もう一つ.pdf");
        await File.WriteAllTextAsync(other, "%PDF-1.7\n%4\n");
        int notes = (await vault.Call<string[]>("list")).Length;
        found.SetResult([new("もう一つ.pdf", other)]);
        late.SetResult([new("待った.pdf", outside)]);
        await Task.WhenAll(attaching, second);
        check(!Copying && landings.Count == 0, "Both links are written");
        await vault.Run("index");
        string[] holders = await vault.Call<string[]>("backlinks", new() { ["path"] = $"{session.AttachmentFolder}/もう一つ.pdf" });
        check(holders.Length == 1 && (await vault.Call<string[]>("list")).Length == notes + 1 &&
            (await vault.Read(holders[0])).Text is var both && both.Contains("もう一つ.pdf]]") && both.Contains("待った.pdf]]"), "Two lots of files for one new note stay in one note");

        // A new note gets its name while someone fills in a property.
        LoadNote(Blank());
        Insert("名前の来る紙");
        await Task.Yield();
        provisional = current!.Path;
        var adding = EditProperties();
        var form = await Opened("プロパティを追加");
        await Save();
        check(current!.Path == "名前の来る紙.md" && current.Path != provisional, "The note gets its name behind the dialog");
        TextBox Field(string name) => Inside(form).OfType<TextBox>().Single(box => box.Header as string == Tr(name));
        Field("Property name").Text = "季節";
        Field("Value").Text = "冬";
        var keep = Inside(form).OfType<Button>().Single(button => button.Content as string == "保存");
        await Until(() => Task.FromResult(keep.IsEnabled), "A property with a name");
        ((IInvokeProvider)new ButtonAutomationPeer(keep)).Invoke();
        await adding;
        check(Snapshot() == "---\n季節: \"冬\"\n---\n名前の来る紙", "The property reaches the note under its new name");
        await Task.Yield();
        await Save();
        await Open("待つ.md");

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
        doc.Selection.SetRange(0, 0);
        Insert("[[合");
        await Task.Yield();
        string rest = Source()[3..];
        var naming = CompleteNewest(VirtualKey.Enter);
        var again = CompleteNewest(VirtualKey.Enter);
        Insert("と書く");
        await Task.Yield();
        await naming;
        await again;
        check(Source() == "[[合わせる]]\nと書く" + rest && doc.Selection.StartPosition == 12, "What is written before the names come stays behind the name, and no key is lost");
        check(Finish("[[合", "[[合う", 2, 3, 4, "合わせる") == (2, 4, "合わせる]]う", 8, 9) && Finish("[[合|別]] 後", "[[合う|別]] 後", 2, 3, 4, "合わせる") == (2, 8, "合わせる|別]]う", 10, 11) &&
            Finish("[[合", "[[", 2, 3, 2, "合わせる") == null, "A late name takes its own letters and no others");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        doc.Selection.SetRange(0, 0);
        Insert("```\n[[合");
        await Task.Yield();
        await CompleteNewest(VirtualKey.Enter);
        check(Source().StartsWith("```\n[[合\n"), "In code the key breaks the line");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();
    }

    // Tags are offered in the list of the notes and taken with the same keys.
    private async Task CheckTags(Action<bool, string> check)
    {
        check(TypedStart("a #b", 4) == 3 && TypedStart("# b", 3) == -1 && TypedStart("a #", 3) == -1 && TypedStart("#a\u3000b", 4) == -1 && TypedStart("[[a#b", 5) == 2,
            "A tag begins behind its sign, and headings of a note belong to the link");
        check(Finish("#印", "#印 後", 1, 2, 4, "印影") == (1, 4, "印影 後", 3, 5), "A late tag takes its own letters and no others");
        await vault.Save(new("札.md", "#印影 #印影/海\n", ""));
        await vault.Run("index");
        SelectMode("source");
        await Open((await vault.Save(new("札を書く.md", " 後ろ\n", ""))).Path);
        var doc = Editor.TextDocument;
        async Task Write(string words, int at)
        {
            long was = serial;
            doc.Selection.SetRange(at, at);
            Insert(words);
            await Until(() => Task.FromResult(serial > was), "The text control tells of its change");
        }
        check(await NamesFor(vault, "#印", 1, 2) is [{ Insert: "印影", Label: "#印影", Detail: "1", Kind: "tag" }, { Insert: "印影/海" }] &&
            await NamesFor(vault, "[語](#印", 5, 6) is [], "Tags are found by their first letters, and an address is none");
        await Write("#印", 0);
        long count = serial;
        await CompleteNewest(VirtualKey.Enter);
        await Until(() => Task.FromResult(serial > count), "The change of the chosen tag");
        check(Source() == "#印影 後ろ\n" && doc.Selection.StartPosition == 3, "Enter takes the tag without a space behind it");
        doc.Undo();
        check(Source() == "#印 後ろ\n", "A chosen tag is one step of Undo");
        doc.Redo();
        await Until(() => Task.FromResult(Snapshot() == "#印影 後ろ\n"), "The tag comes back");
        doc.Selection.SetRange(3, 3);
        await CompleteNewest(VirtualKey.Enter);
        check(Source() == "#印影\n 後ろ\n", "Behind a complete tag the key breaks the line");
        FocusEditor();
        if (Editor.FocusState != Microsoft.UI.Xaml.FocusState.Unfocused)
        {
            Task Offered(string what) => Until(() => Task.FromResult(CompletionBox is { IsOpen: true } && candidates is [{ Insert: "印影" }, ..] && NamesFit), what);
            await Write("#印", Source().Length);
            await Offered("Tags open in the list");
            Dismiss();
            await Write("影/", Source().Length);
            string text = Snapshot();
            await UpdateCompletions(text, text.Length);
            check(suggests && candidates.Length == 0 && CompletionBox is not { IsOpen: true } && !EditKey(VirtualKey.Enter) &&
                await NamesFor(vault, text, TypedStart(text, text.Length), text.Length) is [{ Insert: "印影/海" }], "After Escape the same tag gets no list, and Enter breaks the line");
            await Write(" #印", text.Length);
            await Offered("The next tag has its list again");
            count = serial;
            Complete(candidates[0].Insert);
            await Until(() => Task.FromResult(serial > count), "The change of the tag from the list");
            check(Source() == text + " #印影" && CompletionBox is not { IsOpen: true }, "A tag from the list completes the letters");
            await Write("\n[[札", Source().Length);
            await Until(() => Task.FromResult(CompletionBox is { IsOpen: true } && candidates is [{ Kind: "note" }, ..] && NamesFit), "Notes open in the list");
            Dismiss();
            await Write("を", Source().Length);
            text = Snapshot();
            await UpdateCompletions(text, text.Length);
            check(suggests && candidates.Length == 0 && await NamesFor(vault, text, TypedStart(text, text.Length), text.Length) is not [], "After Escape the same link gets no list");
        }
        await Save();
        SelectMode("live");
    }

    // The tab of a new note, which has no file and no name yet.
    private async Task CheckUnnamed(Action<bool, string> check)
    {
        string[] tabs = [.. session.Tabs];
        SelectMode("live");
        if (Notice != null) Notice.IsOpen = false;
        LoadNote(Blank());
        string open = current!.Path;
        int count = session.Tabs.Count;
        await OpenTab(open);
        check(current?.Path == open && session.Tabs.Contains(open) && session.Tabs.Count == count && Notice is not { IsOpen: true },
            "A new note without words keeps its tab when that is pressed");
        Insert("名を待つ紙\n\n## 終わり\n");
        await Task.Yield();
        await OpenTab(open);
        check(current is { Path: "名を待つ紙.md", Version.Length: > 0 } && session.Tabs.Count == count && Notice is not { IsOpen: true }, "One with words gets its name and stays");
        LoadNote(Blank());
        Insert("自分へのリンク\n\n## 終わり\n");
        await Task.Yield();
        await Follow("#終わり");
        check(current?.Path == "自分へのリンク.md" && Here.Caret == Source().IndexOf("## 終わり", StringComparison.Ordinal) && Notice is not { IsOpen: true },
            $"A link to a heading of a new note leads there ({current?.Path}; {Here.Caret}; {(Notice is { IsOpen: true } ? Notice.Message : "")})");
        string[] Loose() => [.. session.Tabs.Where(tab => !session.Pinned.Contains(tab))];
        LoadNote(Blank());
        open = current!.Path;
        await CloseOthers(open);
        check(current?.Path == open && Loose().SequenceEqual([open]), "A new note without words can be the only tab");
        await Open("名を待つ紙.md");
        LoadNote(Blank());
        Insert("残る紙");
        await Task.Yield();
        await CloseOthers(current!.Path);
        check(current?.Path == "残る紙.md" && Loose().SequenceEqual(["残る紙.md"]), "One that gets its name by this too");
        session.Tabs = [.. tabs.Where(tab => tab != "残る紙.md"), "残る紙.md"];
        await Refresh();
        UpdateTitle();
    }

    // Another program takes the open note away for a moment, gives it another name or deletes it.
    private async Task CheckVanished(Action<bool, string> check)
    {
        const string first = "流れる紙.md", second = "岸/着いた紙.md";
        string At(string path) => Path.Combine(vault.Root, path);
        check(NextPause(0, 100) == 5000 && NextPause(5000, 100) == 10_000 && NextPause(40_000, 100) == 60_000 && NextPause(60_000, 100_000) == 0,
            "A folder that reports no changes is asked again later each time");
        SelectMode("live");
        await Open((await vault.Save(new("隣の紙.md", "隣", ""))).Path);
        await Open((await vault.Save(new(first, "一枚の紙が流れる\n終わり", ""))).Path);
        var doc = Editor.TextDocument;
        int tab = session.Tabs.IndexOf(first);
        doc.Selection.SetRange(3, 5);
        if (Notice != null) Notice.IsOpen = false;
        byte[] bytes = await File.ReadAllBytesAsync(At(first));
        File.Delete(At(first));
        var looking = CheckExternal();
        await Task.Delay(300);
        await File.WriteAllBytesAsync(At(first), bytes);
        await looking;
        check(current?.Path == first && session.Tabs.IndexOf(first) == tab && Notice is not { IsOpen: true }, "A note that was away for a moment stays open");

        Directory.CreateDirectory(At("岸"));
        File.Move(At(first), At(second));
        await CheckExternal();
        check(current?.Path == second && session.Active == second && session.Tabs.IndexOf(second) == tab && !session.Tabs.Contains(first) &&
            doc.Selection.StartPosition == 3 && doc.Selection.EndPosition == 5 && Notice is { IsOpen: true, Message: "「流れる紙」は「着いた紙」になりました。" },
            "A note that another program moved is followed, and the selection stays");
        await vault.Run("index");
        File.Move(At(second), At(first));
        doc.Selection.SetRange(Source().Length, Source().Length);
        Insert("、そして続く");
        await Task.Yield();
        var saving = SaveOrTell(finished: false);
        await Task.Delay(500);
        check(dirty && blockedReason != null && !Notice!.Message.StartsWith("保存できませんでした"), "What is written here waits for its note, and nothing is said before the search ends");
        await saving;
        string text = Source();
        check(!dirty && Notice!.Message == "「着いた紙」は「流れる紙」になりました。" && current?.Path == first && text.EndsWith("続く") && (await vault.Read(first)).Text == text &&
            !(await vault.Call<Revision[]>("drafts")).Any(draft => draft.Path is first or second), "It is saved where the note is now, and no draft stays");

        doc.Selection.SetRange(4, 4);
        FocusEditor();
        File.Delete(At(first));
        await CheckExternal();
        check(current?.Path != first && !session.Tabs.Contains(first) && !HasFocus(Editor) && Notice is { IsOpen: true, Message: "「流れる紙」は削除されました。" },
            "The note beside a deleted one opens without the keyboard");
        if (HasFocus(KeyRest))
        {
            windowActive = false;
            Editor.Focus(Microsoft.UI.Xaml.FocusState.Programmatic);
            await Task.Delay(50);
            check(resting && KeyRest.Visibility == Microsoft.UI.Xaml.Visibility.Visible, "The keyboard has its place while another window is in front");
            windowActive = true;
            RestAgain();
            await Until(() => Task.FromResult(HasFocus(KeyRest) && !returning), "It rests again on the way back");
            FocusEditor();
            check(!resting && HasFocus(Editor) && KeyRest.Visibility == Microsoft.UI.Xaml.Visibility.Collapsed, "A command takes the keyboard back to the text");
        }
        ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice!.ActionButton)).Invoke();
        await Until(() => Task.FromResult(!navigating && current?.Path == first), "Undo brings a deleted note back");
        check(Source() == text && doc.Selection.StartPosition == 4 && session.Tabs.IndexOf(first) == tab && (await vault.Read(first)).Text == text &&
            !recentlyClosed.Any(closed => closed.Path == first), "It opens at its place again");
        doc.Selection.SetRange(0, 0);
        Insert("頭");
        await Task.Yield();
        File.Delete(At(first));
        await SaveOrTell(finished: false);
        check(dirty && Notice is { IsOpen: true, Message: "「流れる紙」は削除されました。", ActionButton: Button { Content: "別のノートに保存…" } }, "A save whose file is nowhere says so and keeps the text");
        await SaveAsAnother();
        check(!dirty && Source() == "頭" + text, "It becomes a note of its own");

        bool active = windowActive;
        windowActive = false;
        Message("知らせ", awaits: true);
        check(Notice.IsOpen && !leaving.IsEnabled, "News about the open note waits while another window is in front");
        windowActive = true;
        LeaveSoon();
        check(leaving.IsEnabled && leaving.Interval.TotalMilliseconds == 6000, "Its time begins on the way back");
        windowActive = active;
        Notice.IsOpen = false;
        await CheckMovedTabs(check);
    }

    // The tabs behind the open note, when another program moves or deletes their files.
    private async Task CheckMovedTabs(Action<bool, string> check)
    {
        string At(string path) => Path.Combine(vault.Root, path);
        check(MovedFolder("甲/一.md", "乙/一.md") == ("甲", "乙") && MovedFolder("甲/内/一.md", "乙/内/一.md") == ("甲", "乙") && MovedFolder("甲/一.md", "一.md") == ("甲", "") &&
            MovedFolder("一.md", "甲/一.md") == ("", "甲") && MovedFolder("甲/一.md", "甲/二.md") == null, "What the ends of two paths tell about their folders");
        foreach (string name in new[] { "一", "二", "三" }) await Open((await vault.Save(new($"棚/内/{name}.md", $"棚の{name}", ""))).Path);
        await File.WriteAllTextAsync(At("棚/頁.css"), "b {}");
        session.Tabs.Add("棚/頁.css");
        await Open("棚/内/一.md");
        await vault.Run("index");
        Directory.Move(At("棚"), At("蔵"));
        await CheckExternal();
        await CheckTabs();
        check(current?.Path == "蔵/内/一.md" && new[] { "蔵/内/二.md", "蔵/内/三.md", "蔵/頁.css" }.All(session.Tabs.Contains) &&
            !session.Tabs.Any(tab => Within(tab, "棚")), "The other tabs go along with their folder");
        await Open("隣の紙.md");
        await vault.Run("index");
        Directory.Move(At("蔵"), At("棚"));
        seen.Clear();
        await CheckTabs();
        check(new[] { "棚/内/一.md", "棚/内/二.md", "棚/内/三.md", "棚/頁.css" }.All(session.Tabs.Contains) && !session.Tabs.Any(tab => Within(tab, "蔵")),
            "Tabs behind the open note are followed too, also when nobody has read them");
        await vault.Run("index");
        File.Move(At("棚/内/二.md"), At("二の行き先.md"));
        await Open("棚/内/二.md");
        check(current?.Path == "二の行き先.md" && !session.Tabs.Contains("棚/内/二.md"), "A tab opens its note where another program put it");

        // One went to another folder and changed after it was read here. Of the others one stays gone, although
        // a note and a page of the same names stand there.
        foreach (string name in new[] { "行く", "消える" }) await Open((await vault.Save(new($"甲/{name}.md", $"甲の{name}", ""))).Path);
        await File.WriteAllTextAsync(At("甲/頁.css"), "b {}");
        session.Tabs.Add("甲/頁.css");
        await Open("隣の紙.md");
        Directory.CreateDirectory(At("乙"));
        await File.WriteAllTextAsync(At("乙/消える.md"), "乙のもの");
        await File.WriteAllTextAsync(At("乙/頁.css"), "i {}");
        await File.WriteAllTextAsync(At("甲/行く.md"), "甲の行く先");
        await vault.Run("index");
        File.Move(At("甲/行く.md"), At("乙/行く.md"));
        File.Delete(At("甲/消える.md"));
        File.Delete(At("甲/頁.css"));
        await CheckTabs();
        check(session.Tabs.Contains("乙/行く.md") && new[] { "甲/消える.md", "甲/頁.css" }.All(session.Tabs.Contains) &&
            !session.Tabs.Contains("乙/消える.md") && !session.Tabs.Contains("乙/頁.css"), "A note is followed by what it says, and a deleted one is no other of the same name");
        foreach (string tab in new[] { "乙/行く.md", "甲/消える.md", "甲/頁.css" }) await CloseTab(tab);

        if (Notice != null) Notice.IsOpen = false;
        byte[] bytes = await File.ReadAllBytesAsync(At("棚/内/三.md"));
        File.Delete(At("棚/内/三.md"));
        var opening = Open("棚/内/三.md");
        await Task.Delay(300);
        await File.WriteAllBytesAsync(At("棚/内/三.md"), bytes);
        await opening;
        check(current?.Path == "棚/内/三.md" && Notice is not { IsOpen: true }, "A tab whose file was away for a moment opens");
        await Open("隣の紙.md");
        File.Delete(At("棚/内/三.md"));
        await Open("棚/内/三.md");
        check(current?.Path == "隣の紙.md" && !session.Tabs.Contains("棚/内/三.md") && Notice is { IsOpen: true, Message: "「三」は削除されました。" }, "A tab whose file is gone leaves");
        await ReopenTab();
        check(current?.Path != "棚/内/三.md" && recentlyClosed.Any(tab => tab.Path == "棚/内/三.md"), "It is kept among the closed ones");
        await File.WriteAllBytesAsync(At("棚/内/三.md"), bytes);
        await ReopenTab();
        check(current?.Path == "棚/内/三.md", "It opens again once its file is back");

        await Open("隣の紙.md");
        await vault.Run("index");
        File.Move(At("棚/内/一.md"), At("一の行き先.md"));
        await LookForLast(vault, "棚/内/一.md");
        check(current?.Path == "一の行き先.md" && Notice is { IsOpen: true, Message: "「一」は「一の行き先」になりました。" }, "The last note is found at the start under its new name");
        foreach (string tab in new[] { "棚/頁.css", "棚/内/三.md", "二の行き先.md" }) await CloseTab(tab);
        Notice!.IsOpen = false;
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
        doc.Selection.SetRange(At("1 |"), At("1 |") + 1);
        check(ContinueList() && Snapshot() == text.Replace("| 1 | 2 |", "| 1 | 2 |\n|  |  |"), "Enter on a selected cell goes to the next row and keeps its words");
        doc.Undo();
        doc.Selection.SetRange(At("前"), At("1 |") + 1);
        check(!ContinueList() && Snapshot() == text, "Enter keeps its meaning for a selection of several lines");
        bool Can(string title) => TableMenu(() => { }).Items.OfType<MenuFlyoutItem>().Single(item => item.Text == title).IsEnabled;
        doc.Selection.SetRange(At("a |"), At("a |"));
        check(!Can("行を削除") && Can("列を削除") && Can("下に行を挿入"), "The heading row cannot be deleted from the menu");
        ChangeTable("rowDelete");
        check(Notice is { IsOpen: true, Message: "見出しの行は削除できません。" } && Snapshot() == text, "The command says why");
        Notice!.IsOpen = false;
        doc.Selection.SetRange(At("1 |"), At("1 |"));
        check(InTable() && Can("行を削除"), "The caret is in a table");
        string[] usual = ["ノートを削除…", "太字"], rows = ["行を削除", "列を削除"];
        check(CommandsFor(usual, rows, "削除", false).SequenceEqual(["ノートを削除…", "行を削除", "列を削除"]) && CommandsFor(usual, rows, "", false).SequenceEqual(usual) &&
            CommandsFor(usual, rows, "", true).Length == 4, "The commands for a table stand behind the others");
        string[] moves = CommandsFor([.. Commands().Where(command => !command.Table).Select(command => command.Title)], [], "移動", false);
        check(moves[0] == "移動…" && moves[^2..].SequenceEqual(["行を上へ移動", "行を下へ移動"]), "The word for moving finds the command for the note before those for lines");
        var also = Commands().Where(command => command.Also != null).ToDictionary(command => command.Title, command => command.Also!);
        check(new[] { ("表を挿入", "表"), ("引用を挿入", "引用"), ("コードを挿入", "コードブロック"), ("線を挿入", "区切り線") }.All(pair =>
            CommandsFor([.. also.Keys], [], pair.Item1, false, also).SequenceEqual([pair.Item2])) && CommandsFor([.. also.Keys], [], "挿入 表", false, also).SequenceEqual(["表"]),
            "What is called insert elsewhere finds its command");
        check(InRow(text, At("1 |")) && InRow("  | a", 4) && InRow("> | a", 4) && InRow("> > | a", 7) && !InRow("> a | b", 4) && !InRow(text, At("一")) && !InRow("|\na", 2),
            "A row of a table begins with a bar, also in a quote");
        string open = current!.Path;
        const string bare = "a | b\n--|--\n甲 | 乙\n\nc | d\n\n> | e | f |\n> |--|--|\n> | 丙 | 丁 |";
        int In(string words) => bare.IndexOf(words, StringComparison.Ordinal);
        await Open((await vault.Save(new("線のない表.md", bare, ""))).Path);
        bool lists = prefs.ContinueLists;
        prefs.ContinueLists = false;
        for (int turn = 0; turn < 2; ++turn)
        {
            // First before the parse, then after it.
            if (turn == 1) await Until(async () => { await Render(); return parsedAt == serial; }, "Parse of the tables");
            doc.Selection.SetRange(In("甲"), In("甲") + 1);
            check(OnRow(bare, In("甲")), "A row without a bar at its start is one of its table");
            check(ContinueList() && Snapshot() == bare.Replace("甲 | 乙", "甲 | 乙\n|  |  |"), "Enter on its cell keeps the words, also when lists do not go on");
            doc.Undo();
            doc.Selection.SetRange(In("c |"), In("c |") + 1);
            check(!OnRow(bare, In("c |")) && !ContinueList() && Snapshot() == bare, "A bar between words makes no row");
            doc.Selection.SetRange(In("丙"), In("丙") + 1);
            check(ContinueList() && Snapshot() == bare + "\n> |  |  |", "Enter goes on in a table in a quote");
            doc.Undo();
        }
        prefs.ContinueLists = lists;
        await Task.Yield();
        await Save();
        await Open(open);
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
            LongLines.Brief($"<{data}>\n[a]: {data}\n<img src=\"{data}\">") == "<data:image/png…>\n[a]: data:image/png…\n<img src=\"data:image/png…\">", "Data in an address is cut behind its kind");
        string prose = "data:" + many[..600], listed = "data:a/b," + new string('あ', 600);
        check(LongLines.Brief(prose) == prose && LongLines.Brief($"[a]({prose})") == $"[a]({prose})" && LongLines.Brief(listed) == listed && LongLines.Brief($"（{data}）") == $"（{data}）",
            "Words after \"data:\" that are no address stay");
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

    // Attachments among the notes of the list.
    private async Task CheckListed(Action<bool, string> check)
    {
        static void Press(Button button) => ((IInvokeProvider)new ButtonAutomationPeer(button)).Invoke();
        static Button Named(ContentDialog dialog, string words) => Inside(dialog).OfType<Button>().Single(button => button.Content as string == words);
        void Put(string path, string words)
        {
            string place = Path.Combine(vault.Root, path);
            Directory.CreateDirectory(Path.GetDirectoryName(place)!);
            File.WriteAllText(place, words);
        }
        string Shown(string folder) => string.Join(" ", visibleRows.Where(row => ParentPath(row.Path) == folder).Select(row => row.Title + row.Place));
        Row Entry(string path) => visibleRows.Single(row => row.Path == path);
        Put("絵だけ/a.mp3", "音");
        Put("絵だけ/b.png", "絵");
        Put("混ぜる/1.png", "一");
        Put("混ぜる/3.pdf", "三");
        await vault.Save(new("混ぜる/2.md", "二", ""));
        await vault.Save(new("絵を見る.md", "![[絵だけ/b.png]]", ""));
        await Refresh();
        ExpandAll();
        var line = visibleRows.Single(row => row.Unlisted && ParentPath(row.Path) == "絵だけ");
        check(Shown("絵だけ") == "添付ファイル 2件" && Shown("混ぜる") == "2" && !line.Editable && line.ToString().EndsWith("添付ファイルを表示") &&
            FileMenu(line).Items.OfType<MenuFlyoutItem>().Any(item => item.Text == "新規ノート"), "A folder with attachments only tells how many it has");
        SelectRow(line);
        check(session.ShowAttachments && Shown("絵だけ") == "a.mp3 b.png" && Shown("混ぜる") == "1.png 2 3.pdf" && !visibleRows.Any(row => row.Unlisted) &&
            Entry("絵だけ/a.mp3").Glyph != Entry("絵だけ/b.png").Glyph, "A press on it shows the attachments among the notes");
        check(FileMenu(null).Items.OfType<ToggleMenuFlyoutItem>().Single().IsChecked, "The menu of the list has the same choice");
        var words = FileMenu(Entry("絵だけ/b.png")).Items.OfType<MenuFlyoutItem>().Select(item => item.Text).ToArray();
        check(new[] { "開く", "リンクをコピー", "名前を変更…", "移動…", "エクスプローラーで表示", "削除…" }.All(words.Contains) && !words.Contains("複製") &&
            !words.Contains("ブックマークに追加") && LinkFor(Entry("絵だけ/b.png")) == "![[絵だけ/b.png]]", "The menu of an attachment");

        var renaming = FromTree(() => RenameEntry(Entry("絵だけ/b.png")));
        var dialog = await Opened("名前を変更");
        var input = Inside(dialog).OfType<TextBox>().Single();
        check(input.Text == "b.png", "The name of an attachment has its ending");
        input.Text = "岸";
        await Until(() => Task.FromResult(Named(dialog, "保存").IsEnabled), "A new name");
        Press(Named(dialog, "保存"));
        await renaming;
        check(File.Exists(Path.Combine(vault.Root, "絵だけ", "岸.png")) && Notice.Message == "「岸.png」の名前を変え、1件のノートのリンクを直しました。" &&
            (await vault.Read("絵を見る.md")).Text == "![[絵だけ/岸.png]]", "The ending stays when nobody types it, and the note shows the picture under its new name");
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && File.Exists(Path.Combine(vault.Root, "絵だけ", "b.png"))), "Undo gives an attachment its name back");
        check((await vault.Read("絵を見る.md")).Text == "![[絵だけ/b.png]]", "The note shows it under that name again");
        await Navigate(() => MoveInto(Entry("絵だけ/a.mp3"), "混ぜる"));
        check(File.Exists(Path.Combine(vault.Root, "混ぜる", "a.mp3")) && Notice.Message == "「混ぜる」に移動しました。" && Shown("混ぜる").Contains("a.mp3"), "An attachment moves into a folder");

        var deleting = FromTree(() => DeleteEntry(Entry("絵だけ/b.png")));
        dialog = await Opened("添付ファイルを削除しますか？");
        check(Inside(dialog).OfType<TextBlock>().Any(part => part.Text.StartsWith("「b.png」を削除しますか？\n1件のノートがリンクしています。")), "The question before an attachment goes says what shows it");
        Press(Named(dialog, "削除"));
        await deleting;
        var gone = await vault.Call<Missing>("missingNote", new() { ["path"] = "絵だけ/b.png" });
        check(!File.Exists(Path.Combine(vault.Root, "絵だけ", "b.png")) && gone is { Text: null, Size: > 0 } && Notice.Message == "「b.png」を削除しました。", "A deleted attachment can be restored");
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && File.Exists(Path.Combine(vault.Root, "絵だけ", "b.png")) && visibleRows.Any(row => row.Path == "絵だけ/b.png")), "Undo restores an attachment");

        using (var large = File.Create(Path.Combine(vault.Root, "絵だけ", "大.png"))) large.SetLength(LargestAttachment + 1);
        await Refresh();
        bool Large(string path) => new FileInfo(Path.Combine(vault.Root, path)) is { Exists: true, Length: LargestAttachment + 1 };
        await Navigate(() => MoveAttachment("絵だけ/大.png", "混ぜる/大きい.png"));
        check(Large("混ぜる/大きい.png") && !Large("絵だけ/大.png"), "A file over 50 MiB moves");
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && Large("絵だけ/大.png")), "Undo brings it back");
        deleting = FromTree(() => DeleteEntry(Entry("絵だけ/大.png")));
        Press(Named(await Opened("添付ファイルを削除しますか？"), "削除"));
        await deleting;
        gone = await vault.Call<Missing>("missingNote", new() { ["path"] = "絵だけ/大.png" });
        check(!Large("絵だけ/大.png") && gone is { Text: null, Size: LargestAttachment + 1 } && Notice.Message == "「大.png」を削除しました。" &&
            (await vault.Call<string[]>("missingNotes", new() { ["includeAttachments"] = true })).Contains("絵だけ/大.png"), "It stands among the deleted files");
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && Large("絵だけ/大.png")), "Undo restores it");
        File.Delete(Path.Combine(vault.Root, "絵だけ", "大.png"));
        Notice.IsOpen = false;
        ShowAttachments(false);
        check(!visibleRows.Any(row => row.Attachment), "The list leaves the attachments out again");
        await Refresh();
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
        check(!CommandsHere().Any(command => command.Id == "Export as PDF…") && Commands().Count(command => command.Id == "Export as PDF…") == 1, "With a page in front no command exports the note behind it");
        string[] offered = [.. CommandsHere().Select(command => command.Id)];
        string[] needy = ["Move to…", "Delete…", "Duplicate", "Copy link", "Insert template…", "Properties", "Find in note", "Insert link", "Attach file…", "Bold", "Quote", "Live preview", "Toggle bookmark"];
        check(needy.All(id => !offered.Contains(id) && Commands().Any(command => command.Id == id)) &&
            new[] { "New note", "Save", "Close tab", "Drafts and history", "Graph", "Settings" }.All(offered.Contains), "With a page in front the list has only commands that do something there");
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
        check(CommandsHere().Any(command => command.Id == "Export as PDF…"), "With a note in front a command exports it");
        check(CommandsHere().Count() == Commands().Length, "With a note in front the list has every command");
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

    // One note that cannot be read holds neither its tab nor the way back.
    private async Task CheckUnreadable(Action<bool, string> check)
    {
        string[] names = ["読甲.md", "読乙.md", "読丙.md", "読丁.md"];
        void Spoil(string name) => File.WriteAllBytes(Path.Combine(vault.Root, name), [0x82, 0xa0]);
        bool Told(string name) => Notice is { IsOpen: true } notice && notice.Message.StartsWith($"「{name}」を開けませんでした。");
        foreach (string name in names) await vault.Save(new(name, name, ""));
        await Refresh();
        back.Clear();
        forward.Clear();
        foreach (string name in names) await Open(name);
        Notice.IsOpen = false;
        Spoil(names[2]);
        await ReturnToPrevious();
        check(current?.Path == names[1] && !Notice.IsOpen && back.Peek().Path == names[0] && forward.Count == 1, "The way back leads past a note that cannot be read");
        await Revisit(forward, back);
        check(current?.Path == names[3] && back.Peek().Path == names[1], "The way forward goes on from there");
        await CycleTab(-1);
        check(current?.Path == names[1] && Told("読丙"), "The keys for tabs go past it and name it");
        Notice.IsOpen = false;
        await Open(names[3]);
        await CycleTab(-1);
        check(current?.Path == names[1] && !Notice.IsOpen, "They name it once");
        await Open(names[3]);
        await CloseTab(names[3]);
        check(current?.Path == names[1] && !Notice.IsOpen && !session.Tabs.Contains(names[3]) && session.Tabs.Contains(names[2]),
            "A closed tab gives way to the nearest one that can be read");
        back.Clear();
        await Open(names[0]);
        Spoil(names[1]);
        await ReturnToPrevious();
        check(current?.Path == names[0] && Told("読乙") && back.Count == 1, "With nothing else to go back to the note stays, and the reason is told");
        Notice.IsOpen = false;
        foreach (string name in names)
        {
            File.Delete(Path.Combine(vault.Root, name));
            if (name != current?.Path) RemoveTab(name);
        }
        await CloseTab(names[0]);
        check(current?.Path != names[0] && !session.Tabs.Intersect(names).Any(), "Their tabs can be closed");
        back.Clear();
        forward.Clear();
        UpdateTitle();
        await Refresh();
    }

    private async Task CheckSyncTimes(Action<bool, string> check)
    {
        (syncing, syncAgain) = (true, false);
        try
        {
            await Synchronize();
            check(syncAgain && syncing, "A sync that is asked for during another one is remembered");
        }
        finally { (syncing, syncAgain) = (false, false); }
        check(NextSync(false, true) < 1000 && NextSync(false, false) == 90_000 && NextSync(true, true) == 30_000, "It follows soon, unless the connection failed");
    }

    private void CheckMerges(Action<bool, string> check)
    {
        static Conflict Entry(string id, string path) => new(id, path, "此", "彼", ["both", "manual"]);
        session.Merges = new() { ["旧"] = "番号の文", ["乙.md"] = "途中の文", ["済.md"] = "終わった文" };
        KeepMerges([Entry("旧", "甲.md"), Entry("新", "乙.md")]);
        check(session.Merges.Count == 2 && session.Merges["甲.md"] == "番号の文" && session.Merges["乙.md"] == "途中の文",
            "A text that was merged by hand stays when a newer version makes another conflict of its note");
        KeepMerges([]);
        check(session.Merges.Count == 0, "It goes once the conflict is solved");
    }

    private void CheckSyncNotices(Action<bool, string> check)
    {
        Notice.IsOpen = false;
        SyncFailed(new TemporaryException("回線がありません"));
        check(!Notice.IsOpen, "A lost connection makes no notice");
        OfferUndo("削除しました。", () => Task.CompletedTask);
        SyncFailed(new IOException("容量がありません"));
        check(Notice is { IsOpen: true, Message: "削除しました。" }, "A failure of the sync takes no way back from the person");
        Notice.IsOpen = false;
        SyncFailed(new IOException("容量がありません"));
        check(Notice is { IsOpen: true, Message: "同期: 容量がありません", ActionButton: not null }, "It is told by the next try");
        Notice.IsOpen = false;
        SyncFailed(new IOException("容量がありません"));
        SyncFailed(new TemporaryException("回線がありません"));
        check(!Notice.IsOpen, "The same failure is told once");
        SyncFailed(new UnauthorizedAccessException("鍵が違います"));
        check(Notice is { IsOpen: true, Message: "同期: 鍵が違います" }, "Another one is told");
        SyncWorked();
        check(!Notice.IsOpen, "The notice goes once the sync works");
        SyncFailed(new UnauthorizedAccessException("鍵が違います"));
        check(Notice.IsOpen, "After that it is news again");
        Message("移動しました。");
        SyncWorked();
        check(Notice is { IsOpen: true, Message: "移動しました。" }, "Another notice stays");
        Notice.IsOpen = false;
    }
}
