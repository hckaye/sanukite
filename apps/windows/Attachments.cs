using System.Runtime.InteropServices;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics.Imaging;
using Windows.Storage.Pickers;
using Windows.Storage.Streams;
using WinRT.Interop;

namespace Sanukite.Desktop;

// The Markdown of a copied page, or null where its plain text says as much.
internal record Pasted(string? Text);

// Files and pictures that become attachments of the note: chosen, dropped or pasted. Text that is pasted.
public sealed partial class Workspace
{
    private const long LargestAttachment = 50L * 1024 * 1024;
    // Place is the path of a file on a disk. A picture of the clipboard brings its bytes. One that
    // could not be read says why, and the others go on.
    private sealed record Incoming(string Name, string? Place, byte[]? Bytes = null, string? Problem = null);

    private void Attach(object? sender = null, RoutedEventArgs? e = null) => Guard(async () =>
    {
        if (!CanEdit) return;
        FocusEditor();
        await AttachAll(async () =>
        {
            var picker = new FileOpenPicker();
            InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
            foreach (var ext in await vault.Call<string[]>("attachmentTypes"))
                picker.FileTypeFilter.Add("." + ext);
            var found = new List<Incoming>();
            foreach (var file in await picker.PickMultipleFilesAsync()) found.Add(new(file.Name, file.Path));
            return found;
        });
    });

    private static bool Brings(DataPackageView data) => data.Contains(StandardDataFormats.StorageItems) ||
        data.Contains(StandardDataFormats.Bitmap) && !data.Contains(StandardDataFormats.Text);

