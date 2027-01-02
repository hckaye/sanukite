using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization.Metadata;
using Microsoft.UI.Xaml;

namespace Sanukite.Desktop;

internal record Note(string Path, string Text, string Version);
internal record Revision(string Id, string Path, string Text, string Version, long? Until = null);
// The snippet is the lead, the words that were found and the tail, without Markdown.
internal record Match(string Path, string Snippet, int? MatchStart = null, int? MatchEnd = null, string? MatchText = null,
    string Lead = "", string Name = "", string Tail = "")
{
    internal (int Start, int Length)? Selection(string text)
    {
        if (MatchText is not { Length: >0 } hit || MatchStart is not int start ||
            MatchEnd is not int end || start < 0 || end <= start) return null;
        // The note may have been edited since the search was started.
        var bytes = Encoding.UTF8.GetBytes(text);
        if (end > bytes.Length || !bytes.AsSpan(start, end-start).SequenceEqual(Encoding.UTF8.GetBytes(hit))) return null;
        return (Encoding.UTF8.GetCharCount(bytes, 0, start), hit.Length);
    }
}
internal record TagCount(string Tag, int Count);
internal record TagOffer(string Typed, TagCount[] Tags);
internal record NoteAlias(string Path, string Title);
internal record NoteProperty(string Name, string Kind, string Value, bool Editable);
internal record NoteOptions(string DailyFolder, string DailyTemplate, string TemplateFolder, string DateFormat);
internal record GraphNode(string Path, string Label, double X, double Y, int Degree);
internal record GraphEdge(int Source, int Target);
internal record LinkGraph(GraphNode[] Nodes, GraphEdge[] Edges, bool Truncated);
internal record MatchPage(Match[] Items, string? Next);
// Sentences of other notes around their links to the open note, and how many notes there are.
internal record MentionPage(Match[] Items, string? Next, int Notes);
internal record NoteEmbed(string Target, string Path, string Text, bool Truncated);
internal record Span(string Kind, int Start, int End);
// Title is the source, for a link to the heading. Plain has no Markdown, for the outline.
internal record Heading(string Title, int Level, int Start, string Plain = "");
internal record Link(string Target, int Start, int End);
// An address of the web or of mail, for the browser or the mail program of the system.
internal record WebLink(string Address, int Start, int End);
internal record Part(int Start, int End);
internal record Cell(string Text, string? Target, int Start, int End, CellPiece[]? Pieces = null);
// A part of a cell with a look or a link of its own. Only cells with such a part have pieces.
internal record CellPiece(string Text, string[] Look, string? Target = null, string? Web = null);
internal record Table(int Start, int End, string[] Align, Cell[][] Rows);
internal record FormulaPicture(byte[] Png, double Width, double Height, double Depth, double Whole);
// Alone: nothing else stands on its lines. Heading: the level of the heading around it, or 0.
internal record Formula(int Start, int End, bool Display, bool Alone, int Heading, string Tex);
// The body of a callout that can be folded, as whole lines. Closed ones begin folded.
internal record Fold(int Start, int End, bool Closed);
// A picture, a file or a note that stands in the text, and the part of the source that names it.
internal record Embed(int Start, int End, Part Name);
// The name of a character, such as "&amp;", and the character that it stands for.
internal record Entity(int Start, int End, string Text);
internal record Parsed(Span[] Spans, Heading[] Headings, Link[] Links, Part[] Hidden, Table[] Tables, Formula[] Math, WebLink[] Web,
    Part[] Comments, Fold[] Folds, Embed[] Embeds, Entity[] Entities)
{

    // Everything the reading view draws. Spans keeps only the styles inside a line, for live preview.
    [System.Text.Json.Serialization.JsonIgnore]
    public Span[] Layout { get; init; } = [];
    internal static bool Inline(Span span) => span.Kind is not
        ("bullet" or "number" or "rule" or "block" or "footnote" or "continued" or "properties" or "property") &&
        !span.Kind.StartsWith("item") && !span.Kind.StartsWith("code-") && !span.Kind.StartsWith("callout-");

    // One stable conversion per parse, before the result reaches the dispatcher.
    // A heading, its emphasis and its links can overlap and share byte boundaries.
    internal Parsed ForEditor(string text)
    {
        if (Spans.Length + Headings.Length + Links.Length + Hidden.Length + Tables.Length + Math.Length + Entities.Length == 0) return this;
        var map = new TextMap(text);
        var ordered = Spans.OrderBy(s => s.Start).ToArray();
        for (int i = 0; i < ordered.Length; ++i)
        {
            var s = ordered[i];
            ordered[i] = s with { Start = map.CharAt(s.Start), End = map.CharAt(s.End) };
        }
        for (int i = 0; i < Headings.Length; ++i)
            Headings[i] = Headings[i] with { Start = map.CharAt(Headings[i].Start) };
        for (int i = 0; i < Links.Length; ++i)
        {
            var link = Links[i];
            Links[i] = link with { Start = map.CharAt(link.Start), End = map.CharAt(link.End) };
        }
        for (int i = 0; i < Hidden.Length; ++i)
            Hidden[i] = new(map.CharAt(Hidden[i].Start), map.CharAt(Hidden[i].End));
        for (int i = 0; i < Tables.Length; ++i)
        {
            Tables[i] = Tables[i] with { Start = map.CharAt(Tables[i].Start), End = map.CharAt(Tables[i].End) };
            foreach (var row in Tables[i].Rows)
                for (int x = 0; x < row.Length; ++x)
                    row[x] = row[x] with { Start = map.CharAt(row[x].Start), End = map.CharAt(row[x].End) };
        }
        for (int i = 0; i < Web.Length; ++i)
            Web[i] = Web[i] with { Start = map.CharAt(Web[i].Start), End = map.CharAt(Web[i].End) };
        for (int i = 0; i < Math.Length; ++i)
            Math[i] = Math[i] with { Start = map.CharAt(Math[i].Start), End = map.CharAt(Math[i].End) };
        for (int i = 0; i < Comments.Length; ++i)
            Comments[i] = new(map.CharAt(Comments[i].Start), map.CharAt(Comments[i].End));
        for (int i = 0; i < Folds.Length; ++i)
            Folds[i] = Folds[i] with { Start = map.CharAt(Folds[i].Start), End = map.CharAt(Folds[i].End) };
        for (int i = 0; i < Embeds.Length; ++i)
        {
            var (start, end, name) = Embeds[i];
            Embeds[i] = new(map.CharAt(start), map.CharAt(end), new(map.CharAt(name.Start), map.CharAt(name.End)));
        }
        for (int i = 0; i < Entities.Length; ++i)
            Entities[i] = Entities[i] with { Start = map.CharAt(Entities[i].Start), End = map.CharAt(Entities[i].End) };
        // The properties at the top of a note are no code.
        if (ordered.FirstOrDefault(s => s.Kind == "properties") is { } top)
            ordered = [.. ordered.Where(s => s.Kind is not ("block" or "code") || s.Start != top.Start)];
        return this with { Spans = ordered.Where(Inline).ToArray(), Layout = ordered };
    }

    // Inline formatting needs only spans contained by the viewport.
    public IEnumerable<Span> Within(int start, int end)
    {
        int left = 0, right = Spans.Length;
        while (left < right)
        {
            int mid = left + (right - left) / 2;
            if (Spans[mid].Start < start) left = mid + 1;
            else right = mid;
        }
        for (int i = left; i < Spans.Length && Spans[i].Start < end; ++i)
            if (Spans[i].End <= end) yield return Spans[i];
    }
}
internal record Proposal(string Id, string Path, string Before, string After, string Source, string Version);
internal record CommandInfo(string Id, string Title);
internal record Plugin(string Id, string Hash, CommandInfo[] Commands, string[] Permissions);
internal record Pairing(string Credentials, string Vault, string? Origin);
internal record Authorization(string Url, string Pending,
    [property: System.Text.Json.Serialization.JsonPropertyName("user_code")] string? UserCode, int? Interval);
