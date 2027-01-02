using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // A copied page that is pasted into a note.
    private async Task CheckPasting(Action<bool, string> check)
    {
        string home = current!.Path, mode = prefs.Mode;
        SelectMode("live");
        const string html = "Version:0.9\r\nStartHTML:0\r\n<html><body><!--StartFragment--><h1>題</h1><p>本<b>文</b></p><!--EndFragment--></body></html>";
        const string plain = "題\r\n本文", page = "# 題\n\n本**文**";
        const string text = "---\na: 1\n---\n前 `印` 語\n\n```\nコード\n```\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n終";
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        await Open((await vault.Save(new("貼る.md", text, ""))).Path);
        var doc = Editor.TextDocument;
        // First before the parse, then after it.
        bool known = false;
        async Task Pasted(int start, int end, string put, string what, string from = plain)
        {
            if (known) await Until(async () => { await Render(); return parsedAt == serial; }, "Parse of the note for pasting");
            doc.Selection.SetRange(start, end);
            await PasteText(from, html);
            check(Source() == text[..start] + put + text[end..] && doc.Selection.StartPosition == start + put.Length && doc.Selection.EndPosition == start + put.Length,
                $"{what}: {Source()}");
            doc.Undo();
            check(Source() == text && !doc.CanUndo(), "A paste is one step of Undo");
            await Task.Yield();
        }
        check(prefs.PasteMarkdown && Commands().Single(command => command.Id == "Paste as plain text").Default == new KeyChord(VirtualKey.V, CtrlShift), "Pages become Markdown by default");
        for (int turn = 0; turn < 2; ++turn)
        {
            known = turn == 1;
            await Pasted(text.Length, text.Length, page, "A copied page becomes Markdown");
            await Pasted(At("前"), At("前") + 1, page, "It takes the place of the selection");
            await Pasted(At("ー"), At("ー"), "題\n本文", "Code gets plain text");
            await Pasted(At("印") + 1, At("印") + 1, "題\n本文", "Code between words gets plain text");
            await Pasted(At("1 |"), At("1 |"), "題\n本文", "A cell gets plain text");
            await Pasted(At("a: 1"), At("a: 1"), "題\n本文", "The properties get plain text");
            await Pasted(At("語"), At("語") + 1, "https://example.com/x", "An address over a word stays an address", "https://example.com/x");
        }
        doc.Selection.SetRange(text.Length, text.Length);
        var pasting = PasteText(plain, html);
        Insert("先");
        await pasting;
        check(Source() == text + "先" + page, "What is written before the answer stays in front of it");
        doc.Selection.SetRange(0, 0);
        await PasteText(plain, null);
        check(Source().StartsWith("題\n本文---"), "Without HTML the text comes as it is");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();
        await CloseTab(current!.Path);
        await vault.Run("delete", new() { ["path"] = "貼る.md", ["version"] = (await vault.Read("貼る.md")).Version });
        await Open(home);
        SelectMode(mode);
    }
}
