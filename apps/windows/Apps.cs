using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.Web.WebView2.Core;
using Windows.System;

namespace Sanukite.Desktop;

internal record AppFile(string Path, string Type, long Size);
internal record AppInfo(string Session, string Entry, string Start, string Identity, AppFile[] Files,
    string[] Missing, string[] Blocked, bool Scripts, bool Granted, bool CanGrant, string Shim);
internal record AppAsset(string Type, string Base64, string Policy, string Features);
internal record AppState(bool Current, bool Granted);
internal record AppNote(string Id, string Name);

// HTML apps kept in the Vault and their source files. The core decides what a page may load,
// whether its scripts may run and which notes it sees. This side shows the page in a web view
// that answers from that snapshot only, and keeps every permission on native controls.
public sealed partial class Workspace
{
    private static readonly string[] SourceTypes = ["html", "htm", "css", "js", "mjs", "json"];
    private static string FileType(string path)
    {
        string name = path[(path.LastIndexOf('/') + 1)..];
        int dot = name.LastIndexOf('.');
        return dot < 0 ? "" : name[(dot + 1)..].ToLowerInvariant();
    }
    internal static bool IsSource(string path) => SourceTypes.Contains(FileType(path));
    private static bool IsEntry(string path) => FileType(path) is "html" or "htm";

    // One page or source file is live at a time. It stays loaded while a note tab is in front
    // and ends with its tab, with the next page, or when the Vault changes.
    private sealed class Sheet(Vault owner, string path, Note file)
    {
        public Vault Owner { get; } = owner;
        // How often the person closed the list that the page asked for, one after the other.
        public int Refused { get; set; }
        public string Path { get; } = path;
        public bool Html { get; } = IsEntry(path);
        public Note File = file;                    // the file in the source editor
        public string[] Files = [path];             // source files of the app, as Vault paths
        public string Raw = "";                     // the editor's own copy of File.Text
        public bool Loaded, Dirty, Stale, Starting, Running, Quiet, Leaky, Saving;
        public bool ShowSource = !IsEntry(path);
        public string? Failure;
        public AppInfo? App;
        public WebView2? View;
        public string Host = "";
        public int Ticket;
        public TaskCompletionSource<bool> Shown = new();
        public readonly HashSet<string> Waiting = [];   // proposals whose outcome the page has not heard
        public readonly List<string> Outbox = [];
    }
    private Sheet? sheet;
    private bool sheetVisible, sourceReady, sourceComposing;
    private string[] sources = [];

    // A page can only load what the request handler answers from the snapshot. The browser
    // process also gets no name resolution, and every connection it still tries goes to a proxy
    // address where nothing listens: port 9 (discard) refuses connections on a normal installation.
    // A request the content policy and the handler never saw (a prefetch, a browser service)
    // therefore stays on this device. The smoke test points the proxy at a listener of its own.
    internal static int DeadPort = 9;
    private static string BrowserArguments =>
        $"--host-resolver-rules=\"MAP * ~NOTFOUND\" --proxy-server=\"http://127.0.0.1:{DeadPort}\" --proxy-bypass-list=\"<-loopback>\" " +
        "--disable-background-networking --disable-component-update --no-pings";
    internal static string WebData = Path.Combine(Preferences.Home, "WebView");
    private static Task<CoreWebView2Environment>? webEnvironment;
    private static Task<bool>? isolation;
    private static async Task<CoreWebView2Environment> WebEnvironment()
    {
        var pending = webEnvironment ??= Create();
        try { return await pending; }
        catch
        {
            if (webEnvironment == pending) webEnvironment = null;
            throw;
        }
        static async Task<CoreWebView2Environment> Create()
        {
            Directory.CreateDirectory(WebData);
            LimitWebRtc();
            var options = new CoreWebView2EnvironmentOptions
            {
                AdditionalBrowserArguments = BrowserArguments,
                IsCustomCrashReportingEnabled = true,
                AreBrowserExtensionsEnabled = false
            };
            return await CoreWebView2Environment.CreateWithOptionsAsync("", WebData, options);
        }
    }

    // WebRTC opens UDP sockets of its own, past the content policy, the request handler and the
    // proxy setting. The runtime takes this limit from the profile preferences only (the
    // command-line switch of the same name has no effect on it): WebRTC may then use nothing
    // but the proxy, and the proxy leads nowhere. Isolated() checks the result before a script runs.
    private static void LimitWebRtc()
    {
        string file = Path.Combine(WebData, "EBWebView", "Default", "Preferences");
        JsonObject prefs = [];
        try
        {
            if (File.Exists(file) && JsonNode.Parse(File.ReadAllText(file)) is JsonObject found) prefs = found;
        }
        catch (Exception e) when (e is IOException or JsonException) { }
        if (prefs["webrtc"] is not JsonObject rtc) prefs["webrtc"] = rtc = [];
        if (rtc["ip_handling_policy"] is JsonValue value && value.TryGetValue<string>(out var policy) &&
            policy == "disable_non_proxied_udp") return;
        rtc["ip_handling_policy"] = "disable_non_proxied_udp";
        Directory.CreateDirectory(Path.GetDirectoryName(file)!);
        File.WriteAllText(file, prefs.ToJsonString());
    }