internal record UpdatedKey(string Credentials);
internal record SyncResult(int Pending, int Conflicts, int Drafts, int Sent, int Received, bool Review, bool Linked = false, int Held = 0);
internal record SyncPreview(string Token, int LocalCount, long LocalBytes, int RemoteCount, long RemoteBytes,
    int Overlap, string[] Samples, string Action);
internal record SyncItem(string Path, string Operation, long Bytes, string Reason, string? Note = null);
internal record SyncDetails(bool Review, int Pending, int Conflicts, SyncItem[] Items, int Total, int Missing = 0, Outside? Outside = null);
internal record OutsideItem(string Path, string Note);
internal record Outside(int Total, string Title, string Summary, string About, OutsideItem[] Items);
internal record Conflict(string Id, string Path, string? Local, string? Remote, string[] Choices, Comparison? Compare = null);
internal record ComparedLine(string Kind, string Text);
internal record Comparison(string Summary, ComparedLine[] Rows, string? Legend = null);
internal record KeptAll(int Kept, int Left, string? Note = null);
internal record AgentList(bool Codex, bool Claude, bool Gemini);
internal record AgentOptions(string[] Models, string[] Efforts);
internal record Reading(string Text, bool Closed, bool Success, string Session, string[]? Files = null);
internal record EraseNotice(string Warning);
internal record Erased(bool Complete, string? Note = null);
internal record ResourceId(string Id);
internal record Attached(string Path);
internal record Candidate(string Insert, string Label, string Detail, string Kind);
// The version is there when it is asked for.
internal record AttachmentFile(string Path, string Type, long Size, string File, string? Version = null);
// A note that was deleted, or an attachment, which has a size in place of a text.
internal record Missing(string Path, string? Text, string Version, long Size = 0);

