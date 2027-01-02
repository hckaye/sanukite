using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace Sanukite.Desktop;

// Tables, formulas and rules that live preview draws over their lines, and the grounds of callouts
// and code. The text below stays as it is, so a block is as high as its source. What does not fit
// there at a size that can be read keeps its source.
public sealed partial class Workspace
{
    // The visible part of the page of the text control.
    private readonly record struct LiveSheet(Point Origin, double Scroll, double Aside, double Width, double Height);
    // Whole lines that are drawn together. Without a table and a formula it is a rule.
    private readonly record struct LiveBlock(int Start, int End, Table? Table = null, Formula? Formula = null);
    // The rows of a table that can be seen, how high each is, and the height of the text in it, or 0
    // where its own height fits.
    private readonly record struct LiveRows(int First, int Last, double Height, double Line, double Pad);

    // Something that is drawn over whole lines of the text.
    private class DrawnLine(int start, string text, double top)
    {
        public int Start = start;
        public int End => Start + Text.Length;
        public readonly string Text = text;
        // Where it stands in the note, without the scrolling.
        public double Top = top;
        // The part of the text that is looked at after every key.
        public virtual (int Start, int Length) Seen => (0, Text.Length);
        public virtual int SourceAt(Point point) => End;
    }

    // One line of words, and where the text of each run comes from.
    private sealed class DrawnWords(int start, string text, double top, RichTextBlock view) : DrawnLine(start, text, top)
    {
        public readonly RichTextBlock View = view;
        // A line with the same look is not made again.
        public string Look { get; init; } = "";
        // The places inside the line.
        public readonly List<(Inline Item, int Start, int Length)> Parts = [];
        // How far the letters are moved down to stand where the source has them.
        public double Shift;
        // The place in the note of the letter that is drawn here. Beside the words and between the rows is none.
        public int? LetterAt(Point point)
        {
            var place = new Point(point.X, point.Y - Shift);
            if (View.GetPositionFromPoint(place) is not { } near) return null;
            // The nearest place can be on either side of the letter, and the ends of two runs lie between.
            for (int back = 0; back <= 3; ++back)
            {
                var from = View.ContentStart.GetPositionAtOffset(near.Offset - View.ContentStart.Offset - back, LogicalDirection.Forward);
                if (near.Offset - back < View.ContentStart.Offset || from?.GetPositionAtOffset(1, LogicalDirection.Forward) is not { } to) continue;
                Rect left = from.GetCharacterRect(LogicalDirection.Forward), right = to.GetCharacterRect(LogicalDirection.Backward);
                if (place.X < left.X || place.X >= right.Right || point.Y < 0 || point.Y > View.ActualHeight || Math.Abs(left.Y - right.Y) > 1) continue;
                foreach (var (item, start, length) in Parts)
                    if (item.ContentStart.Offset <= from.Offset && from.Offset < item.ContentEnd.Offset)
                        return length == 0 ? null : Start + start + Math.Min(from.Offset - item.ContentStart.Offset, length - 1);
            }
            return null;
        }
        public override int SourceAt(Point point)
        {
            int offset = View.GetPositionFromPoint(new(point.X, Math.Max(0, point.Y - Shift)))?.Offset ?? 0;
            foreach (var (item, from, length) in Parts)
            {
                if (offset > item.ContentEnd.Offset) continue;
                // A formula, a raised number, a character with a name and marks alone are one piece, so the caret goes behind them.
                return Start + from + (item is Run { Text.Length: > 0 } run && (run.Text.Length == length || offset <= item.ContentStart.Offset)
                    ? Math.Clamp(offset - item.ContentStart.Offset, 0, length) : length);
            }
            return End;
        }
    }