    // The installed runtime updates on its own. Whatever a version does with the settings above,
    // page scripts start only after this process has seen that WebRTC sends no datagram.
    private static async Task<bool> Isolated(CoreWebView2 core)
    {
        var pending = isolation ??= Probe(core);
        try { return await pending; }
        catch (Exception e) when (e is COMException or InvalidOperationException or SocketException or OperationCanceledException)
        {
            if (isolation == pending) isolation = null;
            return false;
        }
    }
    private static async Task<bool> Probe(CoreWebView2 core)
    {
        using var socket = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
        int port = ((IPEndPoint)socket.Client.LocalEndPoint!).Port;
        using var cancel = new CancellationTokenSource();
        var datagram = socket.ReceiveAsync(cancel.Token).AsTask();
        await core.ExecuteScriptAsync("(() => { const p = window.__probe = { state: 'new' }; try {" +
            $"const peer = p.peer = new RTCPeerConnection({{ iceServers: [{{ urls: 'stun:127.0.0.1:{port}' }}] }});" +
            "peer.onicegatheringstatechange = () => { p.state = peer.iceGatheringState; };" +
            "peer.createDataChannel('probe');" +
            "peer.createOffer().then(offer => peer.setLocalDescription(offer)).catch(() => { p.state = 'failed'; });" +
            "} catch (error) { p.state = 'none'; } })()");
        bool settled = false;
        for (int i = 0; i < 75 && !datagram.IsCompleted && !settled; ++i)
        {
            await Task.Delay(40);
            settled = await core.ExecuteScriptAsync("window.__probe.state") is "\"complete\"" or "\"none\"" or "\"failed\"";
        }
        // Candidate gathering ended. A request sent on the way would be here by now.
        if (settled) await Task.WhenAny(datagram, Task.Delay(120));
        bool silent = settled && !datagram.IsCompleted;
        cancel.Cancel();
        await core.ExecuteScriptAsync("window.__probe.peer && window.__probe.peer.close()");
        return silent;
    }

    private async Task OpenSheet(string path)
    {
        bool there = true;
        await Navigate(async () => there = await OpenPage(path));
        if (there) return;
        var (owner, shown) = (vault, ActiveTab);
        string? now = await LookForTab(path);
        if (closed || owner != vault || now != null && shown != ActiveTab) return;
        if (there = now != null) await Navigate(async () => there = await OpenPage(now!));
        if (!there) DropLost(now ?? path);
    }
    // False when the file is not there.
    private async Task<bool> OpenPage(string path)
    {
        if (sheet is { } open && open.Path == path && open.Owner == vault) { ShowSheet(); LeavePanel(); return true; }
        var owner = vault;
        Note file;
        // The page that is open stays when the other one cannot be read.
        try { file = await owner.Call<Note>("sourceRead", new() { ["path"] = path }); }
        catch (IOException)
        {
            if (!await owner.Lacks(path)) throw;
            return owner != vault || closed;
        }
        if (owner != vault || closed || !await LeaveSheet()) return true;
        var next = sheet = new Sheet(owner, path, file);
        if (!session.Tabs.Contains(path)) session.Tabs.Add(path);
        ShowSheet();
        if (next.Html) Guard(() => StartApp(next));
        else LoadFile(next, file);
        UpdateSheet();
        LeavePanel();
        if (!IsSmoke) prefs.Persist();
        return true;
    }

    // A new note without a text has no tab while a page stands in front of it.
    private bool Unwritten => current is { Version: "", Text: "" } && !dirty;
    private void ShowSheet()
    {
        if (sheet is not { } s) return;
        var pane = AppPane ?? (Grid)FindName(nameof(AppPane));
        SourceEditor.FontFamily = new Microsoft.UI.Xaml.Media.FontFamily(prefs.CodeFont);
        ConfigureSource();
        sheetVisible = true;
        if (Unwritten) session.Tabs.Remove(current!.Path);
        CloseCompletions();
        NoteArea.Visibility = Visibility.Collapsed;
        pane.Visibility = Visibility.Visible;
        UpdateSheet();
        if (panelsReady) UpdateTitle();
        if (s.App != null) Guard(CheckSheet);
    }

    // A note comes to the front. The page keeps its state but stops running until it is shown again.
    private void RevealNotes()
    {
        if (!sheetVisible) return;
        sheetVisible = false;
        if (Unwritten && !session.Tabs.Contains(current!.Path)) session.Tabs.Add(current.Path);
        AppPane.Visibility = Visibility.Collapsed;
        NoteArea.Visibility = Visibility.Visible;
        UpdateSheet();
        if (!panelsReady) return;
        ApplyMode();
        UpdateTitle();
        if (ready) DrawNow();
    }

