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

// Files and pictures that become attachments of the note: chosen, dropped or pasted.
public sealed partial class Workspace
{
    private const long LargestAttachment = 50L * 1024 * 1024;
    // Place is the path of a file on a disk. A picture of the clipboard brings its bytes.
    private sealed record Incoming(string Name, string? Place, byte[]? Bytes = null);

    private void Attach(object? sender = null, RoutedEventArgs? e = null) => Guard(async () =>
    {
        if (!CanEdit) return;
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
        foreach (var ext in await vault.Call<string[]>("attachmentTypes"))
            picker.FileTypeFilter.Add("." + ext);
        var found = new List<Incoming>();
        foreach (var file in await picker.PickMultipleFilesAsync()) found.Add(new(file.Name, file.Path));
        await AttachAll(found);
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
                using var stream = await reference.OpenReadAsync();
                if (stream.Size > LargestAttachment) throw new IOException(Tr("Attachments cannot exceed 50 MiB."));
                using var input = stream.AsStreamForRead();
                using var bytes = new MemoryStream();
                await input.CopyToAsync(bytes);
                found.Add(new(item.Name, null, bytes.ToArray()));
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

    // Copies each into the folder for attachments and shows it at the caret.
    private async Task AttachAll(IReadOnlyList<Incoming> sources)
    {
        if (!CanEdit || sources.Count == 0) return;
        var owner = vault;
        string note = current!.Path;
        var types = await owner.Call<string[]>("attachmentTypes");
        var links = new List<string>();
        string? problem = null;
        foreach (var source in sources)
        {
            State.Text = Tr("Attaching {0}…", source.Name);
            try { links.Add(await AttachOne(owner, source, types)); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { problem = $"{source.Name}: {error.Message}"; }
        }
        // The text of an input method is finished first.
        while (composing && !closed) await Task.Delay(50);
        if (closed || owner != vault) return;
        State.Text = blockedReason != null ? Tr("Cannot save") : dirty ? Tr("Editing") : syncLabel;
        if (links.Count > 0 && current?.Path == Settled(note)) Insert(string.Join("\n", links));
        if (problem != null) Message(problem, InfoBarSeverity.Error);
        if (links.Count > 0) Guard(Refresh);
    }

    private async Task<string> AttachOne(Vault owner, Incoming source, string[] types)
    {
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
        if (!types.Contains(type)) throw new IOException(Tr("This type of file cannot be attached."));
        string body = await Task.Run(() =>
        {
            if ((source.Bytes?.LongLength ?? new FileInfo(source.Place!).Length) > LargestAttachment)
                throw new IOException(Tr("Attachments cannot exceed 50 MiB."));
            return Convert.ToBase64String(source.Bytes ?? File.ReadAllBytes(source.Place!));
        });
        // Another file of the same name gets a number, and the same file is used again.
        var saved = await owner.Call<Attached>("attach", new()
            { ["path"] = JoinPath(session.AttachmentFolder, source.Name), ["base64"] = body, ["number"] = true });
        return $"![[{saved.Path}]]";
    }

    // Only the text of the clipboard, never embedded OLE or RTF.
    private async Task PasteContent()
    {
        var content = Clipboard.GetContent();
        if (Brings(content))
        {
            if (CanEdit) await AttachAll(await ReadIncoming(content));
            return;
        }
        if (!content.Contains(StandardDataFormats.Text)) return;
        string text = await content.GetTextAsync();
        if (closed || composing || navigating || !ready || Editor.IsReadOnly) return;
        var selection = Editor.TextDocument.Selection;
        selection.SetText(TextSetOptions.None, text);
        selection.StartPosition = selection.EndPosition;
        selection.ScrollIntoView(PointOptions.None);
    }

    private void DropFiles(DragEventArgs e)
    {
        e.AcceptedOperation = DataPackageOperation.Copy;
        int at = CharacterAt(e.GetPosition(Editor));
        var data = e.DataView;
        var deferral = e.GetDeferral();
        Guard(async () =>
        {
            try
            {
                Editor.TextDocument.Selection.SetRange(at, at);
                await AttachAll(await ReadIncoming(data));
            }
            finally { deferral.Complete(); }
        });
    }
}