public sealed record Row(string Path, string Title, string Detail = "", int Depth = 0,
    bool IsFolder = false, bool Closed = false, bool Source = false, bool Bookmarked = false)
{
    internal Match? SearchMatch { get; init; }
    // The folder of a result, and its text around the words that were found.
    public string Place { get; init; } = "";
    public string Lead { get; init; } = "";
    public string Found { get; init; } = "";
    public string Tail { get; init; } = "";
    // The line that tells how many attachments a folder has, when it has nothing else and the list
    // leaves them out. Its path is one that no file has.
    public bool Unlisted { get; init; }
    public const string UnlistedName = "/\u0002";
    public bool Attachment => !IsFolder && !Source && !Unlisted && !Path.EndsWith(".md", StringComparison.OrdinalIgnoreCase);
    public bool Editable => !Source && !Unlisted;
    public string Glyph => Bookmarked ? "\uE735" : Attachment && Workspace.IsPicture(Path) ? "\uE8B9" : Attachment || Unlisted ? "\uE723" : IsFolder ? (Closed ? "\uE76C" : "\uE70D") : Source ? "\uE943" : "\uE8A5";
    // The whole place of an entry. A note is called by its name.
    public string Hint => Unlisted ? Tr("Show attachments") : !IsFolder && !Source && !Attachment ? Path[..^3] : Path;
    public Thickness Indent => new(Math.Min(80, Depth * 14), 0, 0, 0);
    public Visibility Details => Detail.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
    // The name of the row for a screen reader.
    public override string ToString() => IsFolder ? $"{Title}  {(Closed ? Tr("Collapsed folder") : Tr("Expanded folder"))}"
        : string.Join("  ", new[] { Title, Place.Trim(), Detail, Unlisted ? Tr("Show attachments") : "" }.Where(part => part.Length > 0));
}

internal sealed class Vault(string root)
{
    [DllImport("sanukite.dll", CallingConvention = CallingConvention.Cdecl, ExactSpelling = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.AssemblyDirectory)]
    private static extern IntPtr sanukite_call([MarshalAs(UnmanagedType.LPUTF8Str)] string request);

    [DllImport("sanukite.dll", CallingConvention = CallingConvention.Cdecl, ExactSpelling = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.AssemblyDirectory)]
    private static extern void sanukite_free(IntPtr result);

    public string Root { get; } = Path.GetFullPath(root);
    public string Name => IsOfflineFolder ? Tr("Offline notes") : new DirectoryInfo(Root).Name;
    public static string OfflineFolder => Path.Combine(Preferences.Home, "オフラインメモ");
    public bool IsOfflineFolder => Root.Equals(OfflineFolder, StringComparison.OrdinalIgnoreCase);