    // Files first. A picture only where no text comes with it, as from a table or a page.
    private static async Task<List<Incoming>> ReadIncoming(DataPackageView data)
    {
        var found = new List<Incoming>();
        if (data.Contains(StandardDataFormats.StorageItems))
        {
            foreach (var item in await data.GetStorageItemsAsync())
            {
                if (item.Path.Length > 0) { found.Add(new(item.Name, item.Path)); continue; }
                // A program can hand over a file that is on no disk, such as one of an archive or of a mail.
                if (item is not IRandomAccessStreamReference reference) continue;
                try
                {
                    using var stream = await reference.OpenReadAsync();
                    if (stream.Size > LargestAttachment) throw new IOException(Tr("Attachments cannot exceed 50 MiB."));
                    using var input = stream.AsStreamForRead();
                    using var bytes = new MemoryStream();
                    await input.CopyToAsync(bytes);
                    found.Add(new(item.Name, null, bytes.ToArray()));
                }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException or COMException)
                {
                    found.Add(new(item.Name, null, Problem: error.Message));
                }
            }
        }
        else if (data.Contains(StandardDataFormats.Bitmap))
        {
            using var stream = await (await data.GetBitmapAsync()).OpenReadAsync();
            found.Add(new(Tr("Picture {0}.png", DateTime.Now.ToString("yyyy-MM-dd HHmmss",
                System.Globalization.CultureInfo.InvariantCulture)), null, await ToPng(stream)));
        }
        return found;
    }

    private static async Task<byte[]> ToPng(IRandomAccessStream input)
    {
        var decoder = await BitmapDecoder.CreateAsync(input);
        if ((long)decoder.PixelWidth * decoder.PixelHeight > 100_000_000) throw new IOException(Tr("The picture is too large."));
        using var bitmap = await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied);
        using var target = new MemoryStream();
        using var output = target.AsRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, output);
        encoder.SetSoftwareBitmap(bitmap);
        await encoder.FlushAsync();
        return target.ToArray();
    }

    // Where the links to files will stand that are still being copied: the caret or the selection of
    // the moment when they came. It goes along with what is written meanwhile.
    private sealed class Landing(Vault owner, string note, bool unnamed, string folder, string text, int start, int end)
    {
        private string text = text;
        private readonly string taken = text[start..end];
        public readonly Vault Owner = owner;
        public string Note = note;
        // A new note that has no file yet.
        public bool Unnamed = unnamed;
        // Where the files go.
        public string Folder = folder;
        public int Start = start, End = end;
        // What will stand there, once the files are copied.
        public string? Links;
        // They could not be written. They wait until their note is opened.
        public bool Stuck;
        public string Filled()
        {
            var placed = WithLinks(text, Start, End, Links!);
            return placed.Before + placed.After;
        }

        public void Follow(string now)
        {
            if (ReferenceEquals(text, now)) return;
            var parts = TextChange.Parts(text, now);
            text = now;
            Start = Math.Clamp(TextChange.Moved(parts, Start, first: true), 0, now.Length);
            End = Math.Clamp(TextChange.Moved(parts, End, first: true), Start, now.Length);
            // Words that were chosen and then changed are not replaced any more.
            if (!now.AsSpan(Start, End - Start).SequenceEqual(taken)) End = Start;
        }
    }
    private readonly List<Landing> landings = [];
    // How many are being written into the files of notes.
    private int writingLinks;
    private bool Copying => writingLinks > 0 || landings.Any(place => !place.Stuck);
    // A vault that was left and opened again is the same.
    private bool OfVault(Landing place) => place.Owner.Root == vault.Root;
    private bool Lands(Landing place) => OfVault(place) && place.Note == current?.Path;
    private void FollowLandings()
    {
        string? now = null;
        foreach (var place in landings) if (Lands(place)) place.Follow(now ??= Source());
    }
    // Writes the links of the files that are copied, into the open note or into the file of one that was left.
    private async Task LandLinks()
    {
        while (!closed && landings.FirstOrDefault(place => place.Links != null && (!place.Stuck || Lands(place))) is { } place)
        {
            bool open = Lands(place);
            // One file at a time: two lots of files can begin the same new note.
            if (!ready || navigating || !open && writingLinks > 0 || open && (composing || dialogOpen || Editor.IsReadOnly)) { await Task.Delay(50); continue; }
            landings.Remove(place);
            if (!open) { await WriteLinks(place); continue; }
            place.Follow(Snapshot());
            PutLinks(place.Links!, place.Start, place.End);
        }
    }
    private async Task WriteLinks(Landing place)
    {
        ++writingLinks;
        try
        {
            // A new note that was left without words begins with its files.
            if (place.Unnamed)
            {
                var (provisional, filled) = (place.Note, place.Filled());
                var saved = await place.Owner.SaveNew(new(provisional, filled, ""));
                // Other files that were on their way to it follow it to its name.
                foreach (var other in landings.Where(other => other.Unnamed && other.Note == provisional && other.Owner.Root == place.Owner.Root))
                {
                    other.Follow(filled);
                    (other.Note, other.Unnamed) = (saved.Path, saved.Version.Length == 0);
                }
            }
            else
            {
                var note = await place.Owner.Read(place.Note);
                place.Follow(note.Text);
                await SaveOrJoin(place.Owner, note, note with { Text = place.Filled() });
            }
            if (closed || !OfVault(place)) return;
            // It can have been opened meanwhile.
            ScheduleCheck();
            ScheduleSync();
            Guard(Refresh);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            place.Stuck = true;
            landings.Add(place);
            Message($"{NoteTitle(place.Note)}: {error.Message}", InfoBarSeverity.Error);
        }
        finally { --writingLinks; }
    }

    private Task AttachAll(List<Incoming> sources) => AttachAll(() => Task.FromResult(sources));
    // Copies each into the folder for attachments and shows it where the caret was.
    private async Task AttachAll(Func<Task<List<Incoming>>> find)
    {
        if (!CanEdit) return;
        var (text, chosen) = (Snapshot(), Editor.TextDocument.Selection);
        int start = Math.Min(chosen.StartPosition, text.Length);
        var place = new Landing(vault, current!.Path, current.Version.Length == 0, session.AttachmentFolder, text, start, Math.Clamp(chosen.EndPosition, start, text.Length));
        landings.Add(place);
        try { await CopyAll(await find(), place); }
        finally { if (place.Links == null) landings.Remove(place); }
        await LandLinks();
    }
    private async Task CopyAll(List<Incoming> sources, Landing place)
    {
        if (sources.Count == 0) return;
        var owner = place.Owner;
        var types = await owner.Call<string[]>("attachmentTypes");
        var links = new List<string>();
        var problems = new List<string>();
        foreach (var source in sources)
        {
            if (OfVault(place)) State.Text = Tr("Attaching {0}…", source.Name);
            try { links.Add(await AttachOne(owner, source, types, place)); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { problems.Add($"{source.Name}: {error.Message}"); }
        }
        if (closed) return;
        if (OfVault(place)) State.Text = blockedReason != null ? Tr("Cannot save") : dirty ? Tr("Editing") : syncLabel;
        if (links.Count > 0) place.Links = string.Join("\n", links);
        // Nothing is left to do about them, so this goes by itself. A long list would hide the page.
        if (problems.Count > 0) Message(string.Join("\n", problems.Count > 4 ? [.. problems.Take(3), "…"] : problems));
        if (links.Count > 0 && OfVault(place)) Guard(Refresh);
    }

    private async Task<string> AttachOne(Vault owner, Incoming source, string[] types, Landing landing)
    {
        if (source.Problem is { } problem) throw new IOException(problem);
        if (source.Place is { } place)
        {
            // A file of the vault is only linked.
            string inside = Path.GetRelativePath(owner.Root, place).Replace('\\', '/');
            bool outside = Path.IsPathRooted(inside) || inside == ".." || inside.StartsWith("../", StringComparison.Ordinal);
            if (await Task.Run(() => Directory.Exists(place))) throw new IOException(Tr("Folders cannot be attached."));
            if (!outside) return IsSource(inside) ? $"[[{inside}]]" : LinkFor(new Row(inside, ""));
        }
        string type = TargetType(source.Name);
        if (type == "md") throw new IOException(Tr("Copy a note into the folder of the vault to open it here."));
        if (!types.Contains(type)) throw new IOException(Tr("This file type can’t be attached."));
        string body = await Task.Run(() =>
        {
            if ((source.Bytes?.LongLength ?? new FileInfo(source.Place!).Length) > LargestAttachment)
                throw new IOException(Tr("Attachments cannot exceed 50 MiB."));
            return Convert.ToBase64String(source.Bytes ?? File.ReadAllBytes(source.Place!));
        });
        // Another file of the same name gets a number, and the same file is used again.
        var saved = await owner.Call<Attached>("attach", new()
            { ["path"] = JoinPath(landing.Folder, source.Name), ["base64"] = body, ["number"] = true });
        return $"![[{saved.Path}]]";
    }

    // The text of the clipboard, or the Markdown of a page that it holds. Never embedded OLE or RTF.
    private async Task PasteContent(bool plain = false)
    {
        var content = Clipboard.GetContent();
        if (!plain && Brings(content))
        {
            await AttachAll(() => ReadIncoming(content));
            return;
        }
        string? html = plain || !prefs.PasteMarkdown || !CanEdit || !content.Contains(StandardDataFormats.Html) ? null : await HtmlOf(content);
        await PasteText(content.Contains(StandardDataFormats.Text) ? await content.GetTextAsync() : "", html);
    }
    private async Task PasteText(string text, string? html)
    {
        bool Open() => !(closed || composing || navigating || !ready || sheetVisible || Editor.IsReadOnly);
        if (!Open()) return;
        text = LineBreaks(text.ReplaceLineEndings("\n"));
        if (html != null && PageFits(text))
        {
            var (owner, note) = (vault, current);
            string? markdown = null;
            // Without an answer the plain text is still there.
            try { markdown = (await owner.Call<Pasted>("pasteMarkdown", new() { ["html"] = html })).Text; }
            catch (IOException) { }
            if (!Open() || owner != vault || note != null && current?.Path != Settled(note.Path)) return;
            // Someone can have gone on writing, and the caret can stand in code by now.
            if (markdown != null && PageFits(text)) text = markdown;
        }
        if (text.Length == 0) return;
        var selection = Editor.TextDocument.Selection;
        selection.SetText(TextSetOptions.None, text);
        selection.StartPosition = selection.EndPosition;
        Keep(false, new(0, Aim.Caret));
    }
    private const int LargestPage = 8 * 1024 * 1024;
    // What a program promised it may not hand over.
    private static async Task<string?> HtmlOf(DataPackageView content)
    {
        try { return await content.GetHtmlFormatAsync() is { Length: <= LargestPage } html && System.Text.Encoding.UTF8.GetByteCount(html) <= LargestPage ? html : null; }
        catch (Exception error) when (error is COMException or IOException or UnauthorizedAccessException) { return null; }
    }
    // Whether Markdown can take the place of the selection. An address over chosen words of a line stays
    // an address.
    private bool PageFits(string plain)
    {
        var (note, selection) = (Snapshot(), Editor.TextDocument.Selection);
        int start = Math.Min(selection.StartPosition, note.Length), end = Math.Clamp(selection.EndPosition, start, note.Length);
        if (start < end && !note.AsSpan(start, end - start).Contains('\n') && IsAddress(plain.Trim())) return false;
        return TakesMarkdown(note, start) && TakesMarkdown(note, end);
    }
    private static bool IsAddress(string text) => text.Length > 0 && !text.Any(char.IsWhiteSpace) &&
        Uri.TryCreate(text, UriKind.Absolute, out var url) && url.Scheme is "http" or "https";
    // Not in code, not in the properties at the top and not in a cell of a table.
    private bool TakesMarkdown(string text, int at)
    {
        int body = TextChange.BodyStart(text);
        if (at < body || at == body && at > 0 && text[at - 1] != '\n' || OnRow(text, at)) return false;
        if (parsedAt == serial && parsed != null)
            return !parsed.Layout.Any(span => span.Kind == "block" ? span.Start <= at && at <= span.End : span.Kind == "code" && span.Start < at && at < span.End);
        return !CodeAt(text, at) && !(at > 0 && text[at - 1] != '\n' && CodeAt(text, at - 1));
    }
    private void PastePlain()
    {
        if (!CanEdit) return;
        if (prefs.Mode == "read") ToggleReading();
        Guard(() => PasteContent(plain: true));
    }

    private void DropFiles(DragEventArgs e)
    {
        e.AcceptedOperation = DataPackageOperation.Copy;
        int at = TakeMark(e);
        var data = e.DataView;
        var deferral = e.GetDeferral();
        Guard(async () =>
        {
            try
            {
                Editor.TextDocument.Selection.SetRange(at, at);
                FocusEditor();
                await AttachAll(() => ReadIncoming(data));
            }
            finally { deferral.Complete(); }
        });
    }
}