    private sealed class DrawnTable(int start, string text, double top, Table table, LiveRows rows, double left, double[] widths,
        (int Start, int Length) seen, int[][] ends) : DrawnLine(start, text, top)
    {
        public readonly Table Table = table;
        public readonly LiveRows Rows = rows;
        public CellPictures Pictures { get; init; } = [];
        public override (int Start, int Length) Seen => seen;
        // The cell at a place, or the nearest one, and how far inside its text the place is.
        public (int Row, int Column, double Inside) CellAt(Point point)
        {
            var (column, inside) = ColumnAt(widths, point.X - left - 1);
            return (Math.Clamp((int)((point.Y - 1) / Rows.Height), Rows.First, Rows.Last), column, inside - Rows.Pad);
        }
        public double WordsWidth(int column) => widths[column] - 2 * Rows.Pad - 1;
        // How far the first words of a cell reach, for the cells where the pointer was.
        public readonly Dictionary<(int Row, int Column), double[]> Reach = [];
        public override int SourceAt(Point point)
        {
            var (row, column, _) = CellAt(point);
            return Start + ends[row - Rows.First][column];
        }
    }

    private static (int Column, double Inside) ColumnAt(double[] widths, double at)
    {
        int column = 0;
        while (column < widths.Length - 1 && at >= widths[column]) at -= widths[column++];
        return (column, at);
    }

    private static int LineStart(string text, int at) => at <= 0 ? 0 : text.LastIndexOf('\n', at - 1) + 1;
    private static int LineEnd(string text, int at) => text.IndexOf('\n', at) is >= 0 and var end ? end : text.Length;

    // What is drawn as a whole on this line, with all of its lines.
    private static LiveBlock? BlockAt(string text, Parsed near, int start, int end)
    {
        if (near.Tables.FirstOrDefault(t => t.Start < end && t.End > start) is { } table)
            return new(LineStart(text, table.Start), LineEnd(text, table.End), table);
        if (near.Math.FirstOrDefault(m => m.Alone && m.Start < end && m.End > start) is { } formula)
            return new(LineStart(text, formula.Start), LineEnd(text, formula.End), Formula: formula);
        return near.Layout.Any(s => s.Kind == "rule" && s.Start >= start && s.Start < end) ? new(start, end) : null;
    }

    // The end of the text of a cell. An empty cell has the range of the delimiter in front of it, and
    // one that is missing at the end of its row that of the next line.
    private static int CellEnd(string text, Cell cell)
    {
        int end = Math.Min(cell.End, text.Length);
        while (end > 0 && text[end - 1] == '\n') --end;
        while (end > cell.Start && text[end - 1] is ' ' or '\t') --end;
        return end;
    }

    // The rows of a table between two places of the page, with one more on each side.
    private static (int First, int Last) RowsBetween(int count, double height, double from, double to)
    {
        int first = Math.Clamp((int)Math.Floor(from / height) - 1, 0, count - 1);
        return (first, Math.Clamp((int)Math.Floor(to / height) + 1, first, Math.Min(count - 1, first + 119)));
    }