    // A provider-backed path may block even in Directory.Exists. Probe it on
    // the pool and never let a late read change the active editor by itself.
    // When only the last note is gone, a tab beside it opens in its place, or else the first note.
    public Task<Note?> FirstNote(VaultSession? last, bool create = false)
    {
        string? active = last?.Active;
        string[] tabs = last == null ? [] : [.. last.Tabs];
        return Task.Run(async () =>
        {
            if (create) Directory.CreateDirectory(Root);
            else if (!Directory.Exists(Root)) throw new DirectoryNotFoundException(Tr("Folder not found: {0}", Root));
            if (active == null) return null;
            bool There(string path) => File.Exists(Path.Combine(Root, path));
            async Task<Note?> Opened(string path)
            {
                try { return await Read(path); }
                catch (IOException problem) when (There(path)) { throw new UnreadableException(path, problem); }
            }
            try { return await Opened(active); }
            catch (IOException) when (!There(active)) { }
            int index = Array.IndexOf(tabs, active);
            var beside = tabs.Skip(index + 1).Concat(tabs.Take(Math.Max(0, index)).Reverse())
                .FirstOrDefault(tab => tab.EndsWith(".md", StringComparison.OrdinalIgnoreCase) && There(tab));
            beside ??= (await Call<string[]>("list")).FirstOrDefault();
            return beside == null ? null : await Opened(beside);
        });
    }

    // Move JSON serialization, FFI, disk and network requests off the dispatcher.
    // Every result is owned by Rust until copied and released with sanukite_free.
    public Task<T> Call<T>(string op, JsonObject? fields = null, CancellationToken cancel = default) =>
        Task.Run(() =>
        {
            var payload = fields ?? new JsonObject();
            payload["op"] = op;
            payload["root"] = Root;
            payload["language"] = UiText.Language;
            if (Workspace.IsSmoke && Environment.GetCommandLineArgs() is [_, "--smoke", "--startup", _])
                payload["stateDir"] = Path.Combine(Directory.GetParent(Root)!.FullName, "state");
            cancel.ThrowIfCancellationRequested();
            return Request<T>(payload);
        }, cancel);

    internal static T Request<T>(JsonObject payload)
    {
            var result = sanukite_call(payload.ToJsonString());
            if (result == IntPtr.Zero) throw new IOException(Tr("The editor did not respond."));
            try
            {
                using var json = JsonDocument.Parse(Marshal.PtrToStringUTF8(result)!);
                var reply = json.RootElement;
                if (!reply.GetProperty("ok").GetBoolean())
                {
                    var reason = reply.GetProperty("error").GetString();
                    if (reply.TryGetProperty("code", out var code) && code.GetString() == "unauthorized")
                        throw new UnauthorizedAccessException(reason);
                    // The core tells a lost connection or a busy server from a failure that waits for the user.
                    if (code.ValueKind == JsonValueKind.String && code.GetString() == "temporary")
                        throw new TemporaryException(reason);
                    throw new IOException(reason);
                }
                var info = (JsonTypeInfo<T>?)WireJson.Default.GetTypeInfo(typeof(T))
                    ?? throw new InvalidOperationException($"Unknown response for {payload["op"]}");
                return reply.GetProperty("data").Deserialize(info)!;
            }
            finally { sanukite_free(result); }
    }

