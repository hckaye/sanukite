using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;

namespace Sanukite.Desktop;

// Formulas and the areas behind the text of the reading view. The core draws a formula, this file places it.
public sealed partial class Workspace
{
    // Sizes in the units of the page.
    private sealed record DrawnFormula(BitmapImage Source, double Width, double Height, double Depth, double Whole, double Room)
    {
        // Where a formula breaks depends on the room, unless it needs only one line.
        public bool Fits(double room) => Room == room || Whole <= Math.Min(room, Room);
    }
    // Marks: in a cell of a table the words that are marked there.
    private sealed record FormulaSlot(Formula Formula, Paragraph Line, Inline Item, List<(Inline First, Inline Last, string Pen)>? Marks = null);

    // A formula in a cell of a table. One that leads somewhere stays code, as a link holds only words.
    private static bool IsFormula(CellPiece piece) => piece.Target == null && piece.Web == null && piece.Look.Contains("math");
    private static bool HasFormula(Cell cell) => cell.Pieces?.Any(IsFormula) == true;
    private static Formula CellFormula(string tex) => new(0, 0, Display: false, Alone: false, Heading: 0, tex);
    // The pictures for a drawn table and their scales, by the TeX.
    private sealed class CellPictures : Dictionary<string, (DrawnFormula Picture, double Scale)>;

    private readonly Dictionary<string, DrawnFormula?> formulas = [];
    private readonly List<FormulaSlot> previewFormulas = [];
    // The lines of a quote, a callout or a note inside the open one, which have a bar at their left, and of code.
    private readonly record struct PreviewArea(string Kind, Paragraph First, Paragraph Last, double Left);
    private readonly List<PreviewArea> previewAreas = [];
    // Marked words and code between words, by the first and the last piece of their paragraph.
    private readonly List<(Paragraph Line, int First, int Last, string Pen)> previewMarked = [];
    // Draws the grounds again in the cells of tables that have marked words and a formula.
    private readonly List<Action> markedCells = [];
    private double formulaRoom;

    private double FormulaSize(Formula formula) =>
        Editor.FontSize * 1.12 * HeadingSize(formula.Heading);

    private double FormulaRoom(Paragraph line) => Math.Max(80, PreviewWidth - line.Margin.Left);

    // The page for reading is made only when it is first shown.
    private string FormulaColor =>
        (Preview?.Foreground ?? Editor.Foreground) is SolidColorBrush { Color: var c } ? $"#{c.R:x2}{c.G:x2}{c.B:x2}" : "#000000";

    private string FormulaKey(Formula formula) => string.Join('\n', FormulaSize(formula), FormulaColor,
        Shell.XamlRoot?.RasterizationScale ?? 1, formula.Display, formula.Tex);

    // A picture from an earlier drawing appears at once. Until then, and for a formula that
    // the core cannot read, the note shows its source.
    private void PlaceFormula(Formula formula, string source, Paragraph line)
    {
        var item = new Run { Text = source };
        line.Inlines.Add(item);
        PlaceFormula(new(formula, line, item));
    }
    private void PlaceFormula(FormulaSlot slot)
    {
        if (!formulas.TryGetValue(FormulaKey(slot.Formula), out var known)) previewFormulas.Add(slot);
        else if (known != null)
        {
            if (!known.Fits(FormulaRoom(slot.Line))) previewFormulas.Add(slot);
            else previewFormulas.Add(ShowFormula(slot, known));
        }
    }

    private FormulaSlot ShowFormula(FormulaSlot slot, DrawnFormula drawn)
    {
        double room = FormulaRoom(slot.Line);
        // A formula that is still wider than the page becomes smaller as a whole.
        double scale = Math.Min(1, room / drawn.Width);
        var picture = FormulaImage(drawn, scale);
        AutomationProperties.SetName(picture, slot.Formula.Tex);
        FrameworkElement child = picture;
        if (slot.Formula.Alone)
        {
            picture.HorizontalAlignment = HorizontalAlignment.Center;
            var row = new Grid { Width = room, Margin = new(0, 6, 0, 6) };
            row.Children.Add(picture);
            child = row;
        }
        else
        {
            // The part below the baseline hangs into the space between the lines.
            picture.Margin = new(0, 0, 0, -Math.Min(drawn.Depth * scale, Editor.FontSize * 0.62));
        }
        var place = new InlineUIContainer { Child = child };
        int at = slot.Line.Inlines.IndexOf(slot.Item);
        slot.Line.Inlines.RemoveAt(at);
        slot.Line.Inlines.Insert(at, place);
        for (int i = 0; i < slot.Marks?.Count; ++i)
        {
            var (first, last, pen) = slot.Marks[i];
            slot.Marks[i] = (first == slot.Item ? place : first, last == slot.Item ? place : last, pen);
        }
        return slot with { Item = place };
    }

    private static Image FormulaImage(DrawnFormula drawn, double scale) => new()
    {
        Source = drawn.Source, Width = drawn.Width * scale, Height = drawn.Height * scale, Stretch = Stretch.Fill
    };

