using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // Marked words, properties, notes inside notes, and the looks of a text that someone writes.
    private async Task CheckLooks(Action<bool, string> check)
    {
        const string text = "---\ntags: [海]\nlist:\n  - a\n---\n# **海**の ==[[文書|音]]==\n\n最初の ==印の **太字**== と\n\n| ==甲== |\n|--|\n| 乙 |\n\n終わり ==ここ==";
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        var doc = Editor.TextDocument;
        string mode = prefs.Mode;
        double size = prefs.FontSize;
        while (prefs.FontSize > 11) ResizeText(-1);
        SelectMode("live");
        await Open((await vault.Save(new("印.md", text, ""))).Path);
        doc.Selection.SetRange(text.Length, text.Length);
        Grid? Box(string words) => InlineStyles.Children.OfType<Grid>().FirstOrDefault(box => box.Tag is DrawnWords line && line.Text.Contains(words));
        await Until(async () => { await Render(); return parsedAt == serial && Box("最初の") != null; }, "Live preview of marked words");
        List<Piece> Pieces(string line) => LivePieces(text, parsed!, At(line), At(line) + line.Length);
        check(Pieces("tags: [海]") is [{ Text: "tags", Look.Muted: true }, { Text: ": " } sign, { Text: "海" } value] && sign.Look == default && value.Look == default &&
            LivePieces(text, parsed!, 0, 3) is [{ Text: "" }] && Pieces("  - a") is [{ Text: "•" }, { Text: " a" }] && liveFrames.Count == 0,
            "The names of the properties are muted, brackets and dashes are left out, and nothing makes a block of code of them");
        check(string.Concat(Pieces("最初の ==印の **太字**== と").Select(p => p.Look.Mark ? $"<{p.Text}>" : p.Text)) == "最初の <印の ><太字> と",
            "The signs around marked words are hidden");
        InlineStyles.UpdateLayout();
        check(Box("最初の")!.Children.OfType<Canvas>().Single().Children is [Border { ActualWidth: > 10, ActualHeight: > 5 } ground] &&
            ground.Background == Themed("MarkBrush"), "Marked words that touch stand on one ground in live preview");
        check(ActiveStyles.Children.OfType<Border>().Count(b => b.Background == Themed("MarkBrush")) == 1, "The words in the line of the caret are marked too");

        // What is written changes only its own line, and the looks do not wait for a pause.
        check(LookDelay(5) == 10 && LookDelay(100) == 10 && LookDelay(200) == 400 && LookDelay(5000) == 1000, "The wait for the looks grows with the work");
        var kept = Box("最初の");
        int seen = 0;
        long was = parsedAt;
        for (int i = 0; i < 15; ++i)
        {
            Insert("あ");
            await Task.Delay(60);
            if (parsedAt != was) (was, seen) = (parsedAt, seen + 1);
        }
        check(seen >= 3, $"The looks follow while someone writes ({seen} of 15 keys, {lookTook:F0} ms)");
        await Until(async () => { await Render(); return parsedAt == serial; }, "The last key is parsed");
        check(kept == Box("最初の") && kept!.Opacity == 1, "A line that did not change is not drawn again");
        long tick = serial;
        var (older, newer) = (ParseNow("# 前", tick - 1), ParseNow(Snapshot(), tick));
        check(await newer is { Headings: [{ Plain: "海の 音" }] } && older.IsCompleted && parsing == null, "One parse runs at a time, and the newest text gets its answer");
        while (doc.CanUndo()) doc.Undo();
        await Task.Yield();
        await Save();

        await Open((await vault.Save(new("素の紙.md", "素", ""))).Path);
        await Open("印.md");
        check(parsedAt == serial && Box("最初の") != null, "A note comes to the page together with its looks");
        SelectMode("read");
        check(previewState.Serial == serial && string.Concat(Preview.Blocks.OfType<Paragraph>().SelectMany(p => p.Inlines).OfType<Run>().Select(run => run.Text)).Contains("最初の 印の "),
            "The reading view comes as a whole too");
        SelectMode("live");
        check(Box("最初の") != null, "So does live preview");
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of marked words");
        Preview.UpdateLayout();
        DrawAreas();
        check(previewMarked.Count == 3 && PreviewAreas.Children.OfType<Border>().Count(b => b.Background == Themed("MarkBrush") && b.Width > 10) >= 3,
            "The reading view marks the words");
        check(previewTables[0].Grid.Children.OfType<Border>().First().Child is Grid { Children: [Canvas, TextBlock] }, "A cell marks its words");
        var top = (Paragraph)Preview.Blocks[0];
        check(top.Margin.Left == 0 && top.Inlines[0] is Run { Text: "tags" } name && name.Foreground == Themed("MutedBrush"),
            "The properties are text at the top of the reading view");

        await vault.Save(new("埋め込み.md", "# 題\n\n- **太い** [[文書]]\n- [ ] 切符\n\n![[文書]]\n", ""));
        const string outer = "前\n![[埋め込み]] 後\n次の行";
        await Refresh();
        await Open((await vault.Save(new("親.md", outer, ""))).Path);
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of a note inside a note");
        var page = Preview.Blocks.OfType<Paragraph>().ToArray();
        var runs = page.SelectMany(p => p.Inlines).OfType<Run>().ToArray();
        string said = string.Concat(runs.Select(run => run.Text));
        check(runs.Any(r => r.Text.Trim() == "題" && r.FontSize > Editor.FontSize) && runs.Any(r => r.Text == "太い" && r.FontWeight.Weight >= 700) &&
            said.Contains("• ") && !said.Contains("**") && !said.Contains("[[") && !said.Contains("- ["), "A note inside a note has the looks of the reading view");
        check(previewAreas.Count(area => area.Kind == "embed") == 1 && page.SelectMany(p => p.Inlines).OfType<Hyperlink>().Count() == 3,
            "A note inside of that stays a link");
        int next = outer.IndexOf("次", StringComparison.Ordinal);
        check(((Run)page[^1].Inlines[0]).Text.Trim() == "次の行" && SourceOf(ReaderAt(next)!) == next, "The text after an embedded note keeps its place");

        const string inner = "| 名 | 数 |\n|:--|--:|\n| 海 | 2 |\n\n式 $x^2$\n\n```js\nlet a\n```\n\n> [!note] 題\n> 一\n> 二\n> - 三\n";
        await vault.Save(new("中身.md", inner, ""));
        await Refresh();
        await Open((await vault.Save(new("外側.md", "![[中身]]", ""))).Path);
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of a note with a table inside");
        page = [.. Preview.Blocks.OfType<Paragraph>()];
        var holders = page.SelectMany(p => p.Inlines).OfType<InlineUIContainer>().Select(slot => slot.Child).ToArray();
        check(holders is [ScrollViewer { Content: Grid { ColumnDefinitions.Count: 2, Children.Count: 4 } }, Image] && previewTables is [{ Left: > 0 }],
            "The columns of a table in an embedded note line up, and its formula is drawn");
        check(previewAreas.Select(area => area.Kind).Order().SequenceEqual(["block", "callout-blue", "embed"]) && PreviewAreas.Children.Count == 3 &&
            PreviewAreas.Children.OfType<Grid>().Count(area => area.Children.OfType<Border>().Any(bar => bar.Width == 3)) == 2, "Its code has a ground, and its callout has one bar for all of its lines");
        await CheckCellFormulas(check);
        await CheckHeadings(check);
        while (prefs.FontSize < size) ResizeText(1);
        Notice.IsOpen = false;
        SelectMode(mode);
    }

    // Headings, quotes and code between words in live preview, also in the line with the caret.
    private async Task CheckHeadings(Action<bool, string> check)
    {
        const string text = "# 大きい見出し\n\n## **中**くらい\n\n> 引用の文\n> > 内側\n\n> [!note] 題\n> 文\n\n**太い** と `code` の行\n\n終わり";
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        var doc = Editor.TextDocument;
        SelectMode("live");
        await Open((await vault.Save(new("見出しの形.md", text, ""))).Path);
        doc.Selection.SetRange(text.Length, text.Length);
        (Grid Box, DrawnWords Line)? Drawn(string words) => InlineStyles.Children.OfType<Grid>().Where(box => box.Tag is DrawnWords line && line.Text.Contains(words))
            .Select(box => ((Grid, DrawnWords)?)(box, (DrawnWords)box.Tag)).FirstOrDefault();
        await Until(async () => { await Render(); return parsedAt == serial && Drawn("大きい") != null && Drawn("太い") != null; }, "Live preview of headings");
        InlineStyles.UpdateLayout();
        (double Size, double Indent, int Weight, bool High) Look(string words)
        {
            var (box, line) = Drawn(words)!.Value;
            var rich = (Paragraph)line.View.Blocks[0];
            var run = (Run)rich.Inlines[^1];
            return (run.FontSize / Editor.FontSize, rich.TextIndent, run.FontWeight.Weight, Math.Abs(box.Height - Letter(line.Start).Height) < 1);
        }
        var (first, second) = (Look("大きい"), Look("くらい"));
        check(first is { Size: > 1.3, Indent: 0, Weight: 700, High: true } && second is { Size: > 1.1, Indent: 0, Weight: 700, High: true } && second.Size < first.Size - 0.1,
            $"Headings are larger than the text, from the edge of the page and in the height of their source ({first}, {second})");
        check(Look("太い").Indent == 0 && RowHeading(1, 1.2) is > 1.1 and < 1.3 && RowHeading(1, 0.9) == 1 && RowHeading(1, 2.2) == HeadingSize(1), "A line begins where its first sign stood, and a low row has a smaller heading");
        check(liveFrames.Select(frame => frame.Kind).SequenceEqual(["quote", "quote", "callout-blue"]) && liveFrames[0].View is { Background: null, Children: [Border { Width: 3 }] } &&
            !LivePieces(text, parsed!, At("> 引用"), At("\n> >")).Any(piece => piece.Look.Muted), "A quote has a bar and the colour of the text, and a callout only its own bar");
        var (row, code) = Drawn("太い")!.Value;
        check(row.Children.OfType<Canvas>().Single().Children is [Border { ActualWidth: > 10, ActualHeight: > 5 } ground] && ground.Background == Themed(CodePen) &&
            LivePieces(text, parsed!, code.Start, code.End).Single(piece => piece.Text == "code").Look is { Ground: true, Accent: false }, "Code between words has a ground and the colour of the text");

        // The letters of the line with the caret are covered once, except where the caret or a selection is.
        Border[] Covers() => [.. activeViews.Select(view => view.View).OfType<Border>().Where(view => view.Child != null)];
        string Covered() => string.Concat(Covers().Select(cover => ((Run)((Paragraph)((RichTextBlock)cover.Child).Blocks[0]).Inlines[0]).Text)).Replace('\u00A0', ' ');
        async Task Show(int from, int to)
        {
            doc.Selection.SetRange(from, to);
            await Until(async () => { await Render(); return parsedAt == serial && liveActive.Start == 0; }, "The line with the caret");
            DrawActive();
        }
        await Show(4, 4);
        var halves = Covers();
        check(Covered() == "# 大きい見出し" && ActiveStyles is not { Children.Count: > 0 } && halves is [{ Clip: not null }, { Clip: not null }] &&
            Math.Abs(Canvas.GetLeft(halves[0]) + halves[0].Width - Canvas.GetLeft(halves[1])) < 1 && Math.Abs(halves[0].Width + halves[1].Width - Letter(At("し\n")).Right) < 1,
            $"The heading with the caret is drawn once, in the width of its source ({Covered()}, {halves.Length})");
        await Show(2, 5);
        check(Covered() == "# 見出し", $"What is selected stays as the text control shows it ({Covered()})");
        await Show(4, 4);
        (composing, composed) = (true, (3, 5));
        DrawActive();
        string written = Covered();
        composed = null;
        DrawActive();
        check(written == "# 大見出し" && Covers().Length == 0, $"Nothing covers what an input method writes ({written})");
        composing = false;
        check(!doc.CanUndo() && !dirty && Source() == text, "Looks change neither the note nor its history");

        Editor.Focus(FocusState.Programmatic);
        bool typed = Editor.FocusState != FocusState.Unfocused;
        SelectMode("read");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of quotes and code");
        check(!typed || Reader.FocusState != FocusState.Unfocused, "The page that is read has the keyboard, and no button beside it");
        Preview.UpdateLayout();
        DrawAreas();
        string found = string.Join(", ", previewAreas.Select(area => $"{area.Kind} {area.Left}").Concat(previewMarked.Select(mark => mark.Pen))
            .Concat(PreviewAreas.Children.OfType<Border>().Select(ground => $"{ground.Width:F0}x{ground.Height:F0}")));
        check(previewAreas.Select(area => area.Kind).SequenceEqual(["quote", "quote", "callout-blue"]) && previewAreas[0].Left < previewAreas[1].Left &&
            previewMarked is [{ Pen: CodePen }] && PreviewAreas.Children.OfType<Border>().Any(ground => ground.Background == Themed(CodePen) && ground.Width > 10),
            $"The reading view has the bars of quotes and the ground of code ({found})");
    }

    // Formulas in the cells of a table, in both views and in a note inside another one.
    private async Task CheckCellFormulas(Action<bool, string> check)
    {
        const string text = "| 名 | 式 |\n|:--|:-:|\n| 二乗 | ==$x^2$== と |\n| なし | $\\no$ |\n| 長い | $\\displaystyle\\displaystyle\\displaystyle\\displaystyle y$ |\n\n終わり";
        static Paragraph? Line(UIElement? view) => view switch
        {
            Grid { Children: [Canvas, RichTextBlock words] } => Line(words),
            RichTextBlock { Blocks: [Paragraph line] } => line,
            _ => null
        };
        static bool Drawn(Inline item) => item is InlineUIContainer { Child: Image { Width: > 3, Height: > 3 } };
        bool AllDrawn(Grid grid)
        {
            Border[] boxes = [.. grid.Children.OfType<Border>()];
            return boxes.Length == 8 && boxes[2].Child is TextBlock && Line(boxes[3].Child)?.Inlines is [var square, Run { Text: " と" }] && Drawn(square) &&
                Line(boxes[5].Child)?.Inlines is [Run { Text: "\\no" }] && Line(boxes[7].Child)?.Inlines is [var letter] && Drawn(letter);
        }
        double Words(string words)
        {
            var (view, line) = CellText(pictures: false, heading: false);
            line.Add(new Run { Text = words });
            view.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
            return view.DesiredSize.Width;
        }
        double most = Words("displaystyledisplaystyledisplaystyle");

        SelectMode("read");
        await Open((await vault.Save(new("表の式.md", text, ""))).Path);
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of formulas in a table");
        check(previewTables is [{ Least: [0, > 20] } read] && AllDrawn(read.Grid) && read.Wanted[1] >= read.Least![1] && read.Wanted[1] < most,
            "The reading view draws the formulas of a table, keeps one that it cannot read as code, and its columns fit the pictures");
        previewState = default;
        await DrawPreview(text, parsed!);
        check(previewTables is [{ Least: [0, > 20] } again] && AllDrawn(again.Grid) && again.Wanted[1] < most, "Pictures that are there already come with the page");
        await vault.Save(new("表の式の外.md", "![[表の式]]", ""));
        await Refresh();
        await Open("表の式の外.md");
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of formulas in a table of another note");
        check(previewTables is [var inner] && AllDrawn(inner.Grid), "A note inside another one draws them too");
        // The heading sets the width of this column, so the cell keeps its size when the picture comes.
        string marked = $"| {new string('長', 30)} |\n|--|\n| ==$\\displaystyle\\displaystyle\\displaystyle x$== |";
        await Open((await vault.Save(new("印の式.md", marked, ""))).Path);
        await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState; }, "Reading view of a marked formula in a table");
        var pair = (Grid)previewTables[0].Grid.Children.OfType<Border>().Last().Child;
        double[] grounds = [.. ((Canvas)pair.Children[0]).Children.OfType<Border>().Select(ground => ground.Width)];
        check(Line(pair)?.Inlines is [var sign] && Drawn(sign) && grounds.All(width => width < 60),
            $"The ground behind a marked formula in a cell is as wide as its picture ({string.Join(", ", grounds)})");

        SelectMode("live");
        await Open("表の式.md");
        Editor.TextDocument.Selection.SetRange(text.Length, text.Length);
        await Until(async () => { await Render(); return parsedAt == serial && liveTables is [{ Grid: var grid }] && AllDrawn(grid); }, "Live preview draws the formulas of a table");
        check(liveTables.Single().Look.Words[1] < most && InlineStyles.Children.OfType<Grid>().Select(box => box.Tag).OfType<DrawnTable>().Single().Pictures.Count == 2,
            "Its columns fit the pictures too");
        await Save();
    }

    // The outline beside the text, and the two sides of the split view.
    private async Task CheckOutline(Action<bool, string> check)
    {
        var (right, details, rail, mode) = (prefs.Right, showNarrowDetails, showNarrowRail, prefs.Mode);
        prefs.Right = showNarrowDetails = true;
        SelectMode("live");
        string text = string.Concat(Enumerable.Range(1, 60).Select(i => $"## **{i}** 番目\n\n" + string.Concat(Enumerable.Repeat("文章。\n\n", 8))));
        int Start(int number) => text.IndexOf($"## **{number}**", StringComparison.Ordinal);
        await Open((await vault.Save(new("見出し.md", text, ""))).Path);
        showNarrowDetails = true;
        Layout();
        await Until(async () => { await Render(); return parsedAt == serial && outlineRows.Count == 60 && Outline.ActualHeight > 0; }, "The outline");
        string[] Heard() => [.. Hear(Outline).Select(item => item.Name)];
        for (int turn = 0; turn < 100 && !Heard().Contains("1 番目"); turn++) await Task.Delay(50);
        check(outlineRows[1].Title == "2 番目" && Heard().Contains("1 番目"),
            $"The outline has the headings without Markdown ({outlineRows[1].Title}; {string.Join(", ", Heard().Take(4))})");
        var reach = Links.TransformToVisual(Inspector).TransformPoint(default).Y;
        check(Outline.ActualHeight <= Inspector.ActualHeight * 0.5 && reach < Inspector.ActualHeight, "A long outline leaves room for the links");
        Jump(Start(40));
        await Until(() => Task.FromResult(holds[0] == null && Outline.SelectedIndex == 39), "The heading of the part on the screen is marked");
        Outline.UpdateLayout();
        check(Outline.ContainerFromIndex(39) is ListViewItem { IsSelected: true }, "The marked heading stays in sight in the outline");
        Scroller(Editor)!.ChangeView(null, 0, null, true);
        await Until(() => Task.FromResult(Outline.SelectedIndex == 0), "The mark follows the page");
        string longer = current!.Path;
        await Open((await vault.Save(new("短い見出し.md", "# 一\n## 二\n### 三\n## 四", ""))).Path);
        showNarrowDetails = true;
        Layout();
        await Until(async () => { await Render(); return parsedAt == serial && outlineRows.Count == 4 && Outline.SelectedIndex == 0; }, "A short note marks its first heading");
        await Open(longer);
        await Until(async () => { await Render(); return parsedAt == serial && outlineRows.Count == 60; }, "The long note again");

        var (left, focus) = (prefs.Left, focused);
        prefs.Left = prefs.Right = showNarrowDetails = showNarrowRail = false;
        Layout();
        Shell.UpdateLayout();
        if (PageArea.ActualWidth > 620)
        {
            SelectMode("split");
            await Until(async () => { await Render(); return previewDone.Serial == serial && previewDone == previewState && holds[0] == null && holds[1] == null; }, "The split view");
            bool Near(bool reading, int at) => PageView(reading) is { } page && TopOf(reading, page) is { } top && Math.Abs(top.At - at) <= 12;
            async Task Scroll(bool reading, int at)
            {
                readerLeads = reading;
                ReleaseHolds();
                var page = PageView(reading)!;
                page.ChangeView(null, page.VerticalOffset + LineOn(reading, page, at)!.Value.Below, null, true);
                await Until(() => Task.FromResult(Near(reading, at) && Near(!reading, at) && holds[0] == null && holds[1] == null),
                    $"The {(reading ? "text follows the page that is read" : "page that is read follows the text")}");
                double rests = page.VerticalOffset;
                await Task.Delay(200);
                check(Math.Abs(page.VerticalOffset - rests) < 1, "The side that someone scrolls stays where it is");
            }
            await Scroll(false, Start(30));
            await Scroll(true, Start(12));
        }
        (prefs.Left, prefs.Right, showNarrowDetails, showNarrowRail, focused) = (left, right, details, rail, focus);
        SelectMode(mode);
        Layout();
    }

    // Words in any order, templates, Escape, narrow windows, notices and the keyboard after a replacement.
    private async Task CheckSteps(Action<bool, string> check)
    {
        int Rank(string typed, string path, params string[] others) => Typed.Rank(path, others, typed, Typed.Words(typed));
        check(Rank("海 夏", "旅行/夏の海.md") == 5 && Rank("海　夏", "旅行/夏の海.md") == 5 && Rank("旅行 海", "旅行/夏の海.md") == 6 &&
            Rank("お出かけ 夏", "旅行/夏の海.md", "家族のお出かけ") == 6 && Rank("夏 山", "旅行/夏の海.md") == Typed.Unlike &&
            Rank("夏海", "旅行/夏の海.md") == Typed.Unlike && Rank("夏の", "旅行/夏の海.md") == 1 && Rank("旅行/", "旅行/夏の海.md") == 4,
            "Typed words find a note in any order, and letters alone do not");
        check(Typed.Find(["一覧の 名前", "名前 と 一覧", "名前"], null, "名前 一覧").SequenceEqual(["一覧の 名前", "名前 と 一覧"]) &&
            Typed.Find(["a/夏.md", "b/夏 a.md"], NoteRow, "a 夏").SequenceEqual(["b/夏 a.md", "a/夏.md"]) &&
            Typed.Find(["前へ", "名 前"], null, "名 前").SequenceEqual(["名 前"]), "A list has the names with every word before the others");

        await InsertTemplate();
        check(Notice is { IsOpen: true, Message: "テンプレートのフォルダーが設定されていません。", ActionButton: Button { Content: "フォルダーを選ぶ…" } },
            "Without a folder for templates no list of all notes appears");
        await vault.Save(new("テンプレート/会議.md", "# 会議", ""));
        var choosing = InsertTemplate();
        var dialog = await Opened("テンプレートを挿入…");
        await Until(() => Task.FromResult(Inside(dialog).OfType<TextBlock>().Any(line => string.Concat(line.Inlines.OfType<Run>().Select(run => run.Text)) == "会議   テンプレート")),
            "A template is called by its name");
        dialog.Hide();
        await choosing;

        Message("移動しました。");
        Shell.UpdateLayout();
        double height = NoteArea.ActualHeight;
        check(Grid.GetRow(NoticeBox) == 2 && NoticeBox.VerticalAlignment == VerticalAlignment.Bottom, "News lies over the lower edge of the page");
        Notice.IsOpen = false;
        Shell.UpdateLayout();
        check(NoteArea.ActualHeight == height && NoticeBox.Visibility == Visibility.Collapsed, "News does not move the page");
        Message("失敗", InfoBarSeverity.Error);
        check(Grid.GetRow(NoticeBox) == 1, "A problem stands above the page");
        Notice.IsOpen = false;

        check(Arrange(1200, true, true, 244, 238) == new Sides(244, false, 238, false) && Arrange(700, true, false, 300, 238) == new Sides(240, false, 0, false) &&
            Arrange(600, true, false, 244, 238) == new Sides(244, true, 0, false) && Arrange(600, false, true, 244, 238) == new Sides(0, false, 238, true) &&
            Arrange(780, true, true, 244, 238) == new Sides(244, false, 238, true), "Panels lie over the text where it would get too narrow");
        var (left, right, rail, details, mode) = (prefs.Left, prefs.Right, showNarrowRail, showNarrowDetails, prefs.Mode);
        SelectMode("live");
        FocusEditor();
        ShowFind(false);
        focused = true;
        Layout();
        check(StepBack() && !Finding && focused, "Escape closes the search first");
        sides = new(244, true, 0, false);
        check(PanelOver && StepBack() && !PanelOver && focused, "Then it closes a panel that lies over the text");
        check(StepBack() && !focused, "Then it ends focus mode");
        prefs.Left = showNarrowRail = true;
        Layout();
        FileList.Focus(FocusState.Programmatic);
        if (!PanelOver && HasFocus(Rail)) check(StepBack() && HasFocus(Editor) && Rail.Visibility == Visibility.Visible, "From a panel beside the text the keyboard comes back");
        (prefs.Left, prefs.Right, showNarrowRail, showNarrowDetails) = (left, right, rail, details);
        Layout();

        await Open((await vault.Save(new("置き換え.md", "甲 甲 乙", ""))).Path);
        ShowFind(true);
        Needle.Text = "甲";
        Replacement.Text = "丙";
        Locate(0);
        if (ReplaceAllButton.Focus(FocusState.Programmatic))
        {
            ((IInvokeProvider)new ButtonAutomationPeer(ReplaceAllButton)).Invoke();
            await Until(() => Task.FromResult(Snapshot() == "丙 丙 乙" && !ReplaceAllButton.IsEnabled), "Replace all");
            check(HasFocus(Editor), "After the last replacement the keyboard is in the text");
        }
        HideFind();
        while (Editor.TextDocument.CanUndo()) Editor.TextDocument.Undo();
        await Task.Yield();
        await Save();
        SelectMode(mode);
    }
}