    public Task Run(string op, JsonObject? fields = null) => Call<JsonElement>(op, fields);
    public Task<Note> Read(string path) => Call<Note>("read", new() { ["path"] = path });
    /// <summary>Whether the folder shows its files and this one is not among them.</summary>
    public async Task<bool> Lacks(string path) => (await Lacking([path])).Length > 0;
    public Task<string[]> Lacking(string[] paths) => Task.Run(() => Directory.Exists(Root) && Directory.EnumerateFileSystemEntries(Root).Any()
        ? paths.Where(path => !File.Exists(Path.Combine(Root, path))).ToArray() : []);
    /// <summary>Where another program put a note that is away, its own path when it is there again, or null. The
    /// core looks for what the note said last here, and then for what its index knows of it.</summary>
    public async Task<string?> Moved(string path, Note? last)
    {
        if (!path.EndsWith(".md", StringComparison.OrdinalIgnoreCase)) return null;
        string? to = last == null ? null : (await Call<JsonElement>("moved", new()
            { ["path"] = path, ["version"] = last.Version, ["text"] = last.Text })).GetString();
        // It can have changed since it was read here, or nobody has read it.
        to ??= (await Call<JsonElement>("moved", new() { ["path"] = path, ["version"] = "" })).GetString();
        // A file that is no note any more is as good as gone.
        return to?.EndsWith(".md", StringComparison.OrdinalIgnoreCase) == true ? to : null;
    }
    // The file a proposal changes: a note, or a source file that may not exist yet.
    public Task<Note> Target(string path) => Call<Note>("proposalTarget", new() { ["path"] = path });
    public async Task<string> InviteOrigin(string invite) =>
        (await Call<JsonElement>("inspectInvite", new() { ["invite"] = invite })).GetProperty("origin").GetString()!;
    // Keeps a note without a name. The reply has no version until the first line names the file.
    public Task<Note> SaveNew(Note note, bool finished = true) =>
        Call<Note>("saveNew", new() { ["path"] = note.Path, ["text"] = note.Text, ["finished"] = finished });
    public Task<Note> Save(Note note) => Call<Note>("save", new() { ["path"] = note.Path, ["text"] = note.Text, ["version"] = note.Version });
    public async Task<Parsed> Parse(string text, string path)
    {
        var result = await Call<Parsed>("parse", new() { ["text"] = text, ["path"] = path }).ConfigureAwait(false);
        return result.ForEditor(text);
    }

    private byte[] Entropy => SHA256.HashData(Encoding.UTF8.GetBytes(Root));
    private string KeyFile => Path.Combine(Preferences.Home, Convert.ToHexString(Entropy) + ".key");

    public string? GetCredentials() => LocalSecret.Read(KeyFile, Entropy);
    public void SetCredentials(string? credentials) => LocalSecret.Write(KeyFile, Entropy, credentials);
}

internal sealed class TemporaryException(string? message) : IOException(message);
// The last note is there, and its folder answers, but it cannot be read.
internal sealed class UnreadableException(string path, Exception reason)
    : IOException($"{Path.GetFileNameWithoutExtension(path)}: {reason.Message}", reason);

internal static class LocalSecret
{
    public static string? Read(string file, byte[] context) => File.Exists(file)
        ? Encoding.UTF8.GetString(ProtectedData.Unprotect(File.ReadAllBytes(file), context, DataProtectionScope.CurrentUser))
        : null;

    public static void Write(string file, byte[] context, string? secret)
    {
        if (secret is null)
        {
            try { File.Delete(file); }
            catch (DirectoryNotFoundException) { }
            return;
        }
        Preferences.Replace(file, ProtectedData.Protect(Encoding.UTF8.GetBytes(secret), context, DataProtectionScope.CurrentUser));
    }
}

internal enum FileOrder { Name, Descending, Modified }

internal sealed class Preferences
{
    // This asks the command line itself. The fields of Workspace need this folder while they get their
    // first values, before IsSmoke has its own.
    public static readonly string Home = Environment.GetCommandLineArgs().Contains("--smoke")
        ? Path.Combine(Path.GetTempPath(), "sanukite-settings-" + Path.GetRandomFileName())
        : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Sanukite", "Desktop");
    internal static readonly string SettingsFile = Path.Combine(Home, "session.json");

