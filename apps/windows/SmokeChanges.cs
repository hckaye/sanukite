using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // Comments, callouts that fold, names in place of files, and the search in the page that is read.
    private async Task CheckFolds(Action<bool, string> check)
    {
        string Words(string text, int line = 0, HashSet<string>? gone = null)
        {
            var doc = Vault.Request<Parsed>(new() { ["op"] = "parse", ["text"] = text }).ForEditor(text);
            int start = 0;
            while (line-- > 0) start = LineEnd(text, start) + 1;
            return string.Join('|', LivePieces(text, doc, start, LineEnd(text, start), null, gone).Select(p => (p.Look.Muted ? "~" : p.Look.Underline ? "_" : "") + p.Text));
        }
        check(Words("🌸 a \\* b") == "🌸 a |* b" && Words("- \\- a") == "•| |- a" && Words("> \\# a") == "~# a" && Words("普通") == "",
            "The backslash of an escape is hidden, and a plain line stays as it is");
        check(Words("a %%c%% b") == "a |~%%c%%| b" && Words("<u>下線</u> と") == "_下線| と" && Words("> [!tip]\n> a") == "Tip",
            "Comments are muted, tags become looks, and a kind that stands as a title begins with a capital");
        check(Words("a &amp; **&copy;** &unknown;") == "a |&| |©| &unknown;" && Words("`&amp;`") == "&amp;" && Words("![a &lt; b](c.png)") == "a < b",
            "The name of a character stands as the character, but not in code");
        check(Words("絵 ![[a.png]] と ![代](b.pdf)") == "絵 |a.png| と |代" && Words("![[a.png|40]]", 0, ["a.png"]) == "a.png|~  画像がありません。",
            "What cannot be shown stands as its name");

        const string text = "前\n\n> [!tip]- 畳む\n> 中の言葉\n\n%%内緒%% 後ろ \\*印\\* 前&amp;後 [甲 &lt; 乙](https://example.org)\n";
        string mode = prefs.Mode;
        SelectMode("live");
        await Open((await vault.Save(new("畳む.md", text, ""))).Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(0, 0);
        bool Covered() => InlineStyles.Children.OfType<Grid>().Any(box => box.Tag is DrawnFold);
        await Until(async () => { await Render(); return parsedAt == serial && Covered(); }, "A callout begins folded in live preview");
        check(liveArrows.Count == 1 && liveFrames is [{ } frame] && text[frame.Start..frame.End] == "> [!tip]- 畳む", "Only the title of a folded callout has its ground");
        TurnFold(folds[0], reading: false);
        await Until(async () => { await Render(); return !Covered(); }, "The arrow opens it");
        TurnFold(folds[0], reading: false);
        await Until(async () => { await Render(); return Covered(); }, "The arrow folds it again");
        int inside = text.IndexOf("中の", StringComparison.Ordinal);
        doc.Selection.SetRange(inside, inside);
        await Until(async () => { await Render(); return !Covered(); }, "The caret opens a callout");
        TurnFold(folds[0], reading: false);
        check(doc.Selection.StartPosition == folds[0].End, "Whoever folds what the caret is in goes on below it");
        check(!dirty && !doc.CanUndo() && Source() == text, "Folding changes neither the note nor its history");

        doc.Selection.SetRange(0, 0);
        ShowFind(false);
        Needle.Text = "後ろ";
        Locate(0);
        await Until(async () => { await Render(); MarkFound(); return FindCount.Text == "1 / 1" && foundViews.Count == 1; }, "A hit is marked in the editor");
        HideFind();
        check(foundViews.Count == 0, "The marks go with the search");

        SelectMode("read");
        string Said() => string.Concat(Preview.Blocks.OfType<Paragraph>().SelectMany(p => p.Inlines).OfType<Run>().Select(run => run.Text));
        bool Drawn() => previewDone.Serial == serial && previewDone == previewState;
        await Until(async () => { await Render(); return Drawn(); }, "Reading view of a callout that folds");
        check(Said().Contains("畳む") && !Said().Contains("中の言葉") && !Said().Contains("内緒") && Said().Contains("*印*") && !Said().Contains('\\'),
            "The reading view leaves out comments and what is folded");
        check(Said().Contains("前&後") && Preview.Blocks.OfType<Paragraph>().SelectMany(p => p.Inlines).OfType<Hyperlink>().Any(link => link.Inlines is [Run { Text: "甲 < 乙" }]),
            "The reading view shows characters in place of their names");
        var arrow = Preview.Blocks.OfType<Paragraph>().SelectMany(p => p.Inlines).OfType<InlineUIContainer>().Select(slot => slot.Child).OfType<Button>().Single();
        check(AutomationProperties.GetName(arrow) == "畳む、折りたたみ" && arrow.IsTabStop, "The arrow says that the callout is folded, and Tab reaches it");
        ShowFind(false);
        Needle.Text = "中の言葉";
        Locate(0);
        check(prefs.Mode == "read" && FindCount.Text == "1 / 1", "The page that is read is searched as it is");
        await Until(async () => { await Render(); return Drawn() && Said().Contains("中の言葉"); }, "A hit opens what hides it");
        await Until(() => { MarkFound(); return Task.FromResult(ReadMarks.Children.Count > 0); }, "A hit is marked in the page that is read");
        Needle.Text = "tip";
        Locate(0);
        check(FindCount.Text == "該当なし", "Signs that the page leaves out are not found in it");
        HideFind();
        check(prefs.Mode == "read" && ReadMarks.Children.Count == 0, "The reading view stays after the search");

        // A property that is changed here reaches the note although its editor is hidden.
        string before = Snapshot(), after = await PropertyChange(vault, before, "数", "number", "3", null);
        ApplyPropertyChange(before, after);
        check(dirty && Snapshot() == after, "A property can be changed in the reading view");
        await Save();
        check((await vault.Read(current!.Path)).Text == after, "The property is saved");
        LoadNote(Blank());
        check(prefs.Mode == "live", "A new note can be written in at once");
        SelectMode(mode);
    }

    // Changes from outside, the tabs, links and names.
    private async Task CheckChanges(Action<bool, string> check)
    {
        const string old = "# 題\n一\n二 ここ\n三\n", now = "# 新しい題\n一\n二 ここ\n三\n四\n";
        int at = old.IndexOf("ここ", StringComparison.Ordinal), place = now.IndexOf("ここ", StringComparison.Ordinal);
        check(TextChange.Moved(TextChange.Parts(old, now), at) == place && TextChange.Parts(old, old).Count == 0, "A place between two changes stays at its words");
        check(TextChange.BodyStart("---\na: 1\n---\n本文") == 13 && TextChange.BodyStart("---\na: 1") == 0 && TextChange.BodyStart("本文") == 0, "The text begins behind the properties");
        string Chosen(string text, string name)
        {
            int caret = text.IndexOf('^');
            text = text.Remove(caret, 1);
            var (end, words) = Completion(text, caret, name);
            return text[..LinkQueryStart(text, caret)] + words + text[end..];
        }
        foreach (string marked in new[] { "```\nm = ^[[", "```sh\n^[[ -f x ]]\n```", "- a\n  ~~~\n  ``` ^[[", "> ```\n> ^[[", "a `^[[ -f x ]]` b", "`x` ``a ` ^[[``" })
            check(CodeAt(marked.Replace("^", ""), marked.IndexOf('^')) && await Coded(marked), $"Code: {marked}");
        foreach (string marked in new[] { "^[[", "```\na\n```\n^[[", "a `b` ^[[", "a ` ^[[", "`` a ` ^[[", "---\na: |\n  ```\nb: ^[[\n---\n", "```a``` ^[[" })
            check(!CodeAt(marked.Replace("^", ""), marked.IndexOf('^')) && !await Coded(marked), $"No code: {marked}");
        async Task<bool> Coded(string marked)
        {
            int at = marked.IndexOf('^');
            return (await vault.Parse(marked.Replace("^", ""), "コード.md")).Spans.Any(span => span.Kind == "code" && span.Start <= at && at < span.End);
        }
        check(Chosen("[[No^te]] b", "Note") == "[[Note]] b" && Chosen("[[No^ と [[x]]", "Note") == "[[Note]] と [[x]]" && Chosen("[[No^t|別]]", "Note") == "[[Note|別]]" &&
            Chosen("| [[No^t\\|別]] |", "Note") == "| [[Note\\|別]] |",
            "A chosen name takes the place of the whole target");
        string[] many = [.. Enumerable.Range(0, 10_000).Select(i => $"山/{i}/記録 {i}.md")];
        var others = new[] { new NoteAlias(many[42], "お出かけ") }.ToLookup(a => a.Path, a => a.Title);
        check(Typed.Notes(many, others, "記録 5", () => false) is { Named: true } hits && hits.Paths[0] == many[5] &&
            Typed.Notes(many, others, "お出", () => false)!.Called[many[42]] == "お出かけ" && Typed.Notes(many, others, "記", () => true) == null,
            "Ten thousand names are ranked, and nobody waits for an answer about an earlier letter");

        SelectMode("live");
        var note = await vault.Save(new("外から.md", old, ""));
        await Open(note.Path);
        var doc = Editor.TextDocument;
        doc.Selection.SetRange(old.Length, old.Length);
        Insert("終");
        await Task.Yield();
        await Save();
        doc.Selection.SetRange(at, at + 2);
        await vault.Save(current! with { Text = now + "終" });
        await CheckExternal();
        check(Source() == now + "終" && !dirty && doc.Selection.StartPosition == place && doc.Selection.EndPosition == place + 2,
            "What another program changes leaves the selection at its words");
        doc.Undo();
        check(Source() == old + "終", "It is one step of Undo");
        doc.Undo();
        check(Source() == old, "The steps before it still work");
        while (doc.CanRedo()) doc.Redo();
        await Task.Yield();
        await Save();

        doc.Selection.SetRange(place, place + 2);
        AddLink();
        check(Source().Contains("[[") && doc.Selection.EndPosition - doc.Selection.StartPosition == 2, "A name becomes a link and stays selected");
        AddLink();
        check(!Source().Contains("[[") && !Source().Contains("]]"), "A second press takes the brackets away");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();

        foreach (string name in new[] { "左", "中", "右" }) await Open((await vault.Save(new($"{name}.md", name, ""))).Path);
        int middle = session.Tabs.IndexOf("中.md");
        await Open("中.md");
        await CloseTab("中.md");
        check(current?.Path == "右.md", "A closed tab opens its neighbour");
        await ReopenTab();
        check(current?.Path == "中.md" && session.Tabs.IndexOf("中.md") == middle, "A tab comes back to its place");
        File.Delete(Path.Combine(vault.Root, "中.md"));
        await CheckExternal();
        check(current?.Path == "右.md" && !session.Tabs.Contains("中.md") && Notice is { IsOpen: true, Message: "「中」は削除されました。" },
            "A note that another program deletes gives way to its neighbour");
        Notice.IsOpen = false;
        TogglePin("右.md");
        int pin = session.Tabs.IndexOf("右.md");
        await CloseTab("右.md");
        check(!session.Pinned.Contains("右.md"), "A closed tab has no fixed place");
        await ReopenTab();
        check(session.Pinned.Contains("右.md") && session.Tabs.IndexOf("右.md") == pin, "A pinned tab that comes back is pinned again");
        TogglePin("右.md");

        const string linked = "前 [[山/道|名前]] 後 ![[絵.png]] [語](https://example.org)\n\n終わり";
        var looks = await vault.Parse(linked, "右.md");
        int Beside(string words, int into) => BesideLinks(linked.IndexOf(words, StringComparison.Ordinal) + into, looks);
        int Place(string words) => linked.IndexOf(words, StringComparison.Ordinal);
        check(Beside("名前", 0) == Place("[[山") && Beside("名前", 2) == Place(" 後") && Beside("![[", 4) == Place("![[") && Beside(".png", 4) == Place(" [語") &&
            Beside("語", 1) == Place("\n\n") && Beside("[[山", 0) == Place("[[山") && Beside("\n\n", 1) == Place("\n\n") + 1,
            "What is dropped on a link or a picture stands beside it, and elsewhere where it was dropped");

        await Open((await vault.Save(new("性質.md", "---\na: 1\n---\n本文", ""))).Path);
        check(doc.Selection.StartPosition == 13, "A note opens below its properties");
        Query.Text = "本文";
        await Search();
        await Open("左.md", query: "左");
        check(Query.Text == "", "An opened note empties the search");
        await ReturnToPrevious();
        check(Query.Text == "本文" && displayedQuery == "本文", "The way back brings the search with it");
        Query.Text = "";
        await Search();

        saveProblem = "保存の問題";
        Message(saveProblem, InfoBarSeverity.Error);
        ForgetProblem();
        check(!Notice.IsOpen, "A failed save is forgotten once the note is saved");
        Message("別の知らせ", InfoBarSeverity.Error);
        CloseNotice("保存の問題");
        check(Notice.IsOpen, "Another notice stays");
        Notice.IsOpen = false;
    }
}