    // Draws a block over its lines, or says that they stay as they are written.
    private bool DrawBlock(string text, Parsed near, LiveBlock block, int visible, LiveSheet page, List<LiveTable> known)
    {
        var first = Letter(block.Start);
        double tall = Letter(block.End - 1).Bottom - first.Y;
        if (first.Height <= 0 || tall < first.Height - 1) return false;
        var drawn = new DrawnLine(block.Start, text[block.Start..block.End], first.Y);
        FrameworkElement content;
        if (block.Table is { } table)
        {
            if (LiveTableView(text, table, drawn, tall, page, known) is not var (grid, place)) return false;
            (content, drawn) = (grid, place);
        }
        else if (block.Formula is { } formula)
        {
            if (KnownFormula(formula, page.Width) is not { } picture) return false;
            double scale = Math.Min(1, Math.Min(page.Width / picture.Width, tall / picture.Height));
            if (scale < SmallestFormula) return false;
            content = FormulaImage(picture, scale);
            content.HorizontalAlignment = HorizontalAlignment.Center;
            AutomationProperties.SetAccessibilityView(content, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        }
        else content = new Border { Height = 1, Background = Themed("RuleBrush"), VerticalAlignment = VerticalAlignment.Center };
        content.IsHitTestVisible = false;
        var box = new Grid { Width = Across(text, Math.Max(block.Start, visible), block.End, page), Height = tall };
        AddGround(box, near.Layout.Where(s => s.Start < block.End && s.End > block.Start));
        box.Children.Add(content);
        PutLine(box, drawn, page);
        if (drawn is DrawnTable) liveTables[^1] = liveTables[^1] with { Box = box };
        return true;
    }

    // How wide the lines between two places are. Those that do not wrap reach beyond the page.
    private double Across(string text, int start, int end, LiveSheet page)
    {
        double across = page.Width;
        for (int at = start; !prefs.WrapLines && at < end; at = LineEnd(text, at) + 1)
        {
            if (LineEnd(text, at) is var stop && stop == at) continue;
            var edge = Letter(stop - 1);
            if (edge.Y > page.Scroll + Editor.ActualHeight) break;
            across = Math.Max(across, edge.Right);
        }
        return across;
    }

    private void PutLine(Grid box, DrawnLine line, LiveSheet page)
    {
        box.Tag = line;
        Canvas.SetLeft(box, page.Origin.X - page.Aside);
        Canvas.SetTop(box, page.Origin.Y + line.Top - page.Scroll);
        InlineStyles.Children.Add(box);
    }

    // How wide the words of each column are, by the source of the table.
    private readonly Dictionary<string, double[]> tableWords = [];
    // The tables that are drawn now. One that looks the same the next time is taken as it is.
    private readonly record struct TableLook(double[] Words, LiveRows Rows, double Left, ElementTheme Theme, HashSet<string> Missing);
    private readonly record struct LiveTable(TableLook Look, Grid Grid, Grid? Box);
    private readonly List<LiveTable> liveTables = [];

    private (Grid, DrawnTable)? LiveTableView(string text, Table table, DrawnLine lines, double tall, LiveSheet page, List<LiveTable> known)
    {
        int count = table.Rows.Length, columns = table.Align.Length;
        if (count == 0 || columns == 0 || count * columns > 3000 || table.Rows.Any(row => row.Length < columns)) return null;
        // In a quote or a list it begins where its text does.
        double left = Math.Max(0, Letter(table.Start).X), room = page.Width - left - 1;
        var pictures = TablePictures(table, room, page);
        if (ColumnWords(table, text[table.Start..table.End], room, pictures) is not { } words) return null;
        double pad = words.Sum() + columns * 21 <= room ? 10 : 4;
        double[] widths = [.. words.Select(width => width + 2 * pad + 1)];
        if (widths.Sum() > room) return null;
        // The rows share the height of the source, which has one line more than the table.
        double row = (tall - 1) / count;
        var (first, last) = RowsBetween(count, row, page.Scroll - lines.Top, page.Scroll + Editor.ActualHeight - lines.Top);
        var letter = new TextBlock { Text = "あg", FontFamily = Editor.FontFamily, FontSize = Editor.FontSize };
        letter.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        // A cell can have a line break of its own, for which its row has to be high enough.
        int most = 1;
        foreach (var cells in table.Rows)
            foreach (var cell in cells) most = Math.Max(most, cell.Text.AsSpan().Count('\n') + 1);
        if (most > 1 && row - 1 < most * Editor.FontSize * 1.15) return null;
        var rows = new LiveRows(first, last, row, letter.DesiredSize.Height * most <= row - 1 ? 0 : Math.Max(1, (row - 1) / most), pad);
        var look = new TableLook(words, rows, left, Shell.ActualTheme, missing);
        Grid grid;
        if (known.FindIndex(old => old.Look == look && old.Box != null) is >= 0 and var same)
        {
            grid = known[same].Grid;
            known[same].Box!.Children.Remove(grid);
            known.RemoveAt(same);
        }
        else
        {
            grid = TableGrid(table, widths, rows, pictures);
            grid.HorizontalAlignment = HorizontalAlignment.Left;
            grid.VerticalAlignment = VerticalAlignment.Top;
            grid.Margin = new(left, first * row, 0, 0);
        }
        liveTables.Add(new(look, grid, null));
        var seen = table.Rows[first..(last + 1)];
        int from = LineStart(text, seen[0][0].Start), to = LineEnd(text, seen[^1][0].Start);
        int[][] ends = [.. seen.Select(cells => cells.Take(columns).Select(cell => CellEnd(text, cell) - lines.Start).ToArray())];
        return (grid, new(lines.Start, lines.Text, lines.Top, table, rows, left, widths, (from - lines.Start, to - from), ends) { Pictures = pictures });
    }

    // A formula without a picture, or too high for its row, stays code. So do those of a table with very many.
    private CellPictures TablePictures(Table table, double room, LiveSheet page)
    {
        var found = new CellPictures();
        string[] all = [.. table.Rows.SelectMany(row => row).SelectMany(cell => cell.Pieces ?? []).Where(IsFormula).Select(piece => piece.Text).Distinct()];
        if (all.Length is 0 or > 200) return found;
        var line = LineAround(table.Start);
        foreach (string tex in all)
            if (FittingFormula(CellFormula(tex), room, page, line) is var (picture, scale, _)) found[tex] = (picture, scale);
        return found;
    }

    // Null when the table is plainly wider than its room. One text for each column is enough to measure it.
    private double[]? ColumnWords(Table table, string source, double room, CellPictures pictures)
    {
        int columns = table.Align.Length;
        double least = 0;
        for (int x = 0; x < columns; ++x) least += table.Rows.Max(row => row[x].Text.Length) * Editor.FontSize * 0.1;
        if (least > room) return null;
        string key = $"{Editor.FontFamily.Source}\n{Editor.FontSize}\n{prefs.CodeFont}\n{source}";
        foreach (var (tex, (picture, scale)) in pictures) key += $"\n{tex} {picture.Width * scale:F1}";
        if (tableWords.TryGetValue(key, out var words)) return words;
        if (tableWords.Count >= 60) tableWords.Clear();
        words = new double[columns];
        for (int x = 0; x < columns; ++x)
        {
            var (column, lines) = CellText(pictures.Count > 0, heading: false);
            for (int y = 0; y < table.Rows.Length; ++y)
            {
                if (y == 1)
                    foreach (var run in lines.OfType<Run>())
                        if (run.FontWeight.Weight < FontWeights.SemiBold.Weight) run.FontWeight = FontWeights.SemiBold;
                if (y > 0) lines.Add(new LineBreak());
                FillCell(lines, table.Rows[y][x], live: true, pictures: pictures);
            }
            column.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
            words[x] = Math.Ceiling(column.DesiredSize.Width) + 1;
        }
        return tableWords[key] = words;
    }

    // What a click on this place of a drawn table opens. Its words are measured once the pointer is there.
    private Func<Task>? WayIn(DrawnTable drawn, Point point)
    {
        var (row, column, inside) = drawn.CellAt(point);
        var cell = drawn.Table.Rows[row][column];
        if (cell.Pieces is not { Length: > 0 } pieces) return null;
        double Width(int count)
        {
            var (view, words) = CellText(drawn.Pictures.Count > 0, heading: row == 0);
            FillCell(words, cell with { Pieces = pieces[..count] }, live: true, pictures: drawn.Pictures);
            view.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
            return view.DesiredSize.Width;
        }
        if (!pieces.Any(piece => piece.Target != null || piece.Web != null)) return null;
        if (!drawn.Reach.TryGetValue((row, column), out var reach))
            drawn.Reach[(row, column)] = reach = [.. Enumerable.Range(1, pieces.Length).Select(Width)];
        double free = drawn.WordsWidth(column) - reach[^1];
        inside -= drawn.Table.Align[column] switch { "center" => free / 2, "right" => free, _ => 0 };
        if (inside < 0) return null;
        for (int i = 0; i < pieces.Length; ++i)
        {
            if (inside >= reach[i]) continue;
            return pieces[i] switch
            {
                { Target: { } target } => () => Follow(target),
                { Web: { } web } => () => OpenWeb(web),
                _ => null
            };
        }
        return null;
    }

    // Smaller than this part of its size a formula cannot be read well.
    private const double SmallestFormula = 0.7;
    // Formulas that can be seen and have no picture yet.
    private readonly List<Formula> wantedFormulas = [];
    private bool askingFormulas;

    // The picture of a formula, or null when it is not there yet or the core cannot read it.
    private DrawnFormula? KnownFormula(Formula formula, double room)
    {
        // Headings are hardly larger than the text here.
        formula = formula with { Heading = 0 };
        if (!formulas.TryGetValue(FormulaKey(formula), out var known) || known != null && !known.Fits(room))
        {
            wantedFormulas.Add(formula);
            return null;
        }
        return known;
    }

    // The picture and the size of a formula between words, where the line has the height for it.
    // `above` is the height over the feet of the letters.
    private (DrawnFormula Picture, double Scale, double Above)? FittingFormula(Formula formula, double room, LiveSheet page, (double Above, double Below)? line = null)
    {
        if (KnownFormula(formula, page.Width) is not { } drawn) return null;
        var (above, below) = line ?? LineAround(formula.Start);
        // The room between the lines takes a little more.
        double scale = FormulaScale(drawn.Width, drawn.Height, drawn.Depth, room, above + 2, below + 1);
        return scale >= SmallestFormula ? (drawn, scale, above) : null;
    }
    // The height of a line over the feet of its letters and under them.
    private (double Above, double Below) LineAround(int at)
    {
        var line = Letter(at);
        Editor.TextDocument.GetRange(at, at).GetPoint(HorizontalCharacterAlignment.Left, VerticalCharacterAlignment.Baseline, OnPage, out var feet);
        return (feet.Y - line.Y, line.Bottom - feet.Y);
    }
    private static double FormulaScale(double width, double height, double depth, double room, double above, double below)
    {
        double scale = Math.Min(1, room / Math.Max(1, width));
        if (height > depth) scale = Math.Min(scale, above / (height - depth));
        return depth > 0 ? Math.Min(scale, below / depth) : scale;
    }

    // The pictures come from the core once for each formula, and then the lines are drawn again.
    private void AskFormulas(double room)
    {
        if (wantedFormulas.Count == 0 || askingFormulas) return;
        askingFormulas = true;
        var (owner, items) = (vault, wantedFormulas.DistinctBy(FormulaKey).Take(200).ToArray());
        wantedFormulas.Clear();
        Guard(async () =>
        {
            try
            {
                foreach (var part in items.Chunk(40))
                    if (!await LoadFormulas(part, FormulaSize(part[0]), room, () => closed || vault != owner)) return;
            }
            // The source stays, and the next drawing asks again.
            catch (IOException) { return; }
            finally { askingFormulas = false; }
            // While someone writes, the drawing after the next parse shows them.
            if (prefs.Mode == "live" && ready && !composing && parsedAt == serial) Schedule(syntax, 1);
        });
    }

    // A formula, a raised number, the box of a task or words, in a line of live preview.
    private Inline LiveItem(Piece piece, Link[] links, LiveSheet page)
    {
        if (piece.Task) return TaskMark(piece.Text);
        if (piece.Math is { } formula && FittingFormula(formula, page.Width, page) is var (drawn, scale, _)) return LivePicture(drawn, scale);
        if (!piece.Look.Small || piece.Text.Length == 0) return LiveRun(piece, links);
        // It stands on the feet of the letters, so its own room below raises it.
        var number = new TextBlock
        {
            Text = piece.Text, FontFamily = Editor.FontFamily, FontSize = Editor.FontSize * 0.7,
            Foreground = Themed("JadeBrush"), Margin = new(0, 0, 0, Editor.FontSize * 0.12)
        };
        AutomationProperties.SetAccessibilityView(number, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return new InlineUIContainer { Child = number };
    }

    private static InlineUIContainer LivePicture(DrawnFormula drawn, double scale)
    {
        var picture = FormulaImage(drawn, scale);
        picture.Margin = new(0, 0, 0, -drawn.Depth * scale);
        AutomationProperties.SetAccessibilityView(picture, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return new() { Child = picture };
    }

    private double GroundStep => Editor.FontSize * 0.8;
    // How strong the colour of the bar beside a quote is.
    private const double QuoteBar = 0.45;
    // The quotes on the page that have a bar. A callout has one of its own, and it is the innermost of
    // the quotes that begin on its first line.
    private HashSet<Span> liveQuotes = [];
    private static HashSet<Span> QuotesOf(string text, Span[] layout)
    {
        var titles = layout.Where(IsCallout).Select(s => LineStart(text, s.Start)).ToHashSet();
        return [.. layout.Where(s => s.Kind == "quote").GroupBy(s => LineStart(text, s.Start))
            .SelectMany(line => titles.Contains(line.Key) ? line.OrderBy(s => s.Start).SkipLast(1) : line)];
    }
    private bool HasBar(Span span) => IsCallout(span) || liveQuotes.Contains(span);
    // The colours behind a line, from the page to the innermost quote, callout or block of code, each
    // with the colour of its bar. They cover the source, so they are the colours of the reading view on
    // the page and not clear.
    private List<(Brush Ground, Brush? Bar)> Grounds(IEnumerable<Span> spans)
    {
        var all = new List<(Brush, Brush?)> { (Themed("CanvasBrush"), null) };
        bool code = false;
        foreach (var span in spans)
        {
            code |= span.Kind == "block";
            if (liveQuotes.Contains(span)) all.Add((all[^1].Item1, Mixed(all[^1].Item1, Themed("JadeBrush"), QuoteBar)));
            if (!IsCallout(span) || ToneBrush(span.Kind) is not { } key) continue;
            var tone = Themed(key);
            all.Add((Mixed(all[^1].Item1, tone, 0.1), tone));
        }
        if (code) all.Add((Themed("PanelBrush"), null));
        return all;
    }
    private static Brush Mixed(Brush ground, Brush tone, double part)
    {
        if (ground is not SolidColorBrush { Color: var below } || tone is not SolidColorBrush { Color: var above }) return ground;
        byte Mix(byte a, byte b) => (byte)Math.Round(a + (b - a) * part);
        return new SolidColorBrush(Windows.UI.Color.FromArgb(255, Mix(below.R, above.R), Mix(below.G, above.G), Mix(below.B, above.B)));
    }
    private void AddGround(Grid box, IEnumerable<Span> spans)
    {
        var grounds = Grounds(spans);
        for (int i = Math.Min(1, grounds.Count - 1); i < grounds.Count; ++i)
        {
            var (ground, bar) = grounds[i];
            var area = new Border { Background = ground, IsHitTestVisible = false, Margin = new(Math.Max(0, i - 1) * GroundStep, 0, 0, 0) };
            // The outermost bar stands beside the text.
            if (i > 1 && bar != null) (area.BorderBrush, area.BorderThickness) = (bar, new(3, 0, 0, 0));
            box.Children.Add(area);
        }
    }

    // The ground of a callout or of code, and the bar of a quote. They stand behind the text control, so
    // the line with the caret has them too.
    private sealed class LiveFrame(string kind, int start, int end, Grid view)
    {
        public readonly string Kind = kind;
        public int Start = start, End = end;
        public double Top;
        public readonly Grid View = view;
    }
    private readonly List<LiveFrame> liveFrames = [];
    private string framesLook = "";

    private void DrawFrames(string text, Parsed near, LiveSheet page)
    {
        // Of a closed callout only its title has the ground.
        var found = near.Layout.Where(s => (HasBar(s) || s.Kind == "block") && ClosedAt(s.Start) == null).Take(100)
            .Select(s => IsCallout(s) && liveClosed.FirstOrDefault(fold => fold.Title == LineStart(text, s.Start)) is { } fold ? s with { End = fold.Start - 1 } : s)
            .ToArray();
        if (LiveAreas != null && framesLook == pageLook && found.Length == liveFrames.Count && found.Zip(liveFrames).All(pair =>
            pair.First.Kind == pair.Second.Kind && LineStart(text, pair.First.Start) == pair.Second.Start && pair.First.End == pair.Second.End))
        {
            LiveAreas.Clip = new() { Rect = InlineStyles.Clip.Rect };
            foreach (var frame in liveFrames)
            {
                PlaceFrame(frame, page);
                Canvas.SetLeft(frame.View, page.Origin.X + (double)frame.View.Tag);
            }
            return;
        }
        ClearFrames();
        framesLook = pageLook;
        if (found.Length == 0) return;
        if (LiveAreas == null) FindName(nameof(LiveAreas));
        LiveAreas!.Clip = new() { Rect = InlineStyles.Clip.Rect };
        foreach (var span in found)
        {
            Span[] around = [.. found.Where(s => s != span && HasBar(s) && s.Start <= span.Start && s.End >= span.End)];
            var (ground, bar) = Grounds([.. around, span])[^1];
            double inset = around.Length > 0 ? around.Length * GroundStep : -6;
            bool quote = span.Kind == "quote";
            var view = new Grid { Tag = inset, Width = Math.Max(20, page.Width - inset + (inset < 0 ? 6 : 0)) };
            if (!quote) (view.CornerRadius, view.Background) = (new(6), ground);
            if (bar != null) view.Children.Add(new Border { Width = 3, CornerRadius = new(quote ? 1.5 : 0), HorizontalAlignment = HorizontalAlignment.Left, Background = bar });
            Canvas.SetLeft(view, page.Origin.X + inset);
            var frame = new LiveFrame(span.Kind, LineStart(text, span.Start), span.End, view);
            PlaceFrame(frame, page);
            LiveAreas.Children.Add(view);
            liveFrames.Add(frame);
        }
    }
    private void PlaceFrame(LiveFrame frame, LiveSheet page)
    {
        var top = Letter(frame.Start);
        frame.Top = top.Y - 3;
        frame.View.Height = Math.Max(0, Letter(Math.Max(frame.Start, frame.End - 1)).Bottom - top.Y + 6);
        Canvas.SetTop(frame.View, page.Origin.Y + frame.Top - page.Scroll);
    }
    // The text between two places became longer or shorter. `last` is a place of the text before.
    private void MoveFrames(int first, int last, int change, LiveSheet page)
    {
        foreach (var frame in liveFrames)
        {
            if (frame.Start > last) frame.Start += change;
            if (frame.End >= first) frame.End += change;
            if (frame.End > frame.Start) PlaceFrame(frame, page);
            else frame.View.Height = 0;
        }
        foreach (var arrow in liveArrows)
        {
            if (arrow.Title > last) arrow.Title += change;
            PlaceArrow(arrow, page);
        }
    }

    // Takes all that is drawn from the page.
    private void ClearLive()
    {
        ForgetActive();
        liveArrows.Clear();
        InlineStyles.Children.Clear();
        ClearFrames();
    }
    private void ClearFrames()
    {
        LiveAreas?.Children.Clear();
        liveFrames.Clear();
    }
}
