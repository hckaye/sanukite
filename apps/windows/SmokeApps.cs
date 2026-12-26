using System.Collections.Concurrent;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // HTML apps end to end with the real WebView2: static display, the source editor, a grant,
    // the note bridge, a network trap, a code change and the processes left after closing.
    private static async Task Until(Func<Task<bool>> done, string what, int seconds = 20)
    {
        var limit = DateTime.UtcNow.AddSeconds(seconds);
        while (!await done())
        {
            if (DateTime.UtcNow > limit) throw new TimeoutException(what);
            await Task.Delay(40);
        }
    }
    private static async Task PageShown(Sheet page)
    {
        // A page that cannot be displayed (no WebView2 Runtime, for one) reports why instead of timing out.
        // The app gives the runtime 30 seconds to start, so this wait is the longer of the two. The
        // first start in a job of the hosted runner took between 6 and 16 seconds where it passed.
        await Until(() => page.Failure is { } failure
            ? throw new InvalidOperationException(failure)
            : Task.FromResult(!page.Starting && page.View != null), "web view", 60);
        await page.Shown.Task.WaitAsync(TimeSpan.FromSeconds(20));
    }
    private static async Task<string> PageEval(Sheet page, string script)
    {
        using var json = JsonDocument.Parse(await page.View!.ExecuteScriptAsync(script));
        return json.RootElement.ValueKind == JsonValueKind.String ? json.RootElement.GetString()! : json.RootElement.GetRawText();
    }

    private async Task CheckApps(string folder, Action<bool, string> check)
    {
        using var host = System.Diagnostics.Process.GetCurrentProcess();
        List<string> Children()
        {
            var names = new List<string>();
            BenchMemory.Tree(host, names);
            return names;
        }
        check(!Children().Any(name => name.Contains("webview", StringComparison.OrdinalIgnoreCase)),
            "Notes, search, preview and proposals start no web view process");

        // "direct" sockets stand for the outside world. "proxy" is where the browser sends what the
        // page-level limits did not stop: the app points that setting at a port nobody listens on,
        // this test at a listener. A single connection or datagram on any of them fails the run.
        var reached = new ConcurrentQueue<string>();
        using var stop = new CancellationTokenSource();
        var listeners = new List<TcpListener>();
        int Listen(string label)
        {
            var listener = new TcpListener(IPAddress.Loopback, 0);
            listener.Start();
            listeners.Add(listener);
            _ = Task.Run(async () =>
            {
                while (!stop.IsCancellationRequested)
                {
                    using var client = await listener.AcceptTcpClientAsync(stop.Token);
                    var buffer = new byte[160];
                    client.ReceiveTimeout = 500;
                    int read = 0;
                    try { read = client.GetStream().Read(buffer); }
                    catch (IOException) { }
                    reached.Enqueue($"{label} {Encoding.ASCII.GetString(buffer, 0, read).Split('\r')[0]}");
                }
            });
            return ((IPEndPoint)listener.LocalEndpoint).Port;
        }
        int port = Listen("direct"), relay = Listen("direct-relay"), proxy = Listen("proxy");
        using var datagrams = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
        int stun = ((IPEndPoint)datagrams.Client.LocalEndPoint!).Port;
        _ = Task.Run(async () =>
        {
            while (!stop.IsCancellationRequested)
            {
                await datagrams.ReceiveAsync(stop.Token);
                reached.Enqueue("direct udp");
            }
        });
        DeadPort = proxy;
        WebData = Path.Combine(Directory.GetParent(folder)!.FullName, "webview");

        const string entry = "読書/本棚/index.html", data = "読書/読書記録.md";
        string app = Directory.CreateDirectory(Path.Combine(folder, "読書", "本棚", "img")).Parent!.FullName;
        string markup = ("<!doctype html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>本棚 📚</title>\n" +
            "<link rel=\"stylesheet\" href=\"style.css\">\n" +
            $"<link rel=\"preconnect\" href=\"http://127.0.0.1:{port}\">\n</head>\n<body>\n<h1 id=\"h\">未読の本 🌸</h1>\n" +
            $"<img id=\"pic\" src=\"img/表紙.png\" alt=\"\">\n<img src=\"http://127.0.0.1:{port}/pixel.png\" alt=\"\">\n" +
            "<script>document.title = 'inline';</script>\n<script src=\"main.js\"></script>\n</body>\n</html>\n").Replace("\n", "\r\n");
        byte[] original = [0xEF, 0xBB, 0xBF, ..Encoding.UTF8.GetBytes(markup)];
        File.WriteAllBytes(Path.Combine(app, "index.html"), original);
        File.WriteAllText(Path.Combine(app, "style.css"), "body { color: rgb(1, 2, 3); }\n");
        File.WriteAllText(Path.Combine(app, "worker.js"), "postMessage('alive');\n");
        File.WriteAllBytes(Path.Combine(app, "img", "表紙.png"), Convert.FromBase64String(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="));
        File.WriteAllText(Path.Combine(app, "main.js"), $$"""
            window.state = { log: [], net: 'pending', ice: [], worker: 'pending', service: 'pending' };
            document.title = 'ran';
            sanukite.onEvent(async event => {
              window.state.log.push(event.event);
              if (event.event === 'note') {
                const page = await sanukite.readNote(event.id);
                window.state.text = page.text;
                const made = await sanukite.proposeEdit(event.id, page.version, page.text.replace('- [ ]', '- [x]'));
                window.state.proposal = made.proposalId;
              }
              if (event.event === 'saved') window.state.saved = event.version;
            });
            sanukite.readNote('unknown').catch(error => { window.state.denied = String(error.message); });
            const out = 'http://127.0.0.1:{{port}}';
            Promise.allSettled([
              fetch(out + '/fetch'),
              new Promise((ok, no) => { const i = new Image(); i.onload = ok; i.onerror = no; i.src = out + '/image'; }),
              new Promise((ok, no) => { const w = new WebSocket('ws://127.0.0.1:{{port}}/socket'); w.onopen = ok; w.onerror = no; }),
              new Promise((ok, no) => { const x = new XMLHttpRequest(); x.onload = ok; x.onerror = no; x.open('GET', out + '/xhr'); x.send(); })
            ]).then(all => { window.state.net = all.map(one => one.status).join(','); });
            try { navigator.sendBeacon(out + '/beacon', 'x'); } catch (_) {}
            try { window.state.opened = String(window.open(out + '/open')); } catch (error) { window.state.opened = 'error'; }
            fetch('worker.js').then(reply => reply.text()).then(text => { window.state.own = text.trim(); }, error => { window.state.own = String(error); });
            try {
              const worker = new Worker('worker.js');
              worker.onmessage = () => { window.state.worker = 'ran'; };
              worker.onerror = () => { window.state.worker = 'blocked'; };
            } catch (_) { window.state.worker = 'blocked'; }
            navigator.serviceWorker.register('worker.js').then(() => { window.state.service = 'ran'; }, () => { window.state.service = 'blocked'; });
            try {
              const peer = new RTCPeerConnection({ iceServers: [
                { urls: 'stun:127.0.0.1:{{stun}}' },
                { urls: 'turn:127.0.0.1:{{relay}}?transport=tcp', username: 'u', credential: 'p' }] });
              peer.onicecandidate = e => { window.state.ice.push(e.candidate ? e.candidate.candidate : 'end'); };
              peer.createDataChannel('x');
              peer.createOffer().then(offer => peer.setLocalDescription(offer));
            } catch (error) { window.state.ice.push('error ' + error.message); }
            """.Replace("\r\n", "\n"));
        const string reading = "# 読書記録\n\n- [ ] 砂の本 🌊\n- [x] 既読の本\n";
        await vault.Save(new Note(data, reading, ""));
        var home = current!.Path;
        await Refresh();
        var listed = (IEnumerable<Row>)FileList.ItemsSource;
        check(sources.Contains(entry) && listed.Any(row => row.Path == "読書/本棚" && row.IsFolder) &&
            listed.Any(row => row is { Path: entry, Source: true, Title: "index.html" }) &&
            !files.Any(IsSource), "File tree lists HTML apps and their sources beside the notes");

        var clock = System.Diagnostics.Stopwatch.StartNew();
        long idle = BenchMemory.Tree(host).WorkingSet;
        await OpenSheet(entry);
        var page = sheet!;
        Task Shown() => PageShown(page);
        Task<string> Eval(string script) => PageEval(page, script);
        await Shown();
        long firstDisplay = clock.ElapsedMilliseconds;
        check(sheetVisible && !page.Running && page.App is { Scripts: true, Granted: false, CanGrant: true } &&
            AppRun.Visibility == Visibility.Visible && AppNote.Visibility == Visibility.Collapsed &&
            NoteArea.Visibility == Visibility.Collapsed && page.App.Blocked.Length > 0 &&
            session.Tabs.Contains(entry) && current!.Path == home,
            "HTML opens in its own tab as a static page and offers to run this version");
        check(await Eval("document.title") == "本棚 📚" && await Eval("document.getElementById('h').textContent") == "未読の本 🌸" &&
            await Eval("getComputedStyle(document.body).color") == "rgb(1, 2, 3)" &&
            await Eval("document.getElementById('pic').naturalWidth") == "1" && await Eval("typeof window.sanukite") == "undefined",
            "Static page shows Japanese, emoji, relative CSS and image while no script of the page runs");

        await ToggleSheet();
        string expected = markup.Replace("\r\n", "\n");
        check(page.ShowSource && SourceText() == expected && !page.Dirty && page.View != null &&
            SourceEditor.Visibility == Visibility.Visible && ModeLabel.Text == "ソース",
            "Source view shows the original text in a native editor");
        CheckNames("The source of an HTML app", this, check, "ソース", Tr("View mode: ") + "ソース");
        int caret = expected.IndexOf("未読の本", StringComparison.Ordinal);
        SourceEditor.Select(caret, 4);
        await ToggleSheet();
        await ToggleSheet();
        check(page.ShowSource && SourceEditor.SelectionStart == caret && SourceEditor.SelectionLength == 4 &&
            File.ReadAllBytes(Path.Combine(app, "index.html")).AsSpan().SequenceEqual(original),
            "Switching between display and source keeps the selection and leaves the file untouched");
        SourceEditor.SelectedText = "積ん読";
        await Until(() => Task.FromResult(page.Dirty), "dirty source");
        // A repeated key sends the command again before the first save has returned.
        var repeated = SaveSource();
        await SaveSource();
        await repeated;
        byte[] written = File.ReadAllBytes(Path.Combine(app, "index.html"));
        check(!page.Dirty && page.Stale && page.View == null && written.AsSpan().StartsWith(original.AsSpan(0, 3)) &&
            Encoding.UTF8.GetString(written.AsSpan(3)) == markup.Replace("未読の本", "積ん読"),
            "Saving the source keeps the byte order mark and CRLF and ends the displayed page");
        var earlier = await vault.Call<Revision[]>("history", new() { ["path"] = entry });
        check(earlier.Length == 1 && earlier[0].Text == expected, "The replaced source stays in the history of the file");
        await ToggleSheet();
        await Shown();
        check(!page.ShowSource && !page.Running && await Eval("document.getElementById('h').textContent") == "積ん読 🌸",
            "Display returns with the saved source");

        // The confirmation dialog is the only caller of Grant in the app.
        await Grant(page);
        await Shown();
        await Until(async () => await Eval("document.title") == "ran" && await Eval("window.state.net") != "pending", "page script");
        check(page.Running && AppStop.Visibility == Visibility.Visible && AppNote.Visibility == Visibility.Visible &&
            await Eval("typeof sanukite.readNote") == "function" && await Eval("Object.keys(sanukite).sort().join()") == "onEvent,pickNote,proposeEdit,readNote",
            "A granted version runs its scripts and gets the note bridge only");
        await Until(async () => await Eval("window.state.denied || ''") != "", "refused read");
        check((await Eval("window.state.denied")).Contains("ノート"), "A page cannot read a note the person did not choose");
        await Eval($"location.href = 'http://127.0.0.1:{port}/leave'; 1");
        await Eval($"var f = document.createElement('iframe'); f.src = 'http://127.0.0.1:{port}/frame'; document.body.append(f); 1");
        await Task.Delay(700);
        await Until(async () => await Eval("window.state.ice.length") != "0", "WebRTC gathering completed", 10);
        string ice = await Eval("JSON.stringify(window.state.ice)");
        check(await Eval("window.state.net") == "rejected,rejected,rejected,rejected" && await Eval("window.state.opened") == "null" &&
            await Eval("location.host") == page.Host && await Eval("window.state.own") == "postMessage('alive');" &&
            await Eval("window.state.worker") == "blocked" && await Eval("window.state.service") == "blocked",
            "Fetch, image, WebSocket, XHR, beacon, popup, frame and navigation stay inside the page, its own files load, and no worker starts"
            + (reached.IsEmpty ? "" : $" ({await Eval("JSON.stringify(window.state)")})"));
        // WebRTC opens sockets the page-level limits never see. The probe ran before the first script.
        check(isolation is { Result: true } && ice == "[\"end\"]" && reached.IsEmpty,
            "WebRTC gathers no candidate and nothing reaches the network or the proxy" + (reached.IsEmpty ? "" : $" ({string.Join(" | ", reached)}) {ice}"));

        await ShowApp(page, false);
        await Shown();
        check(!page.Running && AppRun.Visibility == Visibility.Visible && (string)AppRun.Content == "再開" &&
            await Eval("document.title") == "本棚 📚" && await Eval("typeof window.state") == "undefined",
            "Stop ends the scripts and leaves a static page");
        clock.Restart();
        await RunApp();
        await Shown();
        await Until(async () => await Eval("document.title") == "ran", "resumed script");
        long resumed = clock.ElapsedMilliseconds;
        check(page.Running, "A granted version starts again without another confirmation");
        clock.Restart();
        string echoed = await Eval("document.body.dataset.probe = 'x'; document.body.dataset.probe");
        long answer = clock.ElapsedMilliseconds;
        var (running, busy) = BenchMemory.Tree(host);

        var chosen = await page.Owner.Call<AppNote>("appPick", new() { ["session"] = page.App!.Session, ["path"] = data });
        Post(page, new JsonObject { ["event"] = "note", ["id"] = chosen.Id, ["name"] = chosen.Name });
        await Until(() => Task.FromResult(page.Waiting.Count == 1), "proposal of the page");
        var proposal = (await vault.Call<Proposal[]>("proposals")).Single(p => p.Source.StartsWith("app/", StringComparison.Ordinal));
        check(chosen.Name == "読書記録" && await Eval("window.state.text") == reading && proposal.Path == data &&
            proposal.After == reading.Replace("- [ ]", "- [x]") && (await vault.Read(data)).Text == reading &&
            SourceLabel(proposal.Source) == "アプリ   " + entry,
            "A running page reads the chosen note and its edit waits as a proposal");
        Outcome[] decided = [];
        await Navigate(async () => { decided = await ProcessChanges([proposal], ReviewAction.Approve); });
        var approved = await vault.Read(data);
        await Until(async () => await Eval("window.state.saved || ''") == approved.Version, "saved event");
        check(decided is [{ Success: true }] && approved.Text == proposal.After && page.Waiting.Count == 0 && sheetVisible,
            "Approval saves the note and tells the page its new version");
        await Navigate(async () => { decided = await ProcessChanges([proposal], ReviewAction.Undo); });
        check(decided is [{ Success: true }] && (await vault.Read(data)).Text == reading, "The approved edit of a page can be undone");

        var view = page.View!;
        await Open(home);
        await Until(() => Task.FromResult(view.CoreWebView2.IsSuspended), "suspended page", 10);
        check(!sheetVisible && sheet == page && NoteArea.Visibility == Visibility.Visible && ModeLabel.Text != "表示",
            "A page behind a note tab is suspended and keeps its tab");
        await OpenSheet(entry);
        check(sheetVisible && page.View == view && !view.CoreWebView2.IsSuspended && await Eval("document.title") == "ran",
            "Returning to the tab resumes the same page");

        File.AppendAllText(Path.Combine(app, "main.js"), "\n// changed elsewhere\n");
        await CheckSheet();
        await Shown();
        check(!page.Running && page.App is { Granted: false } && page.View != view && await Eval("document.title") == "本棚 📚" &&
            (await vault.Call<Proposal[]>("proposals")).Length == 0,
            "Changed code stops the page until this version is granted again");

        await CloseTab(entry);
        check(sheet == null && !sheetVisible && !session.Tabs.Contains(entry) && current!.Path == home &&
            NoteArea.Visibility == Visibility.Visible, "Closing the tab returns to the note");

        // The same link as a note holds it: the core resolves a Markdown link against the folder of the note.
        var inline = (await vault.Parse("[本棚](本棚/index.html)\n", data)).Links;
        check(inline is [{ Target: "./読書/本棚/index.html" }], "The core reports a Markdown link to a page as its path from the Vault root");
        await Follow(inline[0].Target);
        check(sheet is { File.Path: entry } && sheetVisible, "A Markdown link of a note opens the HTML app");
        await CloseTab(entry);
        check(sheet == null && current!.Path == home, "The app opened from a link closes like any other tab");
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_EXAMPLE") is { Length: > 0 } example)
            await CheckExample(folder, example, check);
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_CLI") is { Length: > 0 } cli)
            await CheckAgent(folder, cli, check);
        if (Environment.GetEnvironmentVariable("SANUKITE_SMOKE_AGENTS") is { Length: > 0 } agents)
            await CheckAssistant(folder, agents, check);
        await Until(() => Task.FromResult(!Children().Any(name => name.Contains("webview", StringComparison.OrdinalIgnoreCase))),
            "web view processes exit", 20);
        long after = BenchMemory.Tree(host).WorkingSet;
        check(echoed == "x" && running > 1, $"Measured: first HTML display {firstDisplay} ms, restart with scripts {resumed} ms, " +
            $"script round trip {answer} ms, {running} processes and {(busy - idle) / 1048576} MiB more while a page runs, " +
            $"{(after - idle) / 1048576.0:F1} MiB more after closing the tab");
        check(reached.IsEmpty, "Closing the tab ends every web view process, with no connection attempt at any point"
            + (reached.IsEmpty ? "" : $" ({string.Join(" | ", reached)})"));
        stop.Cancel();
        foreach (var listener in listeners) listener.Dispose();
    }

    // The hand-written example of docs/vault-apps.md, copied into the Vault unchanged.
    private async Task CheckExample(string folder, string example, Action<bool, string> check)
    {
        const string entry = "実例/本棚/index.html", data = "実例/読書記録.md";
        foreach (string file in Directory.EnumerateFiles(example, "*", SearchOption.AllDirectories))
        {
            string target = Path.Combine(folder, "実例", Path.GetRelativePath(example, file));
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.Copy(file, target);
        }
        byte[] code = File.ReadAllBytes(Path.Combine(folder, "実例", "本棚", "main.js"));
        // A checkout on Windows may give the note CRLF. The core hands its text out with LF and
        // writes the line endings of the file back, so the test holds both forms.
        string stored = File.ReadAllText(Path.Combine(folder, data)), reading = stored.Replace("\r\n", "\n");
        static string Marked(string text) => text.Replace("- [ ] 銀河鉄道の夜", "- [x] 銀河鉄道の夜");
        await Refresh();
        await OpenSheet(entry);
        var page = sheet!;
        Task<string> Eval(string script) => PageEval(page, script);
        await PageShown(page);
        check(page.App is { Scripts: true, Granted: false, Missing.Length: 0, Blocked.Length: 0, Files.Length: 3 } &&
            await Eval("document.querySelector('h1').textContent") == "本棚" && await Eval("document.getElementById('choose').hidden") == "true" &&
            (await Eval("document.getElementById('status').textContent")).Contains("スクリプトを実行すると"),
            "The reading example opens as a static page that says what running it adds");
        await Grant(page);
        await PageShown(page);
        await Until(async () => await Eval("document.documentElement.dataset.ready || ''") == "1", "example script");
        var chosen = await page.Owner.Call<AppNote>("appPick", new() { ["session"] = page.App!.Session, ["path"] = data });
        Post(page, new JsonObject { ["event"] = "note", ["id"] = chosen.Id, ["name"] = chosen.Name });
        await Until(async () => await Eval("document.documentElement.dataset.books || ''") == "4", "books of the example");
        string Titles(string list) => $"[...document.querySelectorAll('{list}')].map(item => item.textContent).join('|')";
        check(await Eval(Titles("#shelf .title")) == "砂の女|銀河鉄道の夜|檸檬 🍋" && await Eval(Titles("#done li")) == "吾輩は猫である",
            "The example lists unread books as cards and finished books below");

        await Eval("document.querySelectorAll('#shelf button')[1].click(); 1");
        await Until(() => Task.FromResult(page.Waiting.Count == 1), "proposal of the example");
        var proposal = (await vault.Call<Proposal[]>("proposals")).Single(p => p.Source.StartsWith("app/", StringComparison.Ordinal));
        check(proposal.Path == data && proposal.Before == reading && proposal.After == Marked(reading) &&
            File.ReadAllText(Path.Combine(folder, data)) == stored &&
            await Eval("[...document.querySelectorAll('#shelf button')].map(b => b.textContent + (b.disabled ? '-' : '+')).join('|')") == "読了-|確認待ち-|読了-",
            "Marking a book as read proposes one changed checkbox and writes nothing");
        Outcome[] decided = [];
        await Navigate(async () => { decided = await ProcessChanges([proposal], ReviewAction.Approve); });
        await Until(async () => await Eval(Titles("#done li")) == "銀河鉄道の夜|吾輩は猫である", "saved book");
        check(decided is [{ Success: true }] && File.ReadAllText(Path.Combine(folder, data)) == Marked(stored) &&
            await Eval(Titles("#shelf .title")) == "砂の女|檸檬 🍋" &&
            await Eval("[...document.querySelectorAll('#shelf button')].every(b => !b.disabled)") == "true",
            "Approval saves the Markdown and the example shows the book as read");

        await Eval("document.querySelectorAll('#shelf button')[0].click(); 1");
        await Until(() => Task.FromResult(page.Waiting.Count == 1), "second proposal of the example");
        var second = (await vault.Call<Proposal[]>("proposals")).Single(p => p.Source.StartsWith("app/", StringComparison.Ordinal));
        await Navigate(async () => { decided = await ProcessChanges([second], ReviewAction.Reject); });
        await Until(async () => (await Eval("document.getElementById('status').textContent")).Contains("却下"), "rejected book");
        check(decided is [{ Success: true }] && File.ReadAllText(Path.Combine(folder, data)) == Marked(stored) &&
            await Eval(Titles("#shelf .title")) == "砂の女|檸檬 🍋" &&
            await Eval("[...document.querySelectorAll('#shelf button')].every(b => !b.disabled && b.textContent === '読了')") == "true",
            "A rejected proposal leaves the note unchanged and the card returns");

        // The note changes in the editor while the page still shows the earlier text.
        var edited = await vault.Read(data);
        await vault.Save(edited with { Text = edited.Text + "- [ ] 山月記\n" });
        await Eval("document.querySelectorAll('#shelf button')[0].click(); 1");
        await Until(async () => await Eval("document.documentElement.dataset.books || ''") == "5", "reloaded books");
        check(page.Waiting.Count == 0 && (await vault.Call<Proposal[]>("proposals")).Length == 0 &&
            await Eval(Titles("#shelf .title")) == "砂の女|檸檬 🍋|山月記",
            "An edit made elsewhere refuses the stale proposal and the example reloads the note");
        check(File.ReadAllBytes(Path.Combine(folder, "実例", "本棚", "main.js")).AsSpan().SequenceEqual(code),
            "Running the example changes none of its files");
        await CloseTab(entry);
    }

    // The AI pane asks a fixture command for an app. Only that folder is searched for a CLI, so no
    // installed assistant starts and no prompt leaves the machine.
    private async Task CheckAssistant(string folder, string agents, Action<bool, string> check)
    {
        const string entry = "生成/本棚/index.html", script = "生成/本棚/main.js";
        string Disk(string path) => Path.Combine(folder, path.Replace('/', Path.DirectorySeparatorChar));
        string search = Environment.GetEnvironmentVariable("PATH") ?? "";
        Environment.SetEnvironmentVariable("PATH", agents);
        Environment.SetEnvironmentVariable("SANUKITE_FIXTURE_FOLDER", Path.GetFileName(folder));
        try
        {
            ConfigureAgent();
            await ClearChat();
            AppRequest.IsChecked = true;
            await StartPrompt(vault, "依頼アプリ");
            await Until(() => Task.FromResult(activeTask == null && finished != null), "answer of the assistant");
            var buttons = Messages.Children.OfType<Button>().Select(button => button.Content as string ?? "").ToArray();
            check(AgentProvider.SelectedIndex == 0 && answer!.Text.Contains("FILE: " + entry) && buttons.Any(label => label.StartsWith("ファイルを確認（2件）")),
                "An app request to the assistant ends with a button that reviews the two files of the answer");
            var offered = await OfferFiles(finished!);
            check(offered.Select(p => p.Path).SequenceEqual([entry, script]) && offered.All(p => p is { Source: "codex", Version: "", Before: "" }) &&
                offered[1].After == "const fence = '```';\n" && !File.Exists(Disk(entry)) && !File.Exists(Disk(script)),
                "The files of the answer wait as proposals and nothing is written");
            Outcome[] decided = [];
            await Navigate(async () => { decided = await ProcessChanges(offered, ReviewAction.Approve); });
            check(decided.Length == 2 && decided.All(d => d.Success) && File.ReadAllText(Disk(script)) == offered[1].After &&
                File.ReadAllText(Disk(entry)) == offered[0].After, "Approval saves the files of the answer as they were shown");
            await Navigate(async () => { decided = await ProcessChanges(offered.AsEnumerable().Reverse().ToArray(), ReviewAction.Undo); });
            check(decided.All(d => d.Success) && !File.Exists(Disk(entry)) && !File.Exists(Disk(script)), "Taking back the approval removes them");
        }
        finally
        {
            Environment.SetEnvironmentVariable("PATH", search);
            AppRequest.IsChecked = false;
            await ClearChat();
        }
    }

    // What an agent sends through the local MCP process, one tool call per line.
    private static async Task<JsonNode[]> Agent(string cli, string folder, params (string Tool, JsonObject Arguments)[] calls)
    {
        var start = new System.Diagnostics.ProcessStartInfo(cli)
        {
            RedirectStandardInput = true, RedirectStandardOutput = true, UseShellExecute = false, CreateNoWindow = true,
            StandardInputEncoding = new UTF8Encoding(false), StandardOutputEncoding = Encoding.UTF8
        };
        foreach (string argument in (string[])["mcp", "--vault", folder, "--allow-proposals"]) start.ArgumentList.Add(argument);
        using var process = System.Diagnostics.Process.Start(start)!;
        var first = new JsonObject { ["protocolVersion"] = "2025-11-25" };
        await process.StandardInput.WriteLineAsync(new JsonObject
            { ["jsonrpc"] = "2.0", ["id"] = 0, ["method"] = "initialize", ["params"] = first }.ToJsonString());
        for (int index = 0; index < calls.Length; index++)
        {
            var call = new JsonObject { ["name"] = calls[index].Tool, ["arguments"] = calls[index].Arguments };
            await process.StandardInput.WriteLineAsync(new JsonObject
                { ["jsonrpc"] = "2.0", ["id"] = index + 1, ["method"] = "tools/call", ["params"] = call }.ToJsonString());
        }
        process.StandardInput.Close();
        string output = await process.StandardOutput.ReadToEndAsync();
        await process.WaitForExitAsync();
        return output.Split('\n', StringSplitOptions.RemoveEmptyEntries).Skip(1).Select(line => JsonNode.Parse(line)!["result"]!).ToArray();
    }

    // Code written by an agent: every file waits for the review a note edit goes through, and
    // approved code is displayed without scripts until the person grants that version.
    private async Task CheckAgent(string folder, string cli, Action<bool, string> check)
    {
        const string entry = "生成/本棚/index.html", script = "生成/本棚/main.js";
        const string html = "<!doctype html>\n<meta charset=\"utf-8\">\n<h1>生成した本棚 🤖</h1>\n<script src=\"main.js\"></script>\n";
        const string code = "document.title = '初版';\n", revised = "document.title = '改訂';\n";
        string Disk(string path) => Path.Combine(folder, path.Replace('/', Path.DirectorySeparatorChar));
        async Task<Proposal[]> Offered() => (await vault.Call<Proposal[]>("proposals")).Where(p => p.Source == "MCP")
            .OrderBy(p => p.Path, StringComparer.Ordinal).ToArray();
        bool Fine(JsonNode reply) => reply["isError"]!.GetValue<bool>() == false;

        var replies = await Agent(cli, folder, ("app_guide", new()),
            ("propose_source", new() { ["path"] = entry, ["version"] = "", ["text"] = html }),
            ("propose_source", new() { ["path"] = script, ["version"] = "", ["text"] = code }),
            ("propose_source", new() { ["path"] = "生成/../外.js", ["version"] = "", ["text"] = code }));
        var offered = await Offered();
        check(replies.Length == 4 && replies.Take(3).All(Fine) && !Fine(replies[3]) &&
            replies[0]["content"]![0]!["text"]!.GetValue<string>().Contains("proposeEdit") &&
            offered.Select(p => p.Path).SequenceEqual([entry, script]) && offered.All(p => p.Version == "" && p.Before == "") &&
            !Directory.Exists(Disk("生成")), "An agent reads the app rules and proposes two new files through MCP, and nothing is written");

        Outcome[] decided = [];
        await Navigate(async () => { decided = await ProcessChanges(offered, ReviewAction.Approve); });
        check(decided.Length == 2 && decided.All(d => d.Success) && File.ReadAllText(Disk(entry)) == html &&
            File.ReadAllText(Disk(script)) == code, "Approval writes the proposed files as they were shown");
        await Refresh();
        await OpenSheet(entry);
        var page = sheet!;
        await PageShown(page);
        check(page.App is { Scripts: true, Granted: false, Files.Length: 2 } && !page.Running &&
            await PageEval(page, "document.querySelector('h1').textContent") == "生成した本棚 🤖" &&
            await PageEval(page, "document.title") != "初版",
            "Approved code opens as a static page and waits for its own grant");
        await Grant(page);
        await PageShown(page);
        await Until(async () => await PageEval(page, "document.title") == "初版", "generated script");

        var running = await vault.Call<Note>("sourceRead", new() { ["path"] = script });
        replies = await Agent(cli, folder, ("read_source", new() { ["path"] = script }),
            ("propose_source", new() { ["path"] = script, ["version"] = running.Version, ["text"] = revised }));
        offered = await Offered();
        check(replies.Length == 2 && replies.All(Fine) && replies[0]["content"]![0]!["text"]!.GetValue<string>().Contains(running.Version) &&
            offered is [{ Path: script, Before: code, After: revised }] && File.ReadAllText(Disk(script)) == code && page.Running,
            "A proposed revision leaves the granted page running on the approved code");
        await Navigate(async () => { decided = await ProcessChanges(offered, ReviewAction.Approve); });
        await Until(() => Task.FromResult(!page.Running && !page.Starting && page.App is { Granted: false }), "revised code stops the page");
        await PageShown(page);
        check(decided is [{ Success: true }] && File.ReadAllText(Disk(script)) == revised &&
            await PageEval(page, "document.title") is not ("初版" or "改訂"),
            "An approved revision stops the page until that version is granted");

        await CloseTab(entry);
        // Newest first, the order of the approval history: the revision, then the two created files.
        var applied = (await vault.Call<Proposal[]>("appliedProposals")).Where(p => p.Source == "MCP").ToArray();
        await Navigate(async () => { decided = await ProcessChanges(applied, ReviewAction.Undo); });
        check(applied.Length == 3 && decided.Length == 3 && decided.All(d => d.Success) && !File.Exists(Disk(entry)) &&
            !File.Exists(Disk(script)) && !(await vault.Call<string[]>("sourceList")).Any(path => path.StartsWith("生成/", StringComparison.Ordinal)),
            "Taking back the approvals restores the earlier code and removes the created files");
    }
}
