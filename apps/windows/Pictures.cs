using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics.Imaging;

namespace Sanukite.Desktop;

// The pictures of the reading view and the notes inside the open one. They are read as they come near
// the screen. What was read stands on the page at once when it is drawn again, and is read anew only
// when its file is another one.
public sealed partial class Workspace
{
    private const int MostPictures = 60, MostEmbeds = 60;
    private const double WidestPicture = 480, HighestPicture = 320;
    private const int LongestSide = 960;
    // What the pictures take that are kept. Those near the screen stay in any case.
    private const long MostPictureBytes = 64_000_000;

    private sealed record Stamp(string File, long Size, DateTime Changed);
    // What a file gave when it was read last. Without a stamp it was not there, and without a source
    // Windows cannot show it.
    private sealed class KeptPicture(Stamp? stamp, ImageSource? source = null)
    {
        public readonly Stamp? Stamp = stamp;
        public readonly ImageSource? Source = source;
        // The size of the whole picture. An SVG tells none.
        public double Width { get; init; }
        public double Height { get; init; }
        // The longest side that it was made small for.
        public int Side { get; init; } = int.MaxValue;
        public long Bytes { get; init; }
        // Another program may have held the file.
        public bool Again { get; init; }
        public long Used;
    }
    private sealed class PictureSlot(string file, string name, double? asked, double inset)
    {
        public readonly string File = file, Name = name;
        public readonly double? Asked = asked;
        public readonly double Inset = inset;
        public readonly InlineUIContainer Item = new();
        public KeptPicture? Shows;
        // Its file was not looked at since the page was drawn or something in the folder changed.
        public bool Waits = true;
    }
    private sealed class KeptEmbed(NoteEmbed? note, string words, Parsed? looks)
    {
        public readonly NoteEmbed? Note = note;
        public readonly string Words = words;
        public readonly Parsed? Looks = looks;
    }
    // Line is the one that names the note, and Last the last one of its text.
    private sealed class EmbedSlot(string target, Paragraph line, Inline item)
    {
        public readonly string Target = target;
        public readonly Paragraph Line = line;
        public readonly Inline Item = item;
        public KeptEmbed? Shows;
        public Paragraph? Last;
        public bool Waits = true;
    }

    private readonly Dictionary<string, KeptPicture> keptPictures = [];
    private readonly Dictionary<string, KeptEmbed> keptEmbeds = [];
    private (Vault? Owner, string? Path) keptFor;
    private long pictureUse;
    private readonly List<PictureSlot> previewPictures = [];
    private readonly List<EmbedSlot> previewEmbeds = [];
    // The page that is shown, and the one whose pictures are being read.
    private int previewPage, loadingPage = -1;
    private bool pageMoves, nearAsked;

    // Empties the page. What is still being read for it is not put on the next one.
    private void ClearPage()
    {
        ++previewPage;
        pageMoves = false;
        previewPictures.Clear();
        previewEmbeds.Clear();
        Preview.Blocks.Clear();
        PreviewAreas.Children.Clear();
        previewMarks.Clear();
        if (keptFor.Owner != vault) keptPictures.Clear();
        if (keptFor != (vault, current?.Path)) keptEmbeds.Clear();
        keptFor = (vault, current?.Path);
    }

    // The width behind the last bar of `![[picture.png|200]]` or `![name|200x100](picture.png)`. The
    // height follows from the picture.
    private static double? AskedWidth(string raw)
    {
        int end = raw.StartsWith("![[", StringComparison.Ordinal) ? raw.LastIndexOf("]]", StringComparison.Ordinal) : raw.IndexOf("](", StringComparison.Ordinal);
        int bar = end < 0 ? -1 : raw.LastIndexOf('|', end);
        if (bar < 0) return null;
        string[] sides = raw[(bar + 1)..end].Trim().Split('x');
        bool sizes = sides.Length <= 2 && sides.All(side => side.Length is > 0 and <= 4 && side.All(char.IsAsciiDigit));
        return sizes && int.Parse(sides[0]) is > 0 and var width ? width : null;
    }

