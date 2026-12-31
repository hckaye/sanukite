using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Graphics.Imaging;
using Windows.Media.Capture;
using Windows.Media.Capture.Frames;
using Windows.Media.MediaProperties;

namespace Sanukite.Desktop;

/// <summary>
/// The part of the Sanukite Server form that reads the QR code of an invitation with a camera.
/// A picture stays in this process: it is shown, searched for a code and dropped. A computer
/// without a camera shows nothing of this part.
/// </summary>
internal sealed class InviteScanner
{
    [DllImport("sanukite.dll", CallingConvention = CallingConvention.Cdecl, ExactSpelling = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.AssemblyDirectory)]
    private static extern IntPtr sanukite_read_code(byte[] pixels, nuint length, nuint start, nuint stride, nuint width, nuint height);

    [DllImport("sanukite.dll", CallingConvention = CallingConvention.Cdecl, ExactSpelling = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.AssemblyDirectory)]
    private static extern void sanukite_free(IntPtr result);

    private static string Scan => Tr("Scan invitation QR code");
    private static string Prompt => Tr("Scan the invitation QR code.");
    private readonly DispatcherQueue queue;
    private readonly Action<string> found;
    private readonly Button start = new() { Content = Scan };
    private readonly Button next = new() { Content = Tr("Switch camera"), Visibility = Visibility.Collapsed };
    private readonly SoftwareBitmapSource shown = new();
    // The picture is turned over like a mirror, so that a hand moves the way it is seen.
    private readonly Image view = new()
    {
        Height = 200, Stretch = Stretch.Uniform, Visibility = Visibility.Collapsed,
        RenderTransformOrigin = new(0.5, 0.5), RenderTransform = new ScaleTransform { ScaleX = -1 }
    };
    private readonly TextBlock status = new()
    {
        TextWrapping = TextWrapping.Wrap, Margin = new(3, 4, 3, 4), Visibility = Visibility.Collapsed
    };
    private readonly List<(MediaFrameSourceGroup Group, MediaFrameSourceInfo Info)> cameras = [];
    private int chosen;
    private MediaCapture? capture;
    private MediaFrameReader? reader;
    private byte[] pixels = [];
    // 1 while a picture is searched and shown. Pictures that arrive meanwhile are dropped.
    private int busy;
    // Changes whenever a camera is started or stopped. A picture of an earlier turn is dropped.
    private int turn;

    // Takes no room in the form until a camera is found.
    public StackPanel Area { get; } = new() { Spacing = 8, Visibility = Visibility.Collapsed };
    internal int Cameras => cameras.Count;
    internal bool Offered => Area.Visibility == Visibility.Visible;
    internal string Status => status.Text;
    // Why the cameras could not be listed, or null when the list was made.
    internal string? Unlisted { get; private set; }

    public InviteScanner(DispatcherQueue queue, Action<string> found)
    {
        (this.queue, this.found) = (queue, found);
        view.Source = shown;
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        buttons.Children.Add(start);
        buttons.Children.Add(next);
        Area.Children.Add(buttons);
        Area.Children.Add(view);
        Area.Children.Add(status);
        start.Click += async (_, _) => { if (reader == null && capture == null) await Start(); else await Stop(); };
        next.Click += async (_, _) =>
        {
            var stopped = Stop();
            int mine = turn;
            await stopped;
            // The form was closed or the button pressed again while the camera was let go. Opening
            // the next camera now would leave it on with nobody to stop it.
            if (mine != turn) return;
            chosen = (chosen + 1) % cameras.Count;
            await Start();
        };
    }

