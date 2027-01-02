using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Windows.Foundation;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // Clicks on links in live preview, and the key for the outline.
    private async Task CheckPresses(Action<bool, string> check)
    {
        check(!Writes((3, 3), 3, 9) && !Writes((9, 9), 3, 9) && Writes((4, 4), 3, 9) && Writes((8, 8), 3, 9) && Writes((0, 4), 3, 9) && !Writes((0, 3), 3, 9) && !Writes((5, 5), -1, -1),
            "The caret writes a link only between its first and its last sign");
        string home = current!.Path, mode = prefs.Mode;
        SelectMode("live");
        var goal = await vault.Save(new("押した先.md", "着いた", ""));
        const string text = "海の[[押した先|紙]]と[頁](https://example.com/q) と #舟 です\n\n次の行";
        await Open((await vault.Save(new("押す.md", text, ""))).Path);
        var doc = Editor.TextDocument;
        string open = current!.Path;
        int At(string words) => text.IndexOf(words, StringComparison.Ordinal);
        doc.Selection.SetRange(text.Length, text.Length);
        DrawnWords? Line() => InlineStyles.Children.OfType<Grid>().Select(box => box.Tag).OfType<DrawnWords>().FirstOrDefault(line => line.Start == 0);
        await Until(async () => { await Render(); return parsedAt == serial && Line() != null; }, "Live preview of the links");
        InlineStyles.UpdateLayout();
        Rest();
        // The middle of what is drawn for these words, in the line and on the text control.
        Point In(string words)
        {
            var line = Line()!;
            var item = line.Parts.Select(part => part.Item).OfType<Run>().Single(run => run.Text.Contains(words));
            var (first, last) = (item.ContentStart.GetCharacterRect(LogicalDirection.Forward), item.ContentEnd.GetCharacterRect(LogicalDirection.Backward));
            return new((first.X + last.Right) / 2, first.Y + first.Height / 2 + line.Shift);
        }
        Point On(string words)
        {
            InlineStyles.UpdateLayout();
            var box = InlineStyles.Children.OfType<Grid>().Single(box => box.Tag == Line());
            var point = In(words);
            return InlineStyles.TransformToVisual(Editor).TransformPoint(new(Canvas.GetLeft(box) + point.X, Canvas.GetTop(box) + point.Y));
        }
        check(Line()!.LetterAt(In("紙")) == At("紙") && Line()!.LetterAt(In("頁")) == At("頁") && Line()!.LetterAt(new(5000, In("紙").Y)) == null,
            $"A letter is found where it is drawn, and none beside the words ({Line()!.LetterAt(In("紙"))}, {Line()!.LetterAt(In("頁"))})");
        check(LinkUnder(On("紙")) is var (_, from, to) && text[from..to] == "[[押した先|紙]]" && LinkUnder(On("頁")) != null && LinkUnder(On("#舟")) != null && LinkUnder(On("海の")) == null,
            "Links, addresses and tags lead somewhere, and the words around them do not");

        void Click(string words)
        {
            LetPress();
            HoldPress(On(words));
            // So the text control does before anybody is told.
            doc.Selection.SetRange(At(words), At(words));
        }
        launched = null;
        Click("頁");
        check(linkPress != null && TakePress() && doc.Selection.StartPosition == text.Length, "A click on a link leaves the caret where it was");
        await Until(() => Task.FromResult(launched == "https://example.com/q"), "A click opens an address");
        check(current.Path == open && Source() == text && !dirty, "The note stays as it is");

        launched = null;
        Click("頁");
        TakePress();
        LetPress();
        await Task.Delay(SecondClick + 100);
        check(launched == null, "The second click of two opens nothing");
        rested = (text.Length, text.Length);
        Click("頁");
        doc.Selection.SetRange(0, At("頁"));
        check(!HoldsPress() && !TakePress(), "A drag selects");
        rested = (At("頁"), At("頁"));
        await Until(async () => { await Render(); doc.Selection.SetRange(text.Length, text.Length); return parsedAt == serial && Line() != null; }, "The line is drawn again");
        rested = (At("頁"), At("頁"));
        Click("頁");
        check(linkPress == null, "With the caret inside the link a click only places the caret");

        doc.Selection.SetRange(0, 0);
        await Until(async () => { await Render(); return parsedAt == serial && Line() == null; }, "The line with the caret shows its source");
        var sign = Letter(At("(https") + 3);
        var (pad, scroll) = (Editor.Padding, Scroller(Editor)?.VerticalOffset ?? 0);
        check(LinkUnder(new(sign.X + sign.Width / 2 + pad.Left, sign.Y + sign.Height / 2 + pad.Top - scroll)) is var (_, first, last) && text[first..last].StartsWith("[頁]"),
            "Where the signs can be seen a click on them opens the link too, as long as the caret is elsewhere");

        ShowHand(true);
        check(hand, "The pointer becomes a hand over a link");
        ShowHand(false);
        doc.Selection.SetRange(text.Length, text.Length);
        await Until(async () => { await Render(); return parsedAt == serial && Line() != null; }, "The line is drawn for the last click");
        Rest();
        Click("紙");
        check(TakePress(), "A click on a link between notes");
        await Until(() => Task.FromResult(!navigating && current?.Path == goal.Path), "A click opens the note");
        await ReturnToPrevious();
        check(current?.Path == open && doc.Selection.StartPosition == text.Length, "The way back leads to the caret that was there before the click");

        var (right, details, rail) = (prefs.Right, showNarrowDetails, showNarrowRail);
        prefs.Right = showNarrowDetails = false;
        Layout();
        GoToOutline();
        check(Inspector.Visibility == Visibility.Visible, "The key for the outline opens it");
        prefs.Right = showNarrowDetails = false;
        Layout();
        (prefs.Right, showNarrowDetails, showNarrowRail) = (right, details, rail);
        Layout();

        await CloseTab(goal.Path);
        await CloseTab(open);
        foreach (string path in new[] { goal.Path, open })
            await vault.Run("delete", new() { ["path"] = path, ["version"] = (await vault.Read(path)).Version });
        await Open(home);
        SelectMode(mode);
    }
}