    private PictureSlot AddPicture(string target, string name, string raw, double inset)
    {
        var slot = new PictureSlot(target.Split('|')[0], name, AskedWidth(raw), inset);
        previewPictures.Add(slot);
        ShowPicture(slot, keptPictures.GetValueOrDefault(slot.File));
        return slot;
    }
    private void ShowPicture(PictureSlot slot, KeptPicture? kept)
    {
        slot.Shows = kept;
        if (kept != null) kept.Used = ++pictureUse;
        if (kept is not { Stamp: not null }) slot.Item.Child = Unshown(slot.Name, lost: kept != null);
        else if (kept.Source is { } source)
        {
            var picture = new Image { Source = source, Stretch = Stretch.Uniform };
            AutomationProperties.SetName(picture, slot.File);
            slot.Item.Child = picture;
            FitPicture(slot);
        }
        else
        {
            // Without a matching Windows codec, or above the inline size limit, the file still opens
            // in the OS viewer.
            var link = new HyperlinkButton { Content = slot.Name, Foreground = Themed("JadeBrush"), Padding = new(2, 0, 2, 0) };
            link.Click += (_, _) => Guard(() => OpenAttachment(slot.File));
            ToolTipService.SetToolTip(link, Tr("Open in default app"));
            slot.Item.Child = link;
        }
    }
    private void FitPicture(PictureSlot slot)
    {
        if (slot is not { Item.Child: Image picture, Shows: { } kept }) return;
        double room = Math.Max(32, PreviewWidth - slot.Inset), most = Math.Min(WidestPicture, room);
        if (kept.Width > 0)
        {
            // A width in the note also makes a small picture larger.
            double scale = slot.Asked is { } asked ? Math.Min(asked, room) / kept.Width
                : Math.Min(1, Math.Min(most / kept.Width, HighestPicture / kept.Height));
            (picture.Width, picture.Height) = (kept.Width * scale, kept.Height * scale);
        }
        else if (slot.Asked is { } asked) picture.Width = Math.Min(asked, room);
        else (picture.MaxWidth, picture.MaxHeight) = (most, HighestPicture);
    }
    private void FitPictures() { foreach (var slot in previewPictures) FitPicture(slot); }

    // How far a piece of the page is from the screen. Null when it is more than the height of one.
    private static double? Away(Inline item, ScrollViewer? view)
    {
        if (view == null) return 0;
        var place = item.ElementStart.GetCharacterRect(LogicalDirection.Forward);
        // A place that nobody knows is better read than left out.
        if (!double.IsFinite(place.Top)) return 0;
        double away = Math.Max(0, Math.Max(view.VerticalOffset - place.Bottom, place.Top - view.VerticalOffset - view.ViewportHeight));
        return away <= view.ViewportHeight ? away : null;
    }
    private static bool Above(Inline item, ScrollViewer? view) => view != null &&
        item.ElementStart.GetCharacterRect(LogicalDirection.Forward).Bottom is var bottom && double.IsFinite(bottom) && bottom <= view.VerticalOffset;

