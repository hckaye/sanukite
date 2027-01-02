using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

// Folders that go with what is in them, and links that follow a move.
public sealed partial class Workspace
{
    // Called with the note open. Another note links to it.
    private async Task CheckLinksMoved(Note note, Note linking, Action<bool, string> check)
    {
        void Undo() => ((IInvokeProvider)new ButtonAutomationPeer((Button)Notice.ActionButton)).Invoke();
        var doc = Editor.TextDocument;
        var road = await vault.Save(new("道.md", "[道](取り消し.md)", ""));
        await Open(road.Path);
        doc.Selection.SetRange(road.Text.Length, road.Text.Length);
        await Navigate(() => MoveInto(new Row(note.Path, ""), "書庫"));
        check(current?.Path == road.Path && Source() == "[道](書庫/取り消し.md)" && !dirty && doc.Selection.StartPosition == Source().Length && doc.CanUndo() &&
            Notice.Message == "「取り消し」を移し、1件のノートのリンクを直しました。", "The open note shows its new link, with the caret behind it");
        Undo();
        await Until(() => Task.FromResult(!navigating && Source() == road.Text && File.Exists(Path.Combine(vault.Root, note.Path))), "Undo of a move changes the open note back");
        check(!dirty && current!.Text == road.Text, "The open note is saved");
        await CloseTab(road.Path);
        await vault.Run("delete", new() { ["path"] = road.Path, ["version"] = (await vault.Read(road.Path)).Version });

        // A text that is not saved yet stays, and its link waits for a decision.
        await Open(note.Path);
        var old = await vault.Read(linking.Path);
        await vault.Run("draft", new() { ["path"] = old.Path, ["version"] = old.Version, ["text"] = "書きかけ [[取り消し]]" });
        await Navigate(() => RenameNote(current!, "待つ名前.md"));
        check((await vault.Read(linking.Path)).Text == linking.Text && Notice.Message == "名前を「待つ名前」に変えました。" && Notice.Content is Button { Content: "変更の提案" },
            "Where a draft waits the notice leads to the suggested change");
        Undo();
        await Until(async () => !navigating && current?.Path == note.Path && (await vault.Call<Proposal[]>("proposals")).All(item => item.Path != linking.Path),
            "Undo takes back a change that still waits");
        foreach (var draft in await vault.Call<Revision[]>("drafts"))
            if (draft.Path == linking.Path) await vault.Run("discard", new() { ["id"] = draft.Id });

        var self = await vault.Save(new("自分.md", "# 頭\n[[自分#頭]]", ""));
        await Open(self.Path);
        await Navigate(() => RenameNote(current!, "自身.md"));
        check(current?.Path == "自身.md" && Source() == "# 頭\n[[自身#頭]]" && !dirty && current.Text == Source(), "A note that links to itself shows its new name");
        self = await vault.Read("自身.md");
        await CloseTab(self.Path);
        await vault.Run("delete", new() { ["path"] = self.Path, ["version"] = self.Version });
        await Open(note.Path);
    }