    // Unsaved source: save it, drop it, or stay.
    private async Task<bool> SettleSource(Sheet s)
    {
        if (!s.Dirty) return true;
        var answer = await Ask(Tr("Unsaved changes"), Label(Tr("Save changes to “{0}”?", s.File.Path)), Tr("Save"), Tr("Discard"));
        if (answer == ContentDialogResult.Primary)
        {
            try { await SaveSource(); }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                if (!await SaveOutside(Tr("Cannot save"), error.Message, Tr("Choose a folder to save the text in."),
                    Path.GetFileName(s.File.Path), SourceText())) return false;
                LoadFile(s, s.File);
            }
            return s == sheet && !s.Dirty;
        }
        if (answer != ContentDialogResult.Secondary) return false;
        LoadFile(s, s.File);
        return true;
    }
    private async Task<bool> LeaveSheet()
    {
        if (sheet is not { } s) return true;
        if (!await SettleSource(s) || s != sheet) return false;
        CloseSheet();
        return true;
    }
    private void CloseSheet()
    {
        if (sheet is not { } s) return;
        sheet = null;
        ++s.Ticket;
        StopView(s);
        if (s.App is { } app) Guard(() => s.Owner.Run("appClose", new() { ["session"] = app.Session }));
        if (SourceEditor != null) SourceEditor.Text = "";
        RevealNotes();
    }

    private void StopView(Sheet s)
    {
        s.Running = false;
        s.Outbox.Clear();
        if (s.View is not { } view) return;
        s.View = null;
        AppSurface.Children.Remove(view);
        // Closing ends the renderer of this page: no timer, request or handler of it survives.
        try { view.Close(); }
        catch (Exception e) when (e is COMException or InvalidOperationException or ObjectDisposedException) { }
    }

    // Takes a new snapshot of the page and everything it refers to, then displays it.
    private async Task StartApp(Sheet s, string? notice = null)
    {
        int ticket = ++s.Ticket;
        StopView(s);
        s.Stale = false;
        s.Failure = null;
        s.Starting = true;
        UpdateSheet();
        try
        {
            if (s.App is { } old)
            {
                s.App = null;
                await s.Owner.Run("appClose", new() { ["session"] = old.Session });
            }
            var app = await s.Owner.Call<AppInfo>("appOpen", new() { ["path"] = s.Path });
            if (s != sheet || ticket != s.Ticket)
            {
                await s.Owner.Run("appClose", new() { ["session"] = app.Session });
                return;
            }
            s.App = app;
            s.Waiting.Clear();
            s.Quiet = false;
            string folder = s.Path[..(s.Path.LastIndexOf('/') + 1)];
            s.Files = app.Files.Where(f => SourceTypes.Contains(f.Type)).Select(f => folder + f.Path).ToArray();
            AppFiles.ItemsSource = s.Files.Select(f => f[folder.Length..]).ToArray();
            AppFiles.SelectedIndex = Array.IndexOf(s.Files, s.File.Path);
            await ShowApp(s, app.Granted);
            if (notice != null && s == sheet) Message(notice, InfoBarSeverity.Warning);
        }
        catch (IOException e) when (s == sheet && ticket == s.Ticket)
        {
            // The page cannot be displayed as it is (missing, too large, not UTF-8). Its source still opens.
            s.Failure = e.Message;
            s.ShowSource = true;
            if (!s.Loaded) LoadFile(s, s.File);
            Message(e.Message, InfoBarSeverity.Error);
        }
        finally
        {
            if (ticket == s.Ticket) { s.Starting = false; UpdateSheet(); }
        }
    }

    private bool Local(Sheet s, Uri uri) => uri.Scheme == Uri.UriSchemeHttps && uri.IsDefaultPort && uri.Host == s.Host;

    // Every display starts a new web view, so a stopped page leaves no script state behind.
    private async Task ShowApp(Sheet s, bool run)
    {
        int ticket = ++s.Ticket;
        StopView(s);
        if (s.App is not { } app) return;
        s.Starting = true;
        s.Shown = new();
        UpdateSheet();
        WebView2? view = null;
        try
        {
            var environment = await WebEnvironment();
            if (s != sheet || ticket != s.Ticket) return;
            view = new WebView2();
            AutomationProperties.SetName(view, app.Entry);
            s.View = view;
            // A new origin for every display: storage and caches of an earlier run are out of reach.
            s.Host = Convert.ToHexString(RandomNumberGenerator.GetBytes(12)).ToLowerInvariant() + ".sanukite-app.invalid";
            AppSurface.Children.Add(view);
            var options = environment.CreateCoreWebView2ControllerOptions();
            options.IsInPrivateModeEnabled = true;
            await view.EnsureCoreWebView2Async(environment, options).AsTask().WaitAsync(TimeSpan.FromSeconds(30));
            if (s != sheet || ticket != s.Ticket || s.View != view) return;
            var core = view.CoreWebView2;
            s.Leaky = run && !await Isolated(core);
            if (s != sheet || ticket != s.Ticket || s.View != view) return;
            run = run && !s.Leaky;
            var settings = core.Settings;
            settings.IsScriptEnabled = settings.IsWebMessageEnabled = run;
            settings.AreHostObjectsAllowed = false;
            settings.AreDevToolsEnabled = false;
            settings.AreDefaultContextMenusEnabled = false;
            settings.AreDefaultScriptDialogsEnabled = false;
            settings.AreBrowserAcceleratorKeysEnabled = false;
            settings.IsStatusBarEnabled = false;
            settings.IsBuiltInErrorPageEnabled = false;
            settings.IsPasswordAutosaveEnabled = false;
            settings.IsGeneralAutofillEnabled = false;
            settings.IsSwipeNavigationEnabled = false;
            settings.IsReputationCheckingRequired = false;
            core.AddWebResourceRequestedFilter("*", CoreWebView2WebResourceContext.All, CoreWebView2WebResourceRequestSourceKinds.All);
            core.WebResourceRequested += (_, e) => Serve(s, environment, e);
            core.NavigationStarting += (_, e) =>
            {
                if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var to) || !Local(s, to)) e.Cancel = true;
            };
            core.FrameNavigationStarting += (_, e) => e.Cancel = true;
            core.NewWindowRequested += (_, e) => e.Handled = true;
            core.DownloadStarting += (_, e) => e.Cancel = true;
            core.PermissionRequested += (_, e) => e.State = CoreWebView2PermissionState.Deny;
            core.LaunchingExternalUriScheme += (_, e) => e.Cancel = true;
            core.BasicAuthenticationRequested += (_, e) => e.Cancel = true;
            core.ClientCertificateRequested += (_, e) => e.Cancel = true;
            core.NavigationCompleted += (_, _) => s.Shown.TrySetResult(true);
            core.ProcessFailed += (_, _) => DispatcherQueue.TryEnqueue(() =>
            {
                if (s != sheet || s.View != view) return;
                StopView(s);
                s.Failure = Tr("The page stopped responding.");
                UpdateSheet();
            });
            if (run)
            {
                core.WebMessageReceived += (_, e) => Receive(s, e);
                await core.AddScriptToExecuteOnDocumentCreatedAsync(app.Shim);
                if (s != sheet || ticket != s.Ticket || s.View != view) return;
            }
            s.Running = run;
            view.Visibility = Visible(sheetVisible && !s.ShowSource);
            core.Navigate($"https://{s.Host}/" + string.Join('/', app.Start.Split('/').Select(Uri.EscapeDataString)));
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            if (s != sheet || ticket != s.Ticket) return;
            // Without the isolated web view nothing is displayed and nothing runs.
            StopView(s);
            s.Failure = Tr("Cannot display HTML. Check the WebView2 runtime.");
            Message(s.Failure + "\n" + e.Message, InfoBarSeverity.Error);
        }
        finally
        {
            if (view != null && s.View != view)
            {
                AppSurface.Children.Remove(view);
                try { view.Close(); }
                catch (Exception e) when (e is COMException or InvalidOperationException or ObjectDisposedException) { }
            }
            if (ticket == s.Ticket) { s.Starting = false; UpdateSheet(); }
        }
    }

    // The only source of bytes for a page. Another origin, another method or a file outside
    // the snapshot gets an empty 404 and never reaches the network or the disk.
    private async void Serve(Sheet s, CoreWebView2Environment environment, CoreWebView2WebResourceRequestedEventArgs e)
    {
        var deferral = e.GetDeferral();
        try
        {
            AppAsset? asset = null;
            if (s == sheet && s.App is { } app && e.Request.Method == "GET" &&
                Uri.TryCreate(e.Request.Uri, UriKind.Absolute, out var uri) && Local(s, uri))
            {
                try
                {
                    asset = await s.Owner.Call<AppAsset>("appAsset", new()
                        { ["session"] = app.Session, ["path"] = uri.AbsolutePath, ["static"] = !s.Running });
                }
                catch (IOException) { }
            }
            if (asset == null)
            {
                e.Response = environment.CreateWebResourceResponse(null, 404, "Not Found", "Cache-Control: no-store");
                return;
            }
            var body = new MemoryStream(Convert.FromBase64String(asset.Base64), writable: false).AsRandomAccessStream();
            e.Response = environment.CreateWebResourceResponse(body, 200, "OK", string.Join("\r\n",
                "Content-Type: " + asset.Type, "Content-Security-Policy: " + asset.Policy,
                "Permissions-Policy: " + asset.Features, "X-Content-Type-Options: nosniff",
                "Referrer-Policy: no-referrer", "Cache-Control: no-store"));
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or FormatException or ObjectDisposedException)
        {
            // A request without a response would continue to the network stack.
            try { e.Response = environment.CreateWebResourceResponse(null, 404, "Not Found", "Cache-Control: no-store"); }
            catch (Exception again) when (again is COMException or InvalidOperationException or ObjectDisposedException) { }
        }
        finally { deferral.Complete(); }
    }

    // Requests of a running page. Only the page's own top-level document reaches this handler,
    // and the core checks the session, the grant, the code and the note for each message.
    private async void Receive(Sheet s, CoreWebView2WebMessageReceivedEventArgs e)
    {
        JsonNode? seq = null;
        try
        {
            if (s != sheet || !s.Running || s.App is not { } app) return;
            if (!Uri.TryCreate(e.Source, UriKind.Absolute, out var from) || !Local(s, from)) return;
            string json = e.WebMessageAsJson;
            if (json.Length > 3_000_000 || JsonNode.Parse(json) is not JsonObject message) return;
            if (message["seq"] is not JsonValue number || number.GetValueKind() != JsonValueKind.Number) return;
            seq = number.DeepClone();
            string? call = message["call"] is JsonValue name && name.TryGetValue<string>(out var text) ? text : null;
            JsonNode? data;
            if (call == "pickNote")
            {
                // A page that asks again and again must not keep the person in the list.
                var note = s.Refused < 2 ? await ChooseNote(s) : null;
                s.Refused = note == null ? s.Refused + 1 : 0;
                if (note == null) throw new IOException(Tr("No note selected."));
                data = new JsonObject { ["id"] = note.Id, ["name"] = note.Name };
            }
            else
            {
                var result = await s.Owner.Call<JsonElement>("appMessage", new() { ["session"] = app.Session, ["message"] = message });
                data = JsonNode.Parse(result.GetProperty("reply").GetRawText());
                if (result.TryGetProperty("proposal", out var item) && item.Deserialize(WireJson.Default.Proposal) is { } proposal)
                    Proposed(s, proposal);
            }
            Post(s, new JsonObject { ["seq"] = seq, ["ok"] = true, ["data"] = data });
        }
        catch (Exception error) when (error is IOException or JsonException or InvalidOperationException or COMException)
        {
            if (seq != null) Post(s, new JsonObject { ["seq"] = seq, ["ok"] = false, ["error"] = error.Message });
        }
    }

    private void Post(Sheet s, JsonObject message)
    {
        if (s != sheet || !s.Running || s.View?.CoreWebView2 is not { } core) return;
        string json = message.ToJsonString();
        try
        {
            if (core.IsSuspended) { if (s.Outbox.Count < 64) s.Outbox.Add(json); }
            else core.PostWebMessageAsJson(json);
        }
        catch (Exception e) when (e is COMException or InvalidOperationException) { }
    }

    private async Task<AppNote?> ChooseNote(Sheet s)
    {
        if (!sheetVisible || !s.Running || s.App is not { } app) return null;
        string? path = await Pick(Tr("Share a note with “{0}”", app.Entry), files, NoteRow);
        if (path == null || s != sheet || s.App != app || !s.Running) return null;
        return await s.Owner.Call<AppNote>("appPick", new() { ["session"] = app.Session, ["path"] = path });
    }
    private void AppNoteClick(object sender, RoutedEventArgs e) => Guard(async () =>
    {
        if (sheet is not { Running: true } s) return;
        s.Refused = 0;
        if (await ChooseNote(s) is not { } note) return;
        Post(s, new JsonObject { ["event"] = "note", ["id"] = note.Id, ["name"] = note.Name });
    });

    // A page asked for a change. Nothing is written before the same review a plugin or an AI goes through.
    private void Proposed(Sheet s, Proposal proposal)
    {
        s.Waiting.Add(proposal.Id);
        Guard(CountSuggestions);
        if (IsSmoke) return;
        if (s.Quiet || dialogOpen || navigating || composing || closing || !sheetVisible)
        {
            Message(Tr("New suggested changes"));
            return;
        }
        Guard(async () =>
        {
            await Navigate(() => Review([proposal]));
            await NotifySheet();
            // Left undecided: later proposals wait in the list and do not open another dialog.
            if (s.Waiting.Contains(proposal.Id)) s.Quiet = true;
        });
    }

    // Tells the page what happened to its proposals, wherever they were decided.
    private async Task NotifySheet()
    {
        if (sheet is not { Waiting.Count: > 0, Running: true } s) return;
        var owner = s.Owner;
        var pending = (await owner.Call<Proposal[]>("proposals")).Select(p => p.Id).ToHashSet();
        var applied = await owner.Call<Proposal[]>("appliedProposals");
        foreach (string id in s.Waiting.ToArray())
        {
            if (s != sheet || !s.Running) return;
            if (pending.Contains(id)) continue;
            s.Waiting.Remove(id);
            if (applied.FirstOrDefault(p => p.Id == id) is { } done)
            {
                var saved = await owner.Read(done.Path);
                Post(s, new JsonObject { ["event"] = "saved", ["proposalId"] = id, ["version"] = saved.Version });
            }
            else Post(s, new JsonObject { ["event"] = "rejected", ["proposalId"] = id });
        }
    }
    private static string SourceLabel(string source)
    {
        if (!source.StartsWith("app/", StringComparison.Ordinal)) return source;
        int end = source.LastIndexOf('/');
        return Tr("App   ") + (end > 4 ? source[4..end] : source[4..]);
    }

    private void AppRunClick(object sender, RoutedEventArgs e) => Guard(RunApp);
    private async Task RunApp()
    {
        if (sheet is not { App: { Scripts: true, CanGrant: true } app } s || s.Running || s.Starting) return;
        if (app.Granted) { await ShowApp(s, true); return; }
        if (!await Confirm(Tr("Run “{0}”", app.Entry), GrantSummary(app), Tr("Run"), final: true) || s != sheet || s.App != app) return;
        await Grant(s);
    }
    // Only this native path records a grant. A page, an AI answer or a synced file cannot.
    private async Task Grant(Sheet s)
    {
        var app = s.App!;
        await s.Owner.Run("appGrant", new() { ["session"] = app.Session });
        if (s != sheet || s.App != app) return;
        s.App = app with { Granted = true };
        await ShowApp(s, true);
    }
    private static ScrollViewer GrantSummary(AppInfo app)
    {
        var body = Column(
            Label(Tr("Run JavaScript in this vault?")),
            Label(Tr("The app can read selected notes and suggest edits. Saving requires your approval. Network and other files are blocked. Changes to the app require new permission.")),
            Subheading(Tr("Files ({0})", app.Files.Length)),
            Label(string.Join("\n", app.Files.Select(f => $"{f.Path}    {f.Size:N0} B"))));
        if (app.Missing.Length > 0)
        {
            body.Children.Add(Subheading(Tr("Missing files")));
            body.Children.Add(Label(string.Join("\n", app.Missing.Take(20))));
        }
        if (app.Blocked.Length > 0)
        {
            body.Children.Add(Subheading(Tr("Blocked external files")));
            body.Children.Add(Label(string.Join("\n", app.Blocked.Take(20))));
        }
        return new ScrollViewer { Content = body, MaxHeight = 420 };
    }
    private void AppStopClick(object sender, RoutedEventArgs e) =>
        Guard(() => sheet is { Running: true } s ? ShowApp(s, false) : Task.CompletedTask);
    private async Task RevokeApp()
    {
        if (sheet is not { App: { Granted: true } app } s) return;
        await s.Owner.Run("appRevoke", new() { ["path"] = app.Entry });
        if (s != sheet || s.App != app) return;
        s.App = app with { Granted = false };
        s.Waiting.Clear();
        await ShowApp(s, false);
        Message(Tr("Permission revoked. Pending suggestions from this app were discarded."));
    }

    private static string Hint(Sheet s, bool display)
    {
        if (!display) return s.Dirty ? Tr("{0}  ·  Unsaved", s.File.Path) : s.File.Path;
        if (s.Failure != null) return s.Failure;
        if (s.Starting || s.App is not { } app) return Tr("Loading…");
        int skipped = app.Missing.Length + app.Blocked.Length;
        string extra = skipped > 0 ? Tr("  ·  Skipped: {0}", skipped) : "";
        if (s.Running) return Tr("Running") + extra;
        if (s.Leaky) return Tr("Scripts disabled. WebView2 could not block network access.") + extra;
        if (!app.Scripts) return extra.TrimStart();
        return (app.CanGrant ? Tr("Scripts paused") : Tr("Scripts disabled")) + extra;
    }

    private void UpdateSheet()
    {
        if (AppPane == null || sheet is not { } s) return;
        bool display = s.Html && !s.ShowSource;
        var app = s.App;
        AppSurface.Visibility = Visible(display);
        SourceEditor.Visibility = Visible(!display);
        AppFiles.Visibility = Visible(!display && s.Files.Length > 1);
        AppRun.Visibility = Visible(display && !s.Starting && !s.Running && s.View != null && app is { Scripts: true, CanGrant: true });
        AppRun.Content = app?.Granted == true ? Tr("Resume") : Tr("Run…");
        AppStop.Visibility = AppNote.Visibility = Visible(display && s.Running);
        AppHint.Text = Hint(s, display);
        if (s.View is { } view)
        {
            bool shown = display && sheetVisible;
            if ((view.Visibility == Visibility.Visible) != shown) view.Visibility = Visible(shown);
            if (shown) Wake(s);
            else Guard(() => Rest(s));
        }
        if (!panelsReady) return;
        if (sheetVisible) ModeIcon.Glyph = display ? "\uE8A1" : "\uE943";
        Layout();
    }

    // A page that is not on screen does not run: its timers and scripts wait until it is shown.
    private async Task Rest(Sheet s)
    {
        if (s.View?.CoreWebView2 is not { } core) return;
        await Task.Delay(150);
        if (s != sheet || s.View?.CoreWebView2 != core || s.View.Visibility == Visibility.Visible) return;
        try { if (!core.IsSuspended) await core.TrySuspendAsync(); }
        catch (Exception e) when (e is COMException or InvalidOperationException) { }
    }
    private void Wake(Sheet s)
    {
        if (s.View?.CoreWebView2 is not { } core) return;
        try
        {
            if (core.IsSuspended) core.Resume();
            foreach (string json in s.Outbox) core.PostWebMessageAsJson(json);
        }
        catch (Exception e) when (e is COMException or InvalidOperationException) { }
        s.Outbox.Clear();
    }

    private void ConfigureSource()
    {
        if (sourceReady) return;
        sourceReady = true;
        SourceEditor.TextChanged += (_, _) =>
        {
            if (sheet is not { Loaded: true } s) return;
            bool dirty = SourceEditor.Text != s.Raw;
            if (dirty == s.Dirty) return;
            s.Dirty = dirty;
            UpdateSheet();
        };
        SourceEditor.TextCompositionStarted += (_, _) => sourceComposing = true;
        SourceEditor.TextCompositionEnded += (_, _) => sourceComposing = false;
        SourceEditor.PreviewKeyDown += (_, e) =>
        {
            // Tab indents. Shift+Tab still leaves the editor, so the keyboard is never trapped here.
            if (e.Key != VirtualKey.Tab || sourceComposing || IsKeyDown(VirtualKey.Shift) ||
                IsKeyDown(VirtualKey.Control) || IsKeyDown(VirtualKey.Menu)) return;
            int at = SourceEditor.SelectionStart;
            SourceEditor.SelectedText = "\t";
            SourceEditor.Select(at + 1, 0);
            e.Handled = true;
        };
    }
    private string SourceText() => SourceEditor.Text.Replace("\r\n", "\n").Replace('\r', '\n');
    private void LoadFile(Sheet s, Note file)
    {
        s.Loaded = false;
        s.File = file;
        SourceEditor.Text = file.Text.Replace('\n', '\r');
        SourceEditor.ClearUndoRedoHistory();
        s.Raw = SourceEditor.Text;
        s.Dirty = false;
        s.Loaded = true;
    }

    private async Task ToggleSheet()
    {
        if (sheet is not { Html: true } s || sourceComposing) return;
        if (s.ShowSource)
        {
            if (!await SettleSource(s) || s != sheet) return;
            s.ShowSource = false;
            if (s.Stale || s.View == null) { await StartApp(s); return; }
        }
        else
        {
            s.ShowSource = true;
            if (!s.Loaded) LoadFile(s, s.File);
            UpdateSheet();
            SourceEditor.Focus(FocusState.Programmatic);
            return;
        }
        UpdateSheet();
    }
    private void AppFileChanged(object sender, SelectionChangedEventArgs e) => Guard(async () =>
    {
        if (sheet is not { } s || AppFiles.SelectedIndex < 0 || AppFiles.SelectedIndex >= s.Files.Length) return;
        string target = s.Files[AppFiles.SelectedIndex];
        if (target == s.File.Path) return;
        if (!await SettleSource(s) || s != sheet)
        {
            if (s == sheet) AppFiles.SelectedIndex = Array.IndexOf(s.Files, s.File.Path);
            return;
        }
        var file = await s.Owner.Call<Note>("sourceRead", new() { ["path"] = target });
        if (s != sheet) return;
        LoadFile(s, file);
        UpdateSheet();
    });

    // Saves the text as typed. The core keeps the byte order mark and the line endings of the file.
    private async Task SaveSource()
    {
        // A repeated command would send the version that the save in flight replaces.
        if (sheet is not { Loaded: true, Saving: false } s || sourceComposing) return;
        string text = SourceText();
        if (text == s.File.Text) { s.Dirty = false; UpdateSheet(); return; }
        Note saved;
        s.Saving = true;
        try
        {
            saved = await s.Owner.Call<Note>("sourceSave", new()
                { ["path"] = s.File.Path, ["version"] = s.File.Version, ["text"] = text });
        }
        finally { s.Saving = false; }
        if (s != sheet) return;
        s.File = saved;
        if (SourceText() == saved.Text) { s.Raw = SourceEditor.Text; s.Dirty = false; }
        if (s.Html)
        {
            // New code is a new version: the running page stops and waits for another look.
            ++s.Ticket;
            StopView(s);
            s.Stale = true;
        }
        UpdateSheet();
        Guard(Refresh);
    }

    // Files change through sync, an AI or another editor as well. A changed app stops at once
    // and comes back as a static page that asks for a new grant.
    private async Task CheckSheet()
    {
        if (sheet is not { } s || !sheetVisible || closed || s.Starting) return;
        var owner = s.Owner;
        if (s.App is { } app && !s.Stale)
        {
            AppState state;
            try { state = await owner.Call<AppState>("appStatus", new() { ["session"] = app.Session }); }
            catch (IOException) { state = new(false, false); }
            if (s != sheet || s.App != app || s.Starting) return;
            if (!state.Current)
            {
                bool ran = s.Running;
                if (s.ShowSource) { ++s.Ticket; StopView(s); s.Stale = true; }
                else await StartApp(s, ran ? Tr("Scripts stopped because the app changed.") : null);
                if (s != sheet) return;
            }
        }
        if (!s.Loaded) return;
        var shown = s.File;
        Note latest;
        try { latest = await owner.Call<Note>("sourceRead", new() { ["path"] = shown.Path }); }
        catch (IOException) { return; }
        if (s != sheet || s.File != shown || latest.Version == shown.Version) return;
        if (s.Dirty || sourceComposing)
        {
            Message(Tr("The file changed on disk."), InfoBarSeverity.Warning);
            return;
        }
        int caret = SourceEditor.SelectionStart;
        LoadFile(s, latest);
        SourceEditor.Select(Math.Min(caret, SourceEditor.Text.Length), 0);
        UpdateSheet();
    }

    private void SheetMenu(FrameworkElement anchor)
    {
        if (sheet is not { } s) return;
        var menu = new MenuFlyout();
        if (s.ShowSource || !s.Html) MenuAction(menu, Tr("Save source"), "", () => Guard(SaveSource), "Ctrl+S");
        if (s.Html)
        {
            MenuAction(menu, s.ShowSource ? Tr("Show preview") : Tr("Show source"), "", () => Guard(ToggleSheet), "Ctrl+E");
            Item(menu, Tr("Reload"), () => Guard(async () =>
            {
                if (sheet == s && await SettleSource(s) && sheet == s) { s.ShowSource = false; await StartApp(s); }
            }));
            if (s.App is { Granted: true }) Item(menu, Tr("Revoke permission"), () => Guard(RevokeApp));
        }
        Item(menu, Tr("Version history"), () => Guard(SourceHistory));
        menu.Items.Add(new MenuFlyoutSeparator());
        MenuAction(menu, Tr("Close tab"), "", () => Guard(() => CloseTab(s.Path)), "Ctrl+W");
        MenuAction(menu, Tr("Commands"), "", () => Guard(Palette), "Ctrl+P");
        menu.ShowAt(anchor);
    }
    private async Task SourceHistory()
    {
        if (sheet is not { Loaded: true } s) { Message(Tr("Open the source to select text.")); return; }
        if (await LocalHistory(s.Owner, s.File.Path, () => s == sheet) is not { } chosen) return;
        if (!await Confirm(s.File.Path, Body(Tr("Version history"), chosen.Text), Tr("Restore to editor")) || s != sheet) return;
        // Back in the editor as an unsaved change: saving it is a separate, visible step.
        SourceEditor.Text = chosen.Text.Replace('\n', '\r');
        if (s.Html && !s.ShowSource) { s.ShowSource = true; UpdateSheet(); }
    }

    // Link targets name a source file by path from the Vault root, from the note's folder, or by file name.
    private async Task<bool> FollowSource(string target)
    {
        string name = target.Split('|')[0].Split('#')[0].Trim().TrimStart('/');
        if (!IsSource(name)) return false;
        // The core reports a Markdown link as "./" and the exact path from the Vault root.
        bool exact = name.StartsWith("./", StringComparison.Ordinal);
        if (exact) name = name[2..];
        var owner = vault;
        var all = await owner.Call<string[]>("sourceList");
        if (owner != vault) return true;
        string folder = current is { } note ? note.Path[..(note.Path.LastIndexOf('/') + 1)] : "";
        string[] found = all.Contains(name) ? [name] : exact ? [] : all.Contains(folder + name) ? [folder + name]
            : all.Where(path => path.EndsWith("/" + name, StringComparison.Ordinal)).ToArray();
        if (found.Length == 0) return false;
        string? path = found.Length == 1 ? found[0] : await Pick(Tr("Choose link destination"), found, NoteRow);
        if (path != null) await OpenSheet(path);
        return true;
    }
    private async Task ChooseSheet()
    {
        var owner = vault;
        var all = await owner.Call<string[]>("sourceList");
        if (owner != vault) return;
        if (all.Length == 0) { Message(Tr("No HTML, CSS, JavaScript or JSON files.")); return; }
        if (await Pick(Tr("HTML apps and source"), all, NoteRow) is { } path) await OpenSheet(path);
    }
}