    // The page moved or got another size.
    private void LoadNearSoon()
    {
        if (nearAsked || previewDone != previewState || loadingPage == previewPage ||
            !previewPictures.Any(slot => slot.Waits) && !previewEmbeds.Any(slot => slot.Waits)) return;
        nearAsked = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
        {
            nearAsked = false;
            if (!closed && previewDone == previewState) Guard(() => LoadNear(previewPage));
        });
    }
    // Files came, went or changed. What the page shows of them is looked at again once it is near the
    // screen, and stays as it is where the file is the same.
    private void LookAgain()
    {
        foreach (var slot in previewPictures) slot.Waits = true;
        foreach (var slot in previewEmbeds) slot.Waits = true;
        LoadNearSoon();
    }
    // Reads what is near the screen, one after the other, until all of it is there.
    private async Task LoadNear(int page)
    {
        if (loadingPage == page) return;
        loadingPage = page;
        var owner = vault;
        bool Stale() => closed || page != previewPage || owner != vault;
        try
        {
            while (!Stale())
            {
                Preview.UpdateLayout();
                if (PreviewBox.Visibility != Visibility.Visible) return;
                var view = PageView(true);
                // What grows above the screen would stop the person who scrolls. It waits for the end.
                double? Near(Inline item) => pageMoves && Above(item, view) ? null : Away(item, view);
                EmbedSlot[] notes = [.. previewEmbeds.Where(slot => slot.Waits && Near(slot.Item) != null).Take(8)];
                if (notes.Length > 0) { await LoadEmbeds(owner, notes, Stale); continue; }
                var next = previewPictures.Where(slot => slot.Waits).Select(slot => (Slot: slot, Away: Near(slot.Item)))
                    .Where(found => found.Away != null).OrderBy(found => found.Away).Select(found => found.Slot).FirstOrDefault();
                if (next == null) return;
                await LoadPicture(owner, next, Stale);
            }
        }
        finally { if (loadingPage == page) loadingPage = -1; }
    }
    // What changes above the screen moves the page along, so that the lines on it stay where they are.
    private void Grow(bool above, Action change)
    {
        double before = Preview.ActualHeight;
        change();
        if (!above || holds[1] != null || PageView(true) is not { } view) return;
        Panes.UpdateLayout();
        double more = Preview.ActualHeight - before;
        if (Math.Abs(more) >= 1) view.ChangeView(null, Math.Max(0, view.VerticalOffset + more), null, true);
    }

    private async Task LoadPicture(Vault owner, PictureSlot slot, Func<bool> stale)
    {
        slot.Waits = false;
        // No more dots than the page shows.
        double zoom = Shell.XamlRoot?.RasterizationScale ?? 1;
        int side = slot.Asked == null ? Math.Min(LongestSide, (int)Math.Ceiling(WidestPicture * zoom)) : LongestSide;
        var before = keptPictures.GetValueOrDefault(slot.File);
        var now = await ReadPicture(owner, slot.File, side, before);
        if (closed || owner != vault) return;
        if (keptPictures.GetValueOrDefault(slot.File) != before)
        {
            // An older page was read at the same time. What was known is released or replaced by now.
            if (now != before) (now.Source as IDisposable)?.Dispose();
            slot.Waits = true;
            return;
        }
        now.Used = ++pictureUse;
        keptPictures[slot.File] = now;
        if (!stale() && slot.Shows != now) Grow(Above(slot.Item, PageView(true)), () => ShowPicture(slot, now));
        ForgetFar();
    }
    private static async Task<KeptPicture> ReadPicture(Vault owner, string file, int side, KeptPicture? kept)
    {
        static DateTime Changed(string path)
        {
            try { return File.GetLastWriteTimeUtc(path); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return default; }
        }
        Stamp stamp;
        try
        {
            var found = await owner.Call<AttachmentFile>("attachmentFile", new() { ["path"] = file });
            stamp = new(found.File, found.Size, await Task.Run(() => Changed(found.File)));
        }
        // It is not there.
        catch (IOException) { return kept is { Stamp: null } ? kept : new(null); }
        if (kept is { Again: false } && kept.Stamp == stamp && kept.Side >= side) return kept;
        try
        {
            var result = await owner.Call<JsonElement>("image", new() { ["path"] = file });
            if (result.GetProperty("type").GetString() == "svg")
            {
                // Direct2D draws static SVG only: no script, no external reference.
                using var data = new MemoryStream(result.GetProperty("base64").GetBytesFromBase64(), writable: false);
                using var input = data.AsRandomAccessStream();
                var vector = new SvgImageSource { RasterizePixelWidth = WidestPicture * 2 };
                if (await vector.SetSourceAsync(input) != SvgImageSourceLoadStatus.Success) throw new InvalidDataException();
                return new(stamp, vector) { Bytes = 2_500_000 };
            }
            var (bitmap, factor) = await Task.Run(() => DecodeThumbnail(result, side));
            using (bitmap)
            {
                var raster = new SoftwareBitmapSource();
                await raster.SetBitmapAsync(bitmap);
                return new(stamp, raster)
                {
                    Width = bitmap.PixelWidth / factor, Height = bitmap.PixelHeight / factor,
                    Side = factor < 1 ? side : int.MaxValue, Bytes = 4L * bitmap.PixelWidth * bitmap.PixelHeight
                };
            }
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            return kept is { Source: null } && kept.Stamp == stamp ? kept : new(stamp) { Again = e is IOException };
        }
    }
    private static async Task<(SoftwareBitmap Bitmap, double Factor)> DecodeThumbnail(JsonElement result, int side)
    {
        byte[] bytes = result.GetProperty("base64").GetBytesFromBase64();
        using var stream = new MemoryStream(bytes, writable: false);
        using var random = stream.AsRandomAccessStream();
        // The core matched the leading bytes with the extension. Windows picks the codec.
        var decoder = await BitmapDecoder.CreateAsync(random);
        uint width = decoder.PixelWidth, height = decoder.PixelHeight;
        // The photos of phones have up to 200 million pixels. The JPEG decoder reads a small
        // version of them. Other decoders hold every pixel at once.
        long most = decoder.DecoderInformation.CodecId == BitmapDecoder.JpegDecoderId ? 200_000_000 : 50_000_000;
        if (width == 0 || height == 0 || (long)width * height > most)
            throw new InvalidDataException();
        double factor = Math.Min(1, (double)side / Math.Max(width, height));
        var scale = new BitmapTransform
        {
            ScaledWidth = Math.Max(1, (uint)(width * factor)),
            ScaledHeight = Math.Max(1, (uint)(height * factor))
        };
        return (await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, scale,
            ExifOrientationMode.RespectExifOrientation, ColorManagementMode.DoNotColorManage), factor);
    }

    // Lets the pictures go that were not used for the longest time. On the page their room stays, and
    // they are read again when they come near the screen.
    private void ForgetFar(long most = MostPictureBytes)
    {
        long held = keptPictures.Values.Sum(kept => kept.Bytes);
        if (held <= most) return;
        var view = PageView(true);
        foreach (var (file, kept) in keptPictures.OrderBy(pair => pair.Value.Used).ToArray())
        {
            if (held <= most) return;
            if (kept.Source == null) continue;
            PictureSlot[] slots = [.. previewPictures.Where(slot => slot.Shows == kept)];
            if (slots.Any(slot => Away(slot.Item, view) != null)) continue;
            foreach (var slot in slots)
            {
                if (slot.Item.Child is Image picture)
                {
                    var room = new Border { Width = picture.ActualWidth, Height = picture.ActualHeight };
                    AutomationProperties.SetName(room, slot.File);
                    slot.Item.Child = room;
                }
                (slot.Shows, slot.Waits) = (null, true);
            }
            keptPictures.Remove(file);
            held -= kept.Bytes;
            (kept.Source as IDisposable)?.Dispose();
        }
    }

    // The notes inside this one that are known from the last drawing.
    private void PutKnownEmbeds()
    {
        if (keptEmbeds.Count > 2 * MostEmbeds)
            foreach (string target in keptEmbeds.Keys.Except(previewEmbeds.Select(slot => slot.Target)).ToArray()) keptEmbeds.Remove(target);
        foreach (var slot in previewEmbeds)
            if (keptEmbeds.GetValueOrDefault(slot.Target) is { Looks: not null } kept) PutEmbed(slot, kept);
    }
    private void PutEmbed(EmbedSlot slot, KeptEmbed kept)
    {
        // Notes that stand on the same line follow each other.
        var above = previewEmbeds.TakeWhile(other => other != slot).LastOrDefault(other => other.Line == slot.Line && other.Last != null)?.Last ?? slot.Line;
        var page = WritePage(kept.Words, kept.Looks!, inside: true, slot.Line.Margin.Left + 14);
        int at = Preview.Blocks.IndexOf(above);
        foreach (var paragraph in page) Preview.Blocks.Insert(++at, paragraph);
        (slot.Shows, slot.Last) = (kept, page[^1]);
        previewAreas.Add(new("embed", page[0], page[^1], slot.Line.Margin.Left));
    }
    // The core takes eight at once.
    private async Task LoadEmbeds(Vault owner, EmbedSlot[] slots, Func<bool> stale)
    {
        foreach (var slot in slots) slot.Waits = false;
        if (current is not { } open) return;
        var targets = new JsonArray(slots.Select(slot => slot.Target).Distinct().Select(target => (JsonNode?)target).ToArray());
        var notes = await owner.Call<NoteEmbed[]>("noteEmbeds", new() { ["path"] = open.Path, ["targets"] = targets });
        if (stale()) return;
        bool others = false;
        var ready = new List<(EmbedSlot Slot, KeptEmbed Kept)>();
        foreach (var slot in slots)
        {
            var note = notes.FirstOrDefault(found => found.Target == slot.Target && found.Text.Length > 0);
            if (!keptEmbeds.TryGetValue(slot.Target, out var kept) || kept.Note != note)
            {
                string words = note == null ? "" : note.Text.Trim('\n') + (note.Truncated ? "\n\n…" : "");
                var looks = note == null ? null : await owner.Parse(words, note.Path);
                if (stale()) return;
                keptEmbeds[slot.Target] = kept = new(note, words, looks);
            }
            if (slot.Shows == kept) continue;
            if (slot.Shows != null) others = true;
            else if (kept.Looks != null) ready.Add((slot, kept));
        }
        if (others)
        {
            // The page is drawn as a whole with what they say now.
            previewState = default;
            Schedule(syntax, 1);
            return;
        }
        if (ready.Count == 0) return;
        var view = PageView(true);
        foreach (var part in ready.ToLookup(found => Above(found.Slot.Item, view)).OrderByDescending(part => part.Key))
            Grow(part.Key, () => { foreach (var (slot, kept) in part) PutEmbed(slot, kept); });
        FitPreview();
        await DrawFormulas(stale);
        if (stale()) return;
        Preview.UpdateLayout();
        DrawAreas();
        Guard(CheckLinks);
    }
}