    /// <summary>Looks for cameras that give pictures in colour, and offers the button if there is one.</summary>
    public async Task Prepare()
    {
        try
        {
            foreach (var group in await MediaFrameSourceGroup.FindAllAsync())
            {
                var info = group.SourceInfos.FirstOrDefault(x => x.SourceKind == MediaFrameSourceKind.Color &&
                    x.MediaStreamType is MediaStreamType.VideoPreview or MediaStreamType.VideoRecord);
                if (info != null) cameras.Add((group, info));
            }
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            cameras.Clear();
            Unlisted = e.Message;
        }
        Area.Visibility = cameras.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private async Task Start()
    {
        int mine = ++turn;
        start.Content = Tr("Stop scanning");
        next.Visibility = cameras.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
        view.Visibility = status.Visibility = Visibility.Visible;
        var (group, info) = cameras[chosen];
        status.Text = cameras.Count > 1 ? $"{group.DisplayName}  ·  {Prompt}" : Prompt;
        try
        {
            var media = new MediaCapture();
            capture = media;
            await media.InitializeAsync(new MediaCaptureInitializationSettings
            {
                SourceGroup = group,
                SharingMode = MediaCaptureSharingMode.ExclusiveControl,
                MemoryPreference = MediaCaptureMemoryPreference.Cpu,
                StreamingCaptureMode = StreamingCaptureMode.Video
            });
            if (mine != turn) return;
            var source = media.FrameSources[info.Id];
            // The narrowest picture of 1280 points or more, or else the widest that there is.
            var formats = source.SupportedFormats.OrderBy(x => x.VideoFormat.Width).ToArray();
            var format = formats.FirstOrDefault(x => x.VideoFormat.Width >= 1280) ?? formats.LastOrDefault();
            if (format != null) await source.SetFormatAsync(format);
            if (mine != turn) return;
            MediaFrameReader frames;
            try { frames = await media.CreateFrameReaderAsync(source, MediaEncodingSubtypes.Bgra8); }
            catch (Exception e) when (e is not OutOfMemoryException && mine == turn)
            {
                // A source may refuse a layout that is not its own. Its pictures are converted in Feed.
                frames = await media.CreateFrameReaderAsync(source);
            }
            if (mine != turn) { frames.Dispose(); return; }
            reader = frames;
            frames.FrameArrived += Arrived;
            var started = await frames.StartAsync();
            if (started != MediaFrameReaderStartStatus.Success) throw new IOException(started.ToString());
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            if (mine != turn) return;
            await Stop();
            status.Text = Tr("Camera unavailable. {0}", e.Message);
            status.Visibility = Visibility.Visible;
        }
    }

    /// <summary>Lets go of the camera and puts the picture away.</summary>
    public async Task Stop()
    {
        ++turn;
        start.Content = Scan;
        next.Visibility = view.Visibility = status.Visibility = Visibility.Collapsed;
        var (frames, media) = (reader, capture);
        (reader, capture) = (null, null);
        if (frames != null)
        {
            frames.FrameArrived -= Arrived;
            try { await frames.StopAsync(); }
            catch (Exception e) when (e is not OutOfMemoryException) { }
            frames.Dispose();
        }
        media?.Dispose();
    }

    // The reader raises this on a thread of its own.
    private void Arrived(MediaFrameReader sender, MediaFrameArrivedEventArgs args)
    {
        using var frame = sender.TryAcquireLatestFrame();
        using var picture = frame?.VideoMediaFrame?.SoftwareBitmap;
        if (picture != null) _ = Feed(picture);
    }

    /// <summary>
    /// Searches one picture for a code and shows it. The task ends once the window has taken
    /// the result, and fails with what went wrong.
    /// </summary>
    internal Task Feed(SoftwareBitmap picture)
    {
        if (Interlocked.Exchange(ref busy, 1) == 1) return Task.CompletedTask;
        int mine = Volatile.Read(ref turn);
        SoftwareBitmap? copy = null;
        string? text = null;
        Exception? failure = null;
        try
        {
            // The picture of the reader is gone once this call returns. The copy has the layout
            // that both the search and the window take.
            copy = SoftwareBitmap.Convert(picture, BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied);
            text = Read(copy);
        }
        catch (Exception e) when (e is not OutOfMemoryException) { failure = e; }
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        void End()
        {
            copy?.Dispose();
            Volatile.Write(ref busy, 0);
            done.TrySetResult();
        }
        if (!queue.TryEnqueue(async () =>
        {
            try
            {
                if (mine != turn) return;
                if (failure != null) throw failure;
                await shown.SetBitmapAsync(copy);
                if (mine != turn || text == null) return;
                text = text.Trim();
                if (text.StartsWith("sanukite://pair#", StringComparison.Ordinal))
                {
                    await Stop();
                    found(text);
                }
                else status.Text = Tr("Not a Sanukite Server invitation.");
            }
            catch (Exception e) when (e is not OutOfMemoryException)
            {
                if (mine == turn) status.Text = Tr("Cannot read the camera image. {0}", e.Message);
                done.TrySetException(e);
            }
            finally { End(); }
        })) End();
        return done.Task;
    }

    // The text of the first QR code in a picture of four bytes a point, or null.
    private string? Read(SoftwareBitmap picture)
    {
        BitmapPlaneDescription plane;
        using (var locked = picture.LockBuffer(BitmapBufferAccessMode.Read))
        {
            plane = locked.GetPlaneDescription(0);
            var data = Windows.Storage.Streams.Buffer.CreateCopyFromMemoryBuffer(locked);
            // The copy comes with a length of zero, and the bytes of the picture fill its capacity.
            data.Length = data.Capacity;
            if (pixels.Length != (int)data.Length) pixels = new byte[data.Length];
            data.CopyTo(pixels);
        }
        if (plane.StartIndex < 0 || plane.Stride < 0 || plane.Width < 0 || plane.Height < 0) return null;
        IntPtr text = sanukite_read_code(pixels, (nuint)pixels.Length, (nuint)plane.StartIndex, (nuint)plane.Stride,
            (nuint)plane.Width, (nuint)plane.Height);
        if (text == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(text); }
        finally { sanukite_free(text); }
    }
}