    public List<VaultSession> Vaults { get; set; } = [];
    public ElementTheme Theme { get; set; }
    public string Language { get; set; } = "system";
    public string Font { get; set; } = DefaultFont;
    public string CodeFont { get; set; } = DefaultCodeFont;
    public const string DefaultFont = "Yu Gothic UI";
    public const string DefaultCodeFont = "Consolas";
    public bool LimitWidth { get; set; }
    public bool WrapLines { get; set; } = true;
    public string AgentProvider { get; set; } = "codex";
    public Dictionary<string, string> Models { get; set; } = [];
    public Dictionary<string, string> Efforts { get; set; } = [];
    public string ApiEndpoint { get; set; } = "";
    public string ApiProtocol { get; set; } = "chat";
    internal static readonly string ApiKeyFile = Path.Combine(Home, "openai.key");
    private static byte[] ApiContext(string url, string protocol) => SHA256.HashData(Encoding.UTF8.GetBytes($"openai\n{protocol}\n{url}"));
    public bool TryReadApiKey(out string? value)
    {
        try
        {
            value = LocalSecret.Read(ApiKeyFile, ApiContext(ApiEndpoint, ApiProtocol));
            return true;
        }
        catch (Exception ex) when (ex is CryptographicException or IOException or UnauthorizedAccessException)
        {
            value = null;
            return false;
        }
    }
    public static void SaveApiKey(string url, string protocol, string? secret) =>
        LocalSecret.Write(ApiKeyFile, ApiContext(url, protocol), secret);
    public bool SpellCheck { get; set; }
    public bool ShowStats { get; set; } = true;
    public bool ShowTools { get; set; } = true;
    public int TabSize { get; set; } = 4;
    public int AutoSaveDelay { get; set; } = 300;
    public bool ContinueLists { get; set; } = true;
    public bool PasteMarkdown { get; set; } = true;
    public Dictionary<string, KeyChord> KeyBindings { get; set; } = [];
    public FileOrder Order { get; set; }
    public const double DefaultFontSize = 17;
    public double FontSize { get; set; } = DefaultFontSize;
    // 1.5 is the distance that the fonts of Windows give by themselves.
    public const double DefaultLineSpacing = 1.5;
    public double LineSpacing { get; set; } = DefaultLineSpacing;
    public const int DefaultLeftWidth = 244, DefaultRightWidth = 238;
    public int LeftWidth { get; set; } = DefaultLeftWidth;
    public int RightWidth { get; set; } = DefaultRightWidth;
    public WindowPlace? Window { get; set; }
    public bool Left { get; set; } = true;
    public bool Right { get; set; } = true;
    public string Mode { get; set; } = "live";
    public string LastEditingMode { get; set; } = "live";
    // The view that the app starts with. An earlier version kept only the last one in use.
    public string? DefaultView { get; set; }

    private static readonly (string Old, string Now)[] RenamedCommands =
    [
        ("Insert checklist", "Insert task"), ("Open folder", "Open folder…"),
        ("Version history", "Drafts and history"), ("Drafts", "Drafts and history"),
        ("Graph view", "Graph"), ("Insert template", "Insert template…"), ("Split preview", "Split view"),
        ("Recover deleted notes", "Restore deleted notes"), ("Review suggestions", "Suggested changes"), ("JavaScript plugins", "Plugins")
    ];

    public static Preferences Load()
    {
        try
        {
            if (File.Exists(SettingsFile))
            {
                var restored = JsonSerializer.Deserialize(File.ReadAllBytes(SettingsFile), WireJson.Default.Preferences) ?? new();
                restored.KeyBindings ??= [];
                // A command that got another name keeps the keys that someone gave it.
                foreach (var (old, now) in RenamedCommands)
                    if (restored.KeyBindings.Remove(old, out var keys)) restored.KeyBindings.TryAdd(now, keys);
                restored.Mode = restored.DefaultView ??= restored.Mode;
                restored.LineSpacing = Math.Clamp(restored.LineSpacing, 1.3, 2.2);
                return restored;
            }
        }
        catch (Exception e) when (e is IOException or JsonException or UnauthorizedAccessException) { }
        return new() { DefaultView = "live" };
    }
    public VaultSession Select(string root)
    {
        var session = Vaults.FirstOrDefault(v => v.Root == root) ?? new VaultSession { Root = root };
        session.Hidden = false;
        Vaults.Remove(session);
        Vaults.Insert(0, session);
        return session;
    }
    /// A folder that was renamed or moved keeps its tabs, settings and credentials.
    public async Task<VaultSession?> Follow(Vault moved)
    {
        string[] earlier;
        try { earlier = await moved.Call<string[]>("movedFrom").WaitAsync(TimeSpan.FromSeconds(5)); }
        catch (Exception e) when (e is IOException or TimeoutException) { return null; }
        foreach (var path in earlier)
        {
            var root = Path.TrimEndingDirectorySeparator(path);
            var session = Vaults.FirstOrDefault(v =>
                Path.TrimEndingDirectorySeparator(v.Root).Equals(root, StringComparison.OrdinalIgnoreCase));
            if (session == null) continue;
            var old = new Vault(session.Root);
            try
            {
                if (old.GetCredentials() is string credentials)
                {
                    moved.SetCredentials(credentials);
                    old.SetCredentials(null);
                }
            }
            // The connection stays visible, so that the person can disconnect and connect again.
            catch (Exception e) when (e is CryptographicException or IOException or UnauthorizedAccessException) { }
            session.Root = moved.Root;
            Persist();
            return session;
        }
        return null;
    }
    public void Persist() => Replace(SettingsFile, JsonSerializer.SerializeToUtf8Bytes(this, WireJson.Default.Preferences));

