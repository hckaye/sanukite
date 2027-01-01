using System.Buffers.Binary;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // A picture of one colour that Windows reads without an extension.
    private static byte[] Painted(int width, int height)
    {
        byte[] data = new byte[54 + width * height * 4];
        (data[0], data[1], data[10], data[14], data[26], data[28]) = ((byte)'B', (byte)'M', 54, 40, 1, 32);
        BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(2), data.Length);
        BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(18), width);
        BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(22), height);
        data.AsSpan(54).Fill(0x80);
        return data;
    }
    private string PageWords() => string.Concat(Preview.Blocks.OfType<Paragraph>().SelectMany(p => p.Inlines).OfType<Run>().Select(run => run.Text));
    private async Task UntilRead(string what, int seconds = 20) =>
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, what, seconds);

    private async Task CheckPictures(Action<bool, string> check)
    {
        check(AskedWidth("![[a/b.png|200]]") == 200 && AskedWidth("![[b.png|200x100]]") == 200 && AskedWidth("![[b.png|名|64]]") == 64 && AskedWidth("![名|80](b.png)") == 80 &&
            AskedWidth("![[b.png]]") == null && AskedWidth("![[b.png|名]]") == null && AskedWidth("![[b.png|0]]") == null && AskedWidth("![[b.png|2x3x4]]") == null &&
            AskedWidth("![名](b.png)") == null && AskedWidth("![[b.png|20000]]") == null, "The width of a picture stands behind its bar");

        string mode = prefs.Mode;
        string Folder(string name) => Path.Combine(vault.Root, "並ぶ絵", name);
        Directory.CreateDirectory(Path.Combine(vault.Root, "並ぶ絵"));
        foreach (string name in new[] { "始.bmp", "中.bmp", "終.bmp" }) await File.WriteAllBytesAsync(Folder(name), Painted(200, 300));
        string text = "![[並ぶ絵/始.bmp|20]]\n\n" + string.Concat(Enumerable.Repeat("![[並ぶ絵/中.bmp]]\n\n", 58)) + "![[並ぶ絵/終.bmp]]\n\n![[並ぶ絵/始.bmp]]";
        await Refresh();
        SelectMode("read");
        await Open((await vault.Save(new("絵の列.md", text, ""))).Path);
        await UntilRead("Reading view of many pictures");
        string Seen(PictureSlot slot) => $"{slot.Item.Child?.GetType().Name} {(slot.Item.Child as Microsoft.UI.Xaml.FrameworkElement)?.Width}x{(slot.Item.Child as Microsoft.UI.Xaml.FrameworkElement)?.Height}" +
            $"{(slot.Waits ? ", waits" : "")}{(slot.Shows is { Stamp: null } ? ", lost" : "")}";
        check(previewPictures.Count == 60 && previewPictures[0].Item.Child is Image { Width: 20, Height: 30 } && previewPictures[1].Item.Child is Image wide && wide.Width >= Math.Min(150, PreviewWidth),
            $"A page shows sixty pictures, in the width that the note asks for ({previewPictures.Count}; {string.Join("; ", previewPictures.Take(2).Select(Seen))}; room {PreviewWidth:F0}, page {Preview.ActualWidth:F0}, window {AppWindow.Size.Width}, screen {PageView(true)?.ViewportHeight:F0}, first {Away(previewPictures[0].Item, PageView(true)):F0})");
        var last = previewPictures[59];
        check(last.Waits && last.Item.Child is TextBlock, "A picture far below the screen is not read yet");
        async Task Scroll(bool end, Func<bool> done, string what) => await Until(async () =>
        {
            ReleaseHolds();
            if (PageView(true) is { } view) view.ChangeView(null, end ? view.ScrollableHeight : 0, null, true);
            await Task.Delay(60);
            return done();
        }, what);
        await Scroll(true, () => last.Item.Child is Image, "A picture that comes near the screen");
        await Scroll(false, () => PageView(true)!.VerticalOffset < 1, "The top of the page");
        double height = ((Image)last.Item.Child).ActualHeight;
        var older = LoadPicture(vault, last, () => true);
        ForgetFar(0);
        check(last is { Waits: true, Shows: null } && last.Item.Child is Border room && room.Height == height && previewPictures[0].Item.Child is Image && !keptPictures.ContainsKey("並ぶ絵/終.bmp"),
            "What is far from the screen leaves the memory, and its room stays");
        await older;
        check(last is { Waits: true, Shows: null } && !keptPictures.ContainsKey("並ぶ絵/終.bmp"), "A page that was read before brings back no picture that was released");
        await Scroll(true, () => last.Item.Child is Image, "It comes back with the page");
        await Scroll(false, () => PageView(true)!.VerticalOffset < 1, "The top of the page again");

        previewState = default;
        var drawing = DrawPreview(text, parsed!);
        check(previewPictures[0].Item.Child is Image && previewPictures[59].Item.Child is Image, "A page that is drawn again has its pictures at once");
        await drawing;
        await File.WriteAllBytesAsync(Folder("始.bmp"), Painted(100, 100));
        previewState = default;
        await DrawPreview(text, parsed!);
        check(previewPictures[0].Item.Child is Image { Width: 20, Height: 20 }, "A picture with another file is read anew");
        File.Delete(Folder("始.bmp"));
        previewState = default;
        await DrawPreview(text, parsed!);
        check(previewPictures[0].Item.Child is TextBlock, "One that is gone says so");

        // From here on the page is not drawn again. The test watches the folder only here.
        BeginMonitor();
        int page = previewPage;
        var same = previewPictures[1].Shows;
        await File.WriteAllBytesAsync(Folder("始.bmp"), Painted(100, 100));
        await Refresh();
        await Until(() => Task.FromResult(previewPictures[0].Item.Child is Image { Width: 20, Height: 20 } && !previewPictures[1].Waits), "A picture that arrives after its note was drawn");
        check(same != null && previewPictures[1].Shows == same, "A picture with the same file is used again");
        await File.WriteAllBytesAsync(Folder("始.bmp"), Painted(100, 200));
        await Until(() => Task.FromResult(previewPictures[0].Item.Child is Image { Width: 20, Height: 40 }), "A picture that changes while its note is shown");
        check(page == previewPage, "The page stays for a new picture");

        for (int i = 0; i < 10; ++i) await vault.Save(new($"並ぶ紙/紙{i}.md", $"中身{i}。", ""));
        await Refresh();
        string outer = string.Concat(Enumerable.Range(0, 10).Select(i => $"![[紙{i}]]\n\n")) + "終わり";
        await Open((await vault.Save(new("紙の列.md", outer, ""))).Path);
        await UntilRead("Reading view of many notes");
        await Scroll(true, () => previewEmbeds.Count == 10 && previewEmbeds.All(slot => slot.Shows != null), "More than eight notes inside one");
        string said = PageWords();
        check(Enumerable.Range(0, 10).All(i => said.Contains($"中身{i}。")) && said.EndsWith("終わり"), "Every one of them is on the page");
        previewState = default;
        drawing = DrawPreview(outer, parsed!);
        check(PageWords() == said, "A page that is drawn again has them at once");
        await drawing;
        await vault.Save((await vault.Read("並ぶ紙/紙0.md")) with { Text = "新しい中身。" });
        previewState = default;
        await DrawPreview(outer, parsed!);
        await Scroll(false, () => PageWords() is var now && now.Contains("新しい中身。") && !now.Contains("中身0。"), "A note inside that changed");
        await File.WriteAllTextAsync(Path.Combine(vault.Root, "並ぶ紙", "紙1.md"), "外からの中身。");
        await Until(() => Task.FromResult(PageWords() is var now && now.Contains("外からの中身。") && !now.Contains("中身1。")), "A note inside that another program changed");
        await Open((await vault.Save(new("待つ紙.md", "![[後の紙]]\n\n終わり", ""))).Path);
        await UntilRead("Reading view of a note that waits for another");
        check(!PageWords().Contains("届いた中身。"), "A note inside that is not there yet");
        await File.WriteAllTextAsync(Path.Combine(vault.Root, "並ぶ紙", "後の紙.md"), "届いた中身。");
        await Until(() => Task.FromResult(PageWords().Contains("届いた中身。")), "A note inside that arrives after its note was drawn");
        StopWatching();
        await CloseTab("待つ紙.md");
        await CloseTab("紙の列.md");
        await CloseTab("絵の列.md");
        Notice.IsOpen = false;
        SelectMode(mode);
    }

    // A note of 3,000 lines with many looks in each of them.
    private async Task CheckLongPage(Action<bool, string> check)
    {
        string mode = prefs.Mode;
        string text = string.Concat(Enumerable.Range(0, 3000).Select(i => $"海辺の町で**強い**と*斜体*、[外](https://example.com/{i})、==印==。\n")) + "**終わり**";
        SelectMode("read");
        var clock = System.Diagnostics.Stopwatch.StartNew();
        await Open((await vault.Save(new("長い紙.md", text, ""))).Path);
        await UntilRead("Reading view of a long note", 90);
        Preview.UpdateLayout();
        check(Preview.Blocks[^1] is Paragraph end && end.Inlines[^1] is Run { Text: "終わり" }, $"A long note is read to its end without Markdown ({clock.ElapsedMilliseconds} ms, {pageTook:F0} ms for its words)");
        int most = mostPieces;
        mostPieces = 20;
        try
        {
            const string brief = "**一**\n**二**\n**三**\n**四**\n**五**\n**六**\n**七**\n**八**\n**九**";
            await Open((await vault.Save(new("短い紙.md", brief, ""))).Path);
            await UntilRead("Reading view of a part");
            string said = PageWords();
            check(said.StartsWith("一\n二") && said.Contains("ここから先は Markdown のまま表示しています。\n**") && said.EndsWith("**九**"), "Where the looks end the page says so");
        }
        finally { mostPieces = most; }
        await CloseTab("短い紙.md");
        await CloseTab("長い紙.md");
        SelectMode(mode);
    }
}