    private async Task CheckFolders(Action<bool, string> check)
    {
        static void Press(Button button) => ((IInvokeProvider)new ButtonAutomationPeer(button)).Invoke();
        static Button Named(ContentDialog dialog, string words) => Inside(dialog).OfType<Button>().Single(button => button.Content as string == words);
        string At(string path) => Path.Combine(vault.Root, path);
        const string way = "「削除したノートを復元」から元に戻せます。";
        check(FolderQuestion(new(3, 5, 1)) == "中にある3件のノート、2件のファイル、1個のフォルダーも削除します。" + way &&
            FolderQuestion(new(0, 4, 2)) == "中にある4件のファイル、2個のフォルダーも削除します。" + way && FolderQuestion(new(1, 1, 0)) == "中にある1件のノートも削除します。" + way,
            "The question before a folder goes says what goes with it");

        string home = current!.Path;
        var plan = await vault.Save(new("旅行/計画.md", "# 計画", ""));
        var memo = await vault.Save(new("旅行/写真/覚え.md", "覚え", ""));
        await File.WriteAllTextAsync(At("旅行/写真/海.png"), "絵");
        await Refresh();
        await Open(memo.Path);
        PinTab(memo.Path);
        await Open(plan.Path);
        string[] tabs = [.. session.Tabs];
        var deleting = FromTree(() => DeleteEntry(visibleRows.Single(row => row.Path == "旅行")));
        var dialog = await Opened("「旅行」を削除しますか？");
        check(Inside(dialog).OfType<TextBlock>().Any(line => line.Text == "中にある2件のノート、1件のファイル、1個のフォルダーも削除します。" + way), "The dialog counts what is in the folder");
        Press(Named(dialog, "削除"));
        await deleting;
        check(!Directory.Exists(At("旅行")) && !session.Tabs.Any(tab => Within(tab, "旅行")) && !Within(current!.Path, "旅行") &&
            !visibleRows.Any(row => Within(row.Path, "旅行")) && Notice.Message == "「旅行」を削除しました。", "The folder goes with its notes and their tabs");

        var choosing = MissingNotes();
        dialog = await Opened("削除したノートを復元");
        string[] listed = [.. ((IEnumerable<string>)Inside(dialog).OfType<ListView>().Single().ItemsSource)];
        check(listed[0].StartsWith('/') && listed.Count(row => row.StartsWith('/')) == 1 && listed.Contains(plan.Path),
            "The deleted folder is listed once, before the files, and each of them can come back alone");
        var hit = (await vault.Call<DeletedFolder[]>("deletedFolders")).Single();
        check(listed[0] == "/" + hit.Id && FolderRow(hit) is ("旅行", var place) && place.StartsWith("3件のファイル  ·  "), "It says how many files it has and when it went");
        dialog.Hide();
        await choosing;
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && current?.Path == plan.Path), "Undo brings back the folder and the note that was open");
        check(Source() == plan.Text && File.Exists(At("旅行/写真/海.png")) && session.Tabs.SequenceEqual(tabs) && session.Pinned.Contains(memo.Path),
            "Its tabs stand where they were: " + string.Join(" ", session.Tabs));
        await Until(() => Task.FromResult(visibleRows.Any(row => row.Path == "旅行")), "The folder is in the list again");

        await Open(home);
        RemoveTab(plan.Path);
        RemoveTab(memo.Path);
        await vault.Run("deleteFolder", new() { ["path"] = "旅行", ["contents"] = true });
        await vault.Save(new(plan.Path, "新しい計画", ""));
        await Refresh();
        hit = (await vault.Call<DeletedFolder[]>("deletedFolders")).Single();
        var restoring = Navigate(() => RestoreFolder(hit));
        Press(Named(await Opened("削除したノートを復元"), "復元"));
        await restoring;
        check((await vault.Read(plan.Path)).Text == "新しい計画" && File.Exists(At(memo.Path)) && Notice.Message == "1件は同じ名前の新しいファイルがあるため戻しませんでした。",
            "A newer file stays, and the notice says so");

        await vault.Run("createFolder", new() { ["path"] = "空箱" });
        await Refresh();
        deleting = FromTree(() => DeleteEntry(visibleRows.Single(row => row.Path == "空箱")));
        Press(Named(await Opened("空のフォルダーを削除"), "削除"));
        await deleting;
        check(!Directory.Exists(At("空箱")), "An empty folder goes as before");
        Press((Button)Notice.ActionButton);
        await Until(() => Task.FromResult(!navigating && Directory.Exists(At("空箱"))), "Undo makes it again");
        await vault.Run("deleteFolder", new() { ["path"] = "空箱" });
        await vault.Run("deleteFolder", new() { ["path"] = "旅行", ["contents"] = true });
        Notice.IsOpen = false;
        await Refresh();
        await Open(home);
    }
}