    internal static void Replace(string path, byte[] bytes)
    {
        Directory.CreateDirectory(Home);
        var tmp = Path.Combine(Home, Path.GetRandomFileName());
        try
        {
            File.WriteAllBytes(tmp, bytes);
            File.Move(tmp, path, overwrite: true);
        }
        finally { File.Delete(tmp); }
    }
}

internal sealed class VaultSession
{
    public required string Root { get; set; }
    // Taken off the list of vaults. Opening the folder again brings it back as it was.
    public bool Hidden { get; set; }
    public string? Active { get; set; }
    public List<string> Tabs { get; set; } = [];
    public Dictionary<string, Position> Positions { get; set; } = [];
    public Dictionary<string, Plugin> Plugins { get; set; } = [];
    public HashSet<string> Pinned { get; set; } = [];
    public HashSet<string> Collapsed { get; set; } = [];
    // Texts that were merged by hand, by the note that they are for, until its conflict is solved.
    public Dictionary<string, string> Merges { get; set; } = [];
    public bool NewNoteInFolder { get; set; }
    public FileOrder? Order { get; set; }
    // The list has the attachments among the notes.
    public bool ShowAttachments { get; set; }
    public string AttachmentFolder { get; set; } = Tr("Attachments");
    public string? Peer { get; set; }
    public string? Provider { get; set; }
    public bool OsFolder { get; set; }
}

// A line of the note, by a character of it, and how far below the edge of the page it stands.
internal record Spot(int At, double Below);
internal record Position(int Caret, double Scroll, Spot? Place = null);
// In pixels of the whole desktop. A maximized window keeps the size that it returns to.
internal sealed record WindowPlace(int X, int Y, int Width, int Height, bool Maximized);

internal sealed record Resume(Preferences Preferences, string? Root, Task<Note?>? Read)
{
    internal static Resume Prepare()
    {
        // The checks read Japanese labels, also after they save the settings on an English computer.
        var settings = Workspace.IsSmoke ? new Preferences { Language = "ja" } : Preferences.Load();
        UiText.Configure(settings.Language);
        var args = Environment.GetCommandLineArgs();
        string? root = null;
        if (Workspace.IsSmoke)
        {
            if (args is [_, "--smoke", "--startup", var fixture] &&
                File.Exists(System.IO.Path.Combine(fixture, ".sanukite-bench")))
            {
                root = System.IO.Path.GetFullPath(fixture);
                if (File.Exists(Path.Combine(root, Workspace.FixturePath)))
                    settings.Select(root).Active = Workspace.FixturePath;
            }
        }
        else if (args.Length > 1) root = System.IO.Path.GetFullPath(args[1]);
        else root = settings.Vaults.FirstOrDefault(v => !v.Hidden)?.Root;
        bool create = !Workspace.IsSmoke && root == null;
        if (create) root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Sanukite");
        var last = settings.Vaults.FirstOrDefault(s => s.Root == root);
        return new(settings, root, root == null ? null : new Vault(root).FirstNote(last, create));
    }
}

// Rust offsets are UTF-8 bytes. RichEdit uses UTF-16 code units, with a single CR per line.
internal sealed class TextMap(string source)
{
    private readonly byte[] bytes = Encoding.UTF8.GetBytes(source);
    private int lastByte, lastChar;

    public int CharAt(int offset)
    {
        if (offset < lastByte)
            lastChar -= Encoding.UTF8.GetCharCount(bytes, offset, lastByte - offset);
        else
            lastChar += Encoding.UTF8.GetCharCount(bytes, lastByte, offset - lastByte);
        lastByte = offset;
        return lastChar;
    }

    public static int ByteAt(string text, int caret) =>
        Encoding.UTF8.GetByteCount(text.AsSpan(0, Math.Clamp(caret, 0, text.Length)));
}
