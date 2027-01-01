using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml.Controls;
using Windows.Graphics.Imaging;
using Windows.Storage.Pickers;
using WinRT.Interop;

namespace Sanukite.Desktop;

internal record PdfFile(byte[] Pdf, string Name, int Pages, string[] Missing, string Unknown);

// The core writes the PDF. This file asks for the place and reads pictures that only Windows can read.
public sealed partial class Workspace
{
    // Without a path it is the open note, with its unsaved text.
    private async Task ExportPdf(string? path = null)
    {
        if (current == null && path == null) return;
        var owner = vault;
        string note = path ?? current!.Path;
        string words = Tr("Exporting…");
        Message(words, stays: true);
        PdfFile made;
        try { made = await MakePdf(owner, note, note == current?.Path ? Source() : null); }
        finally { if (!closed) CloseNotice(words); }
        if (closed) return;
        var picker = new FileSavePicker { SuggestedFileName = Path.GetFileNameWithoutExtension(made.Name) };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(window));
        picker.FileTypeChoices.Add("PDF", new List<string> { ".pdf" });
        if (await picker.PickSaveFileAsync() is not { } file) return;
        await Task.Run(() => File.WriteAllBytes(file.Path, made.Pdf));
        if (made.Missing.Length > 0)
            Message(Tr("Not in the PDF: {0}", string.Join(", ", made.Missing)), InfoBarSeverity.Warning);
        else if (made.Unknown.Length > 0) Message(Tr("No font on this device has some of the characters."), InfoBarSeverity.Warning);
        else Message(Tr("Exported to {0}", file.Path), InfoBarSeverity.Success);
    }

    private async Task<PdfFile> MakePdf(Vault owner, string path, string? text)
    {
        JsonObject Request(JsonArray? pictures)
        {
            var request = new JsonObject { ["path"] = path, ["font"] = prefs.Font, ["codeFont"] = prefs.CodeFont };
            if (text != null) request["text"] = text;
            if (RegionInfo.CurrentRegion.TwoLetterISORegionName is "US" or "CA" or "MX") request["paper"] = "letter";
            if (pictures != null) request["pictures"] = pictures;
            return request;
        }
        var made = await owner.Call<PdfFile>("exportPdf", Request(null));
        var pictures = new JsonArray();
        foreach (var target in made.Missing)
        {
            try
            {
                var data = await owner.Call<JsonElement>("image", new() { ["path"] = target });
                var png = await Task.Run(() => PagePicture(data.GetProperty("base64").GetBytesFromBase64()));
                pictures.Add((JsonNode)new JsonObject { ["target"] = target, ["base64"] = Convert.ToBase64String(png) });
            }
            catch (Exception e) when (e is not OutOfMemoryException) { } // Its name stands in the PDF, and the message names it.
        }
        return pictures.Count == 0 ? made : await owner.Call<PdfFile>("exportPdf", Request(pictures));
    }

    private static async Task<byte[]> PagePicture(byte[] bytes)
    {
        using var stream = new MemoryStream(bytes, writable: false);
        using var input = stream.AsRandomAccessStream();
        var decoder = await BitmapDecoder.CreateAsync(input);
        uint width = decoder.PixelWidth, height = decoder.PixelHeight;
        if (width == 0 || height == 0 || (long)width * height > 60_000_000) throw new InvalidDataException();
        double factor = Math.Min(1, 2400d / Math.Max(width, height));
        var scale = new BitmapTransform
        {
            ScaledWidth = Math.Max(1, (uint)(width * factor)), ScaledHeight = Math.Max(1, (uint)(height * factor)),
            InterpolationMode = BitmapInterpolationMode.Fant
        };
        using var bitmap = await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, scale,
            ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb);
        using var target = new MemoryStream();
        using var output = target.AsRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, output);
        encoder.SetSoftwareBitmap(bitmap);
        await encoder.FlushAsync();
        return target.ToArray();
    }
}