    // Asks the core for formulas of one size and one width, and keeps their pictures.
    private async Task<bool> LoadFormulas(Formula[] part, double size, double room, Func<bool> stale)
    {
        double zoom = Shell.XamlRoot?.RasterizationScale ?? 1;
        var keys = part.Select(FormulaKey).ToArray();
        var items = new JsonArray(part.Select(f => (JsonNode?)new JsonObject { ["tex"] = f.Tex, ["display"] = f.Display }).ToArray());
        var pictures = await vault.Call<FormulaPicture?[]>("math", new()
        {
            ["items"] = items, ["size"] = size * zoom, ["color"] = FormulaColor, ["width"] = room * zoom
        });
        if (stale()) return false;
        if (formulas.Count + part.Length > 1000) formulas.Clear();
        foreach (var (key, made) in keys.Zip(pictures))
        {
            DrawnFormula? drawn = null;
            if (made is { Png: var png })
            {
                var source = new BitmapImage();
                using var data = new MemoryStream(png, writable: false);
                using var input = data.AsRandomAccessStream();
                await source.SetSourceAsync(input);
                if (stale()) return false;
                drawn = new(source, made.Width / zoom, made.Height / zoom, made.Depth / zoom, made.Whole / zoom, room);
            }
            formulas[key] = drawn;
        }
        return true;
    }

    private async Task DrawFormulas(Func<bool> stale)
    {
        formulaRoom = PreviewWidth;
        bool Waits(FormulaSlot slot) => !formulas.TryGetValue(FormulaKey(slot.Formula), out var known) ||
            known != null && !known.Fits(FormulaRoom(slot.Line));
        // One request holds formulas of one size and one width.
        foreach (var group in previewFormulas.Take(1000).Where(Waits)
            .GroupBy(s => (Size: FormulaSize(s.Formula), Room: FormulaRoom(s.Line))).ToArray())
            foreach (var part in group.Chunk(40))
            {
                if (!await LoadFormulas([.. part.Select(s => s.Formula)], group.Key.Size, group.Key.Room, stale)) return;
                foreach (var slot in part)
                    if (previewFormulas.IndexOf(slot) is >= 0 and var at && formulas.GetValueOrDefault(FormulaKey(slot.Formula)) is { } drawn)
                        previewFormulas[at] = ShowFormula(slot, drawn);
            }
        // A picture is seldom as wide as its TeX.
        foreach (var (_, grid, wanted, least, _) in previewTables)
            if (least != null) MeasureCells(grid, wanted, least);
        FitPreview();
        if (markedCells.Count == 0) return;
        // A cell keeps its size where another one sets the width of the column.
        Preview.UpdateLayout();
        foreach (var draw in markedCells) draw();
    }

    // A narrower or wider page breaks long formulas at other places.
    private void FitFormulas()
    {
        double width = PreviewWidth;
        foreach (var slot in previewFormulas)
            if (slot.Item is InlineUIContainer { Child: Grid row }) row.Width = FormulaRoom(slot.Line);
        if (previewFormulas.Count == 0 || width == formulaRoom) return;
        formulaRoom = width;
        var state = previewState;
        Guard(async () =>
        {
            await Task.Delay(120);
            if (!closed && width == PreviewWidth && state == previewState)
                await DrawFormulas(() => closed || state != previewState || width != PreviewWidth);
        });
    }

    private static string? ToneBrush(string kind) => kind switch
    {
        "code-keyword" or "callout-purple" => "CodeKeywordBrush",
        "code-string" or "callout-green" => "CodeStringBrush",
        "code-comment" or "callout-gray" => "CodeCommentBrush",
        "code-number" or "callout-orange" => "CodeNumberBrush",
        "code-name" or "callout-blue" => "CodeNameBrush",
        "code-added" => "CodeAddedBrush",
        "code-removed" or "callout-red" => "CodeRemovedBrush",
        "callout-teal" => "JadeBrush",
        _ => null
    };

    // The areas stand behind the text, so a selection can still cross them.
    private void DrawAreas()
    {
        PreviewAreas.Children.Clear();
        MarkFoundSoon();
        if (previewAreas.Count + previewMarked.Count == 0 || Preview.ActualWidth <= 0) return;
        double left = Preview.TransformToVisual(PreviewAreas).TransformPoint(default).X;
        foreach (var (kind, first, last, inset) in previewAreas.Take(300))
        {
            var top = first.ContentStart.GetCharacterRect(LogicalDirection.Forward);
            var bottom = last.ContentEnd.GetCharacterRect(LogicalDirection.Backward);
            double height = bottom.Bottom - top.Top;
            // A quote and a note inside the open one have only the bar, and code only the ground.
            bool quote = kind == "quote", embed = kind == "embed", code = kind == "block";
            if ((quote ? "JadeBrush" : embed ? "MutedBrush" : code ? "PanelBrush" : ToneBrush(kind)) is not { } key || !(height > 0)) continue;
            var tone = Themed(key);
            var tint = quote || embed ? null : code ? tone : tone is SolidColorBrush { Color: var color } ? new SolidColorBrush(color) { Opacity = 0.1 } : tone;
            var area = new Grid { Width = Math.Max(20, Preview.ActualWidth - inset), Height = height + 10, CornerRadius = new(6), Background = tint };
            if (!code) area.Children.Add(new Border { Width = 3, HorizontalAlignment = HorizontalAlignment.Left, Background = tone, Opacity = quote ? QuoteBar : embed ? 0.5 : 1 });
            Canvas.SetLeft(area, left + inset);
            Canvas.SetTop(area, top.Top - 5);
            PreviewAreas.Children.Add(area);
        }
        foreach (var (line, first, last, pen) in previewMarked.Take(500))
        {
            if (last >= line.Inlines.Count) continue;
            foreach (var row in RowsOf(line.Inlines[first], line.Inlines[last]))
                PreviewAreas.Children.Add(MarkGround(Under(new(row.X + left, row.Y, row.Width, row.Height), pen), pen));
        }
    }
}
