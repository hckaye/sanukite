using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.Storage.Pickers;
using WinRT.Interop;

namespace Sanukite.Desktop;

public sealed partial class Workspace : UserControl
{
    private readonly Preferences prefs;
    private Resume? resume;
    private Note? preloaded;
    private bool panelsReady;
    private readonly Window window;
    private AppWindow AppWindow => window.AppWindow;
    private Vault vault = null!;
    private VaultSession session = null!;
    private Note? current;
    // The notes, and the same with the attachments among them, in the order that the core gives them.
    private string[] files = [], entries = [];
    private void SetEntries(IEnumerable<string> paths)
    {
        entries = [.. paths.Distinct()];
        files = [.. entries.Where(path => path.EndsWith(".md", StringComparison.OrdinalIgnoreCase))];
    }
    // An entry that was just made stands at the end until the vault is read again.
    private void AddEntry(string path)
    {
        if (!entries.Contains(path)) SetEntries([.. entries, path]);
    }
    private sealed record Visit(string Path, Position Pos, string Query, string? Result, double Scroll, string[] PageStarts);
    private readonly Stack<Visit> back = [], forward = [];
    private readonly SemaphoreSlim saveGate = new(1, 1);
    private FileSystemWatcher? watcher;
    private readonly DispatcherTimer autosave = new(), naming = new(), syntax = new(), monitor = new(), lookup = new(), rewatch = new();
    private bool ready, navigating, dirty, composing, injecting, dialogOpen, closed, closing;
    private bool windowActive = true;
    private bool focused, showNarrowRail, showNarrowDetails;
    private long serial;
    private string? editSnapshot;
    private int scanTicket;
    private string syncLabel = "";
    private string? blockedReason;
    private string? waitingExternal;
    // What the last save that failed was to write. The core keeps it as a draft.
    private Note? refused;
    // A draft of the same text under the path that the note had before.
    private Note? stray;

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern int SetForegroundWindow(IntPtr hwnd);
    [System.Runtime.InteropServices.DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, uint attribute, in int value, int size);

    // The size the window opens with and the smallest it can take, in pixels.
    private readonly Windows.Graphics.SizeInt32 opened, smallest;
    private readonly OverlappedPresenter presenter;
    private readonly bool maximized;

    internal Workspace(Window host, Task<Resume> preparation)
    {
        window = host;
        resume = preparation.GetAwaiter().GetResult();
        prefs = resume.Preferences;
        InitializeComponent();
        window.Title = "Sanukite";
        // The presenter is made here. Native AOT hands out the one a new window has as its base
        // type, which carries neither limit, and a test for the overlapped type fails on it.
        presenter = OverlappedPresenter.Create();
        Windows.Graphics.RectInt32? kept = prefs.Window is { } last ? new(last.X, last.Y, last.Width, last.Height) : null;
        maximized = prefs.Window is { Maximized: true };
        var work = (kept is { } before ? DisplayArea.GetFromRect(before, DisplayAreaFallback.Nearest)
            : DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary)).WorkArea;
        // The window takes the scale of its screen, so it goes there before its size counts.
        if (kept != null) AppWindow.Move(new(work.X, work.Y));
        double scale = Math.Max(1, GetDpiForWindow(WindowNative.GetWindowHandle(window)) / 96d);
        int width = Math.Min((int)(1220 * scale), (int)(work.Width * .96));
        int height = Math.Min((int)(805 * scale), (int)(work.Height * .95));
        presenter.PreferredMinimumWidth = Math.Min(width, (int)(570 * scale));
        presenter.PreferredMinimumHeight = Math.Min(height, (int)(480 * scale));
        AppWindow.SetPresenter(presenter);
        var place = kept is { } wanted ? OnScreen(wanted, work, (int)(8 * scale))
            : new(work.X + (work.Width-width)/2, work.Y + (work.Height-height)/2, width, height);
        AppWindow.MoveAndResize(place);
        AppWindow.Changed += (_, change) =>
        {
            if (change.DidPositionChange || change.DidSizeChange || change.DidPresenterChange) KeepPlace();
        };
        opened = new(place.Width, place.Height);
        smallest = new(presenter.PreferredMinimumWidth.Value, presenter.PreferredMinimumHeight.Value);
        Shell.RequestedTheme = prefs.Theme;
        Shell.ActualThemeChanged += (_, _) => ApplyTheme();
        ApplyEditorSettings();
        if (resume.Read is { IsCompletedSuccessfully: true } read && read.Result is { } first)
        {
            SetDocument(first.Text);
            preloaded = first;
        }
        Editor.TextChanging += (_, args) =>
        {
            if (args.IsContentChanging && !injecting && ready && current != null) Edited();
        };
        Editor.TextCompositionStarted += (_, _) =>
        {
            composing = true;
            autosave.Stop();
            syntax.Stop();
            CloseCompletions();
        };
        Editor.TextCompositionEnded += (_, _) =>
        {
            composing = false;
            Keep(false, new(0, Aim.Caret));
            if (dirty) AfterEditing();
            else ScheduleCheck();
        };
        Editor.Paste += (_, e) =>
        {
            // Pasting from inside this event raises it again, and WinUI ends the app for that.
            e.Handled = true;
            DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.High, () => Guard(() => PasteContent()));
        };
        Editor.LostFocus += (_, _) => CloseCompletions();
        Editor.SizeChanged += (_, _) => PlaceCompletions();
        Editor.SelectionChanged += (_, _) =>
        {
            // The candidates belong to one place of the caret in one version of the text. Others come
            // while someone goes on with the name.
            if (candidates.Length > 0 && !NamesFit && (serial == candidatesAt.Serial || !InName())) CloseCompletions();
            if (!injecting && !composing && ready && !dirty)
                Schedule(syntax, 150);
            FollowCaret();
        };
        Editor.PreviewKeyDown += EditorKeys;
        // No rich text: neither by the keys nor by the buttons of the menu in the text.
        Editor.DisabledFormattingAccelerators = DisabledFormattingAccelerators.All;
        Editor.AddHandler(PointerPressedEvent, new PointerEventHandler(EditorPointer), true);
        ConfigureTextDrag();
        ConfigureDivider(LeftDivider, true);
        ConfigureDivider(RightDivider, false);
        Shell.SizeChanged += (_, _) => Layout();
        Shell.Loaded += Start;
        autosave.Tick += (_, _) => { autosave.Stop(); Guard(() => SaveOrTell(finished: false, asked: false)); };
        naming.Tick += (_, _) => { naming.Stop(); Guard(() => SaveOrTell(finished: true, asked: false)); };
        syntax.Tick += (_, _) => { syntax.Stop(); Guard(Render); };
        monitor.Tick += (_, _) =>
        {
            monitor.Stop();
            // Without a watcher nothing tells of a change, so the folder is looked at from time to time.
            if (unwatched)
            {
                rescan = true;
                Schedule(monitor, 30_000);
            }
            Guard(() => TellOnce(CheckExternal));
            Guard(() => TellOnce(CheckSheet));
        };
        rewatch.Tick += (_, _) => { rewatch.Stop(); WatchAgain(); };
        lookup.Tick += (_, _) =>
        {
            // A tick queued before Enter/Back must not cancel their newer search.
            lookup.Stop();
            if (ready && NeedsLookup()) Guard(CommitSearch);
        };
        window.Activated += (_, e) =>
        {
            windowActive = e.WindowActivationState != WindowActivationState.Deactivated;
            if (windowActive) { RestAgain(); LeaveSoon(); }
            if (ready && e.WindowActivationState != WindowActivationState.Deactivated)
            {
                ScheduleCheck();
                ScheduleSync();
                if (dirty && blockedReason != null) Schedule(autosave, 1);
                Guard(CountSuggestions);
            }
        };
        AppWindow.Closing += Closing;
        ConfigureSync();
        ApplyTheme();
    }

    // The nearest place where the whole window can be seen. The frame around it, which is not drawn,
    // may stand a little outside, as it does when the window takes half of the screen.
    private static Windows.Graphics.RectInt32 OnScreen(Windows.Graphics.RectInt32 window, Windows.Graphics.RectInt32 work, int frame)
    {
        int width = Math.Min(window.Width, work.Width + 2 * frame), height = Math.Min(window.Height, work.Height + frame);
        return new(Math.Clamp(window.X, work.X - frame, work.X + work.Width + frame - width),
            Math.Clamp(window.Y, work.Y, work.Y + work.Height + frame - height), width, height);
    }

    private void KeepPlace()
    {
        if (closed || presenter.State == OverlappedPresenterState.Minimized) return;
        var (at, size) = (AppWindow.Position, AppWindow.Size);
        if (presenter.State == OverlappedPresenterState.Maximized)
            prefs.Window = (prefs.Window ?? new(at.X, at.Y, opened.Width, opened.Height, true)) with { Maximized = true };
        else prefs.Window = new(at.X, at.Y, size.Width, size.Height, false);
    }

    internal void ShowWindow()
    {
        if (maximized) presenter.Maximize();
        window.Activate();
    }

    private void ApplyTheme()
    {
        // Retain the system frame, Snap Layouts and title bar accessibility.
        // Windows builds without DWMWA_USE_IMMERSIVE_DARK_MODE keep their default caption.
        int dark = Shell.ActualTheme == ElementTheme.Dark ? 1 : 0;
        _ = DwmSetWindowAttribute(WindowNative.GetWindowHandle(window), 20, in dark, sizeof(int));
        if (ready && panelsReady) { UpdateTitle(); ShowState(); Schedule(syntax, 1); }
    }

    private Microsoft.UI.System.ThemeSettings? contrast;
    // Someone turns the high contrast of Windows on or off. Colours that code gave are given again.
    private void ConfigureContrast()
    {
        contrast = Microsoft.UI.System.ThemeSettings.CreateForWindowId(AppWindow.Id);
        contrast.Changed += (_, _) => DispatcherQueue.TryEnqueue(() =>
        {
            if (closed) return;
            tabState = default;
            previewState = default;
            ApplyTheme();
        });
    }

    private Brush Themed(string key) => Toned(key, Shell.ActualTheme == ElementTheme.Light ? "Light" : "Default");
    private Brush Toned(string key, string theme)
    {
        var mode = new Windows.UI.ViewManagement.AccessibilitySettings().HighContrast ? "HighContrast" : theme;
        return (Brush)((ResourceDictionary)Shell.Resources.ThemeDictionaries[mode])[key];
    }

    private static Visibility Visible(bool value) => value ? Visibility.Visible : Visibility.Collapsed;
    private static void Schedule(DispatcherTimer timer, int ms)
    {
        timer.Stop();
        timer.Interval = TimeSpan.FromMilliseconds(ms);
        timer.Start();
    }
    private async void Guard(Func<Task> work)
    {
        try { if (!closed) await work(); }
        catch (OperationCanceledException) { }
        catch (Exception ex) { Warn(ex); }
    }

    private void Layout()
    {
        if (Shell.ActualWidth == 0) return;
        double width = Shell.ActualWidth;
        var left = !focused && (width >= 780 ? prefs.Left : showNarrowRail);
        var right = !focused && (width >= 1050 ? prefs.Right : showNarrowDetails);
        bool leaves = Rail is { Visibility: Visibility.Visible } && !left && HasFocus(Rail) ||
            Inspector is { Visibility: Visibility.Visible } && !right && HasFocus(Inspector);
        if (Rail != null) Rail.Visibility = Visible(left);
        if (Inspector != null && Inspector.Visibility != Visible(right))
        {
            Inspector.Visibility = Visible(right);
            if (right && Mentions.IsExpanded) Guard(() => LoadMentions());
            else if (!right) mentionToken?.Cancel();
        }
        sides = Arrange(width, left, right, prefs.LeftWidth, prefs.RightWidth);
        LeftDivider.Visibility = Visible(left && !sides.LeftOver);
        RightDivider.Visibility = Visible(right && !sides.RightOver);
        Left.Width = new(sides.LeftOver ? 0 : sides.Left);
        Right.Width = new(sides.RightOver ? 0 : sides.Right);
        RailShade.Visibility = Visible(sides.LeftOver);
        InspectorShade.Visibility = Visible(sides.RightOver);
        if (Rail != null)
        {
            Grid.SetColumnSpan(Rail, sides.LeftOver ? 2 : 1);
            Rail.HorizontalAlignment = sides.LeftOver ? HorizontalAlignment.Left : HorizontalAlignment.Stretch;
            Rail.Width = sides.LeftOver ? sides.Left : double.NaN;
        }
        if (Inspector != null)
        {
            Grid.SetColumn(Inspector, sides.RightOver ? 0 : 1);
            Grid.SetColumnSpan(Inspector, sides.RightOver ? 2 : 1);
            Inspector.HorizontalAlignment = sides.RightOver ? HorizontalAlignment.Right : HorizontalAlignment.Stretch;
            Inspector.Width = sides.RightOver ? sides.Right : double.NaN;
            Inspector.BorderThickness = new(sides.RightOver ? 1 : 0, 0, 0, 0);
            if (right) MarkHeadingSoon();
        }
        if (leaves) FocusText();
        var available = width - Left.Width.Value - Right.Width.Value;
        PageArea.Padding = new(available > 680 ? 36 : 12, 12, available > 680 ? 36 : 12, 10);
        var source = prefs.Mode != "read";
        Editor.Visibility = Visible(source);
        ShowEditingTools();
        if (!panelsReady) return;
        ModeLabel.Visibility = Visible(available > 460);
        var preview = prefs.Mode == "read" || (prefs.Mode == "split" && available > 620);
        SourceColumn.Width = new(source ? 1 : 0, GridUnitType.Star);
        PreviewColumn.Width = new(preview ? 1 : 0, GridUnitType.Star);
        if (PreviewBox != null)
        {
            PreviewBox.Visibility = Visible(preview);
            PreviewBox.BorderThickness = new(source ? 1 : 0, 0, 0, 0);
        }
        ModeLabel.Text = sheetVisible ? (sheet is { Html: true, ShowSource: false } ? Tr("Preview") : Tr("Source"))
            : ModeName(prefs.Mode == "split" && !preview ? "source" : prefs.Mode);
        AutomationProperties.SetName(ModeButton, Tr("View mode: ") + ModeLabel.Text);
        LayoutAgent();
    }

    /// <summary>The buttons that write Markdown stay away while there is nothing to write in.</summary>
    private void ShowEditingTools()
    {
        if (EditingTools == null) return;
        // The name of the note is the first of them and stays.
        foreach (var tool in EditingTools.Children.Skip(1)) tool.Visibility = Visible(prefs.ShowTools && prefs.Mode != "read");
    }
    private void ToggleLeft(object? sender = null, RoutedEventArgs? e = null)
    {
        // In focus mode the panel is hidden whatever its setting says, so the button shows it.
        bool hidden = focused;
        focused = false;
        if (Shell.ActualWidth < 780) { showNarrowRail = hidden || !showNarrowRail; showNarrowDetails = false; }
        else prefs.Left = hidden || !prefs.Left;
        Layout();
    }

    private void ToggleRight(object? sender = null, RoutedEventArgs? e = null)
    {
        bool hidden = focused;
        focused = false;
        if (Shell.ActualWidth < 1050) { showNarrowDetails = hidden || !showNarrowDetails; showNarrowRail = false; }
        else prefs.Right = hidden || !prefs.Right;
        Layout();
        Schedule(syntax, 10);
    }

    /// <summary>Opens the notes that name the open one without a link to it.</summary>
    private void ShowMentions()
    {
        if (current is not { Version.Length: > 0 } || sheetVisible) { Message(Tr("Save the note first.")); return; }
        if (Inspector is not { Visibility: Visibility.Visible }) ToggleRight();
        Mentions.IsExpanded = true;
        Mentions.Focus(FocusState.Programmatic);
    }

    private void ToggleFocus(object? sender = null, RoutedEventArgs? e = null)
    {
        focused = !focused;
        Layout();
        FocusText();
    }

    private void Start(object sender, RoutedEventArgs e)
    {
        Shell.Loaded -= Start;
        Layout();
        if (IsSmoke && Environment.GetCommandLineArgs() is [_, "--smoke", "--startup", var fixture])
        {
            MeasureReady(fixture);
            return;
        }
        if (IsSmoke) { Smoke(); return; }
        Guard(() => RestoreFirst(Vault.OfflineFolder));
    }

    private async Task RestoreFirst(string fallback)
    {
        if (resume is not { Root: { } root, Read: { } read }) throw new IOException(Tr("Check the vault."));
        resume = null;
        if (!read.IsCompleted) Editor.IsReadOnly = true;
        Note? first;
        try { first = await read.WaitAsync(TimeSpan.FromMilliseconds(180)); }
        catch (Exception problem) when (problem is TimeoutException or IOException or UnauthorizedAccessException)
        {
            // Leave the previous Vault and its active note intact, including
            // when the provider finishes after the first local keystroke.
            if (problem is TimeoutException)
                _ = read.ContinueWith(t => _ = t.Exception, TaskContinuationOptions.OnlyOnFaulted);
            // Only the note cannot be read. Its vault opens with a new one.
            if (problem is UnreadableException)
            {
                Editor.IsReadOnly = true;
                var place = new Vault(root);
                bool fine = await Answers(place);
                if (closed || closing) return;
                if (fine) { await ActivateVault(place, null, reason: problem.Message); return; }
            }
            await Task.Run(() => Directory.CreateDirectory(fallback));
            if (closed || closing) return;
            await ActivateVault(new Vault(fallback), null, temporary: true);
            OfferVault(root, problem switch
            {
                TimeoutException => Tr("The folder does not respond: {0}", root),
                DirectoryNotFoundException => problem.Message,
                _ => $"{root}: {problem.Message}"
            });
            return;
        }
        if (!closed && !closing) await ActivateVault(new Vault(root), first);
    }
    private static async Task<bool> Answers(Vault place, int seconds = 2)
    {
        try { await place.Call<string[]>("list").WaitAsync(TimeSpan.FromSeconds(seconds)); return true; }
        catch (Exception problem) when (problem is TimeoutException or IOException) { return false; }
    }
    // The way back to the vault that did not answer. It is offered again until it does.
    private void OfferVault(string root, string reason) => Message(reason + "\n" +
        Tr("The notes in it are not lost. Until it opens, you can write in “{0}”.", Tr("Offline notes")), InfoBarSeverity.Warning, Tr("Retry"), async () =>
    {
        var offline = vault;
        string? problem = null;
        try { await Navigate(() => Switch(root)); }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException) { problem = error.Message; }
        if (!closed && vault == offline) OfferVault(root, problem ?? reason);
    }, other: (Tr("Switch vault…"), ChooseVault));

    // Do not allow content switches or an approval to race with native IME or a pending write.
    private async Task Navigate(Func<Task> operation, bool focusEditor = true)
    {
        if (closed || composing || sourceComposing || navigating || closing || dialogOpen) return;
        navigating = true;
        var (shown, dialogs) = (current, asked);
        try
        {
            Editor.IsReadOnly = true;
            if (!await SaveToLeave()) return;
            Remember();
            await operation();
        }
        finally
        {
            navigating = false;
            // The note is still open, and so is its text that is only a draft.
            if (blockedReason != null) dirty = true;
            TellUnsaved();
            Editor.IsReadOnly = false;
            if (focusEditor && !inTree && current != null)
            {
                if (dialogs != asked && current == shown) ReturnFocus();
                else FocusEditor();
            }
        }
    }

    private async Task Switch(string root, bool osFolder = false)
    {
        if (savingSettings) throw new IOException(Tr("Saving settings…"));
        if (syncing) throw new IOException(Tr("Wait for sync to finish."));
        var next = new Vault(root);
        var prev = prefs.Vaults.FirstOrDefault(v => v.Root == next.Root) ?? await prefs.Follow(next);
        if (osFolder)
        {
            // Check the canonical vault state too, even when there is no local session entry.
            if (prefs.Vaults.Any(v => v.Peer != null &&
                    Path.TrimEndingDirectorySeparator(v.Root).Equals(Path.TrimEndingDirectorySeparator(next.Root), StringComparison.OrdinalIgnoreCase)) ||
                (await next.Call<SyncResult>("status")).Linked)
                throw new IOException(Tr("Another sync service is connected."));
        }
        if (!await LeaveSheet()) return;
        Note? initial = null;
        string? reason = null;
        try { initial = await next.FirstNote(prev).WaitAsync(TimeSpan.FromSeconds(5)); }
        catch (TimeoutException) { throw new IOException(Tr("The folder does not respond: {0}", next.Root)); }
        catch (UnreadableException problem)
        {
            // Only the note cannot be read, or nothing in the vault can.
            if (!await Answers(next, 5)) throw new IOException($"{next.Root}: {problem.Message}");
            reason = problem.Message;
        }
        if (!closed && !closing) await ActivateVault(next, initial, osFolder: osFolder, reason: reason);
    }
    // The reason says why the last note did not open.
    private async Task ActivateVault(Vault next, Note? initial, bool temporary = false, bool osFolder = false, string? reason = null)
    {
        settingsWindow?.Close();
        graphWindow?.Close();
        await EndAgent();
        StopWatching();
        ready = false;
        syncTimer.Stop();
        vault = next;
        session = prefs.Select(vault.Root);
        if (osFolder) session.OsFolder = true;
        approvals.Clear();
        if (Notice != null) Notice.IsOpen = false;
        back.Clear();
        forward.Clear();
        recentlyClosed.Clear();
        pasts.Clear();
        seen.Clear();
        knownLooks.Clear();
        toldUnread.Clear();
        ahead = null;
        stray = null;
        searchToken?.Cancel();
        returningTo = null;
        displayedQuery = "";
        SetEntries([]);
        folders = [];
        askedTargets = null;
        bookmarks.Clear();
        // A page and the note references it was given never follow into another Vault.
        CloseSheet();
        sources = [];
        if (temporary)
        {
            prefs.Vaults.Remove(session);
            prefs.Vaults.Add(session);
        }
        if (panelsReady)
        {
            VaultLabel.Text = vault.Name;
            Query.Text = "";
            ResetPages();
            ResetExplorer();
        }
        syncLabel = session.Peer == null ? Tr("Saved") : Tr("Checking sync…");
        awaitingReview = false;
        lastSyncError = syncNotice = toldSync = null;
        syncNeedsHelp = false;
        // Paths and even file contents can match across Vaults. Never reuse
        // the previous Vault's editor history or remove tabs from the new one.
        current = null;
        if (Recovery != null) Recovery.Visibility = Visibility.Collapsed;
        ready = true;
        if (!navigating) Editor.IsReadOnly = false;
        // Another program took the last note away, and the one beside it opens.
        string? gone = initial != null && session.Active is { } last && last != initial.Path ? last : null;
        LoadNote(initial ?? Blank());
        if (reason != null) Message(reason, InfoBarSeverity.Warning);
        DispatcherQueue.TryEnqueue(() =>
        {
            if (closed || vault != next) return;
            try { EnsurePanels(); }
            catch (Exception e) { if (IsSmoke) throw; Warn(e); return; }
            if (gone != null) Guard(() => LookForLast(next, gone));
            if (IsSmoke) return;
            Guard(async () =>
            {
                try { BeginMonitor(); }
                catch (Exception e) when (e is ArgumentException or IOException or UnauthorizedAccessException) { WatchFailed(); }
                prefs.Persist();
                await Refresh();
            });
            // The notice about a vault or a note that did not open stays. The button for drafts is there all the same.
            Guard(() => CheckDrafts(tell: !temporary && reason == null));
            Guard(CountSuggestions);
            ScheduleSync();
        });
    }

    // Reserve panel widths from the first frame, but activate the secondary
    // controls only after the native document has text, selection and autosave.
    private void EnsurePanels()
    {
        if (panelsReady) return;
        FindName(nameof(NoteTools));
        FindName(nameof(EditingTools));
        FindName(nameof(Rail));
        FindName(nameof(Inspector));
        Mentions.Expanding += (_, _) => Guard(() => LoadMentions());
        Mentions.Collapsed += (_, _) => ClearMentions();
        FindName(nameof(StatusBar));
        State.RegisterPropertyChangedCallback(TextBlock.TextProperty, (_, _) => ShowState());
        ShowState();
        panelsReady = true;
        ApplyEditorSettings();
        ConfigureSearch();
        ConfigureExplorer();
        ConfigureTextSize();
        ConfigureTextMenu();
        ConfigureScroll();
        ConfigureOutline();
        ConfigureTabs();
        ConfigureContrast();
        ConfigureFocus();
        ConfigureShortcuts();
        if (UiText.Hints.Count != 0) Bindings.Update();
        VaultLabel.Text = vault.Name;
        ApplyMode();
        UpdateTitle();
        Schedule(syntax, 5);
        Guard(UpdateBacklinks);
        Running.First?.Listen(folder => DispatcherQueue.TryEnqueue(() => StartedAgain(folder)));
    }

    private string? startedWith;
    // The app was started once more. It has one window, so that one comes to the front.
    private void StartedAgain(string folder)
    {
        if (closed) return;
        if (presenter.State == OverlappedPresenterState.Minimized) presenter.Restore();
        window.Activate();
        _ = SetForegroundWindow(WindowNative.GetWindowHandle(window));
        static string Plain(string path) => Path.TrimEndingDirectorySeparator(path);
        if (folder.Length == 0 || Plain(folder).Equals(Plain(vault.Root), StringComparison.OrdinalIgnoreCase)) return;
        bool waiting = startedWith != null;
        startedWith = folder;
        if (!waiting) Guard(async () =>
        {
            // An open dialog and the work in progress go first.
            while (!closed && (!ready || composing || sourceComposing || navigating || closing || dialogOpen || syncing || savingSettings))
                await Task.Delay(100);
            (string next, startedWith) = (startedWith!, null);
            await Navigate(() => Switch(next));
        });
    }

    // A new note has a provisional path until its first line names it. Its draft is found by this path.
    private Note Blank(string folder = "") =>
        new(AvailableName(folder, $"{Tr("Untitled")} {DateTime.Now:yyyy-MM-dd HHmmss-fff}", ".md"), "", "");
    private void NewNote(object? sender = null, RoutedEventArgs? e = null) => Guard(() =>
        CreateNote(session.NewNoteInFolder && current != null ? ParentPath(current.Path) : ""));

    private Task CreateNote(string folder) => Navigate(() =>
    {
        RememberBack();
        RevealFolder(folder);
        LoadNote(Blank(folder));
        StartWriting();
        return Task.CompletedTask;
    });

    private void SetDocument(string text)
    {
        text = LineBreaks(text);
        var doc = Editor.TextDocument;
        // RichEdit spends a long time switching scripts in mixed kana/kanji text.
        // This bounded transport accepts only a fixed header, decimal UTF-16 units
        // and line/tab markers. No user input can become RichEdit instructions.
        if (text.Length is >= 1024 and <= 1_048_576 && text.AsSpan().ContainsAnyInRange('\u3000','\u9fff'))
        {
            var buffer = new System.Text.StringBuilder(@"{\rtf1\uc0 ", text.Length * 8);
            foreach (char c in text)
            {
                if (c == '\n') buffer.Append(@"\par ");
                else if (c == '\t') buffer.Append(@"\tab ");
                else buffer.Append(System.Globalization.CultureInfo.InvariantCulture, $@"\u{unchecked((short)c)} ");
            }
            try
            {
                doc.SetText(TextSetOptions.FormatRtf, buffer.Append('}').ToString());
                if (Source() == text) return;
            }
            catch (System.Runtime.InteropServices.COMException) { /* retry as plain text */ }
        }
        if (text.Length >= 65536)
        {
            // RichEdit can consume long plain-text documents in blocks. Specify
            // UTF-16LE with a BOM. Keep the original Markdown as the authority.
            using var buffer = new MemoryStream(checked(2 + 2 * text.Length));
            using (var writer = new StreamWriter(buffer, System.Text.Encoding.Unicode, leaveOpen: true))
                writer.Write(text);
            buffer.Position = 0;
            using var input = buffer.AsRandomAccessStream();
            doc.LoadFromStream(TextSetOptions.None, input);
            if (Source() == text) return;
        }
        doc.SetText(TextSetOptions.None, text);
    }

    private static (int Start, int End, int Next) ChangedRange(string before, string after)
    {
        int start = before.AsSpan().CommonPrefixLength(after.AsSpan());
        // RichEdit ranges count UTF-16 units. Keep both halves of a changed emoji.
        if (start > 0 && start < before.Length && char.IsLowSurrogate(before[start])) start--;
        int end = before.Length, next = after.Length;
        while (end > start && next > start && before[end - 1] == after[next - 1]) { end--; next--; }
        if (end < before.Length && char.IsLowSurrogate(before[end])) { end++; next++; }
        return (start, end, next);
    }

    // A sync or an approved edit often changes only one paragraph. Importing
    // the entire file into RichEdit can take seconds for long Japanese notes.
    // All of the change is one step of Undo, and the steps before it still fit.
    private bool Rewrite(List<TextChange.Part> parts, string after)
    {
        const int most = 65_536;
        if (parts.Count > 400 || parts.Sum(part => (long)part.End - part.Start + part.To - part.From) > most) return false;
        after = LineBreaks(after);
        var doc = Editor.TextDocument;
        try
        {
            doc.BeginUndoGroup();
            try
            {
                // From the end, so that the places of the others stay true.
                for (int i = parts.Count - 1; i >= 0; --i)
                    doc.GetRange(parts[i].Start, parts[i].End).SetText(TextSetOptions.None, after[parts[i].From..parts[i].To]);
            }
            finally { doc.EndUndoGroup(); }
            return Source() == after;
        }
        catch (System.Runtime.InteropServices.COMException) { return false; }
    }

    // reveal: false refreshes the note behind an HTML tab without taking its place.
    private void LoadNote(Note note, Position? pos = null, bool reveal = true)
    {
        syntax.Stop();
        autosave.Stop();
        naming.Stop();
        CloseCompletions();
        if (current is { Version.Length: 0 }) session.Tabs.Remove(current.Path);
        var settled = !dirty && !composing && blockedReason == null && current is { Version.Length: > 0 } ? current : null;
        var previous = settled?.Path == note.Path ? settled : null;
        if (settled != null && previous == null && parsed != null && parsedAt == serial) KeepLooks(settled.Path, settled.Text, parsed);
        // The search goes on in a note that only got another text.
        if (previous == null)
        {
            HideFind();
            foldChoices.Clear();
            saveProblem = toldReason = null;
        }
        current = note;
        dirty = false;
        editSnapshot = null;
        waitingExternal = blockedReason = null;
        refused = stray = null;
        long tick = ++serial;
        injecting = true;
        bool locked = Editor.IsReadOnly;
        try
        {
            Editor.IsReadOnly = false;
            var doc = Editor.TextDocument;
            bool same = previous != null && previous.Text == note.Text;
            if (previous == null) askedTargets = null;
            if (settled != null && previous == null) { KeepPast(settled); KeepSeen(settled); }
            // The steps of Undo come back with a tab that was open before.
            bool returned = previous == null && ReturnPast(note);
            var parts = previous == null || same ? [] : TextChange.Parts(previous.Text, note.Text);
            var (from, to) = (doc.Selection.StartPosition, doc.Selection.EndPosition);
            bool rewritten = previous != null && !same && Rewrite(parts, note.Text);
            if (!same && !returned && !rewritten && !ReferenceEquals(note, preloaded)) SetDocument(note.Text);
            preloaded = null;
            if (!same && !returned && !rewritten)
            {
                SpaceLines();
                doc.ClearUndoRedoHistory();
            }
            if (pos == null)
            {
                pos = session.Positions.GetValueOrDefault(note.Path, new(0, 0));
                // The properties at the top are drawn while the caret is below them.
                if (pos.Caret == 0) pos = pos with { Caret = TextChange.BodyStart(note.Text) };
            }
            int Place(int at) => Math.Clamp(at, 0, note.Text.Length);
            // Where another program or the sync changed the text, the caret stays at its words.
            if (previous != null && !same) doc.Selection.SetRange(Place(TextChange.Moved(parts, from)), Place(TextChange.Moved(parts, to)));
            else doc.Selection.SetRange(Place(pos.Caret), Place(pos.Caret));
            ReleaseHolds();
            LeaveRoom(UsualRoom);
            // The place on the page, whatever the width of the window and the size of the text are now.
            var place = pos.Place ?? (pos.Scroll > 0 ? null : new Spot(0, 0));
            if (place != null) ShowPlace(Place(TextChange.Moved(parts, place.At)), Aim.Below, place.Below);
            else DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
            {
                if (tick == serial) Scroller(Editor)?.ChangeView(null, pos.Scroll, null, true);
            });
        }
        finally { Editor.IsReadOnly = locked; injecting = false; }
        session.Active = note.Version == "" ? null : note.Path;
        if (!session.Tabs.Contains(note.Path) && !(sheetVisible && !reveal && Unwritten)) session.Tabs.Add(note.Path);
        // The note that was chosen in a panel over the text can be seen.
        if (reveal)
        {
            if (PanelOver) showNarrowRail = showNarrowDetails = false;
            RevealNotes();
        }
        if (note is { Version: "", Text: "" }) StartWriting();
        Layout();
        // A note that changes behind someone does not take the keyboard from where they are.
        if (reveal) FocusEditor();
        if (!panelsReady) return;
        if (landings.Count > 0) Guard(LandLinks);
        UpdateTitle();
        DrawNow();
        Guard(UpdateBacklinks);
    }

    private static ScrollViewer? Scroller(DependencyObject node)
    {
        if (node is ScrollViewer scroll) return scroll;
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++)
            if (Scroller(VisualTreeHelper.GetChild(node, i)) is { } nested) return nested;
        return null;
    }
    private Position Here => new(Editor.TextDocument.Selection.StartPosition, Scroller(Editor)?.VerticalOffset ?? 0,
        PlaceNow(prefs.Mode == "read"));
    private Visit CurrentVisit(string? result = null)
    {
        var query = Query?.Text ?? "";
        return new(current!.Path, Here, query, result ?? (FileList?.SelectedItem as Row)?.Path,
            query.Length > 0 && FileList != null ? Scroller(FileList)?.VerticalOffset ?? 0 : 0,
            query.Trim() == displayedQuery ? pageStarts : [""]);
    }
    private void RememberBack(string? result = null)
    {
        forward.Clear();
        if (current is { Version.Length: > 0 }) back.Push(CurrentVisit(result));
        if (panelsReady) Enable(ForwardButton, false, FocusText);
    }
    private void Remember()
    {
        if (current is not { Version.Length: > 0 }) return;
        session.Positions[current.Path] = Here;
        session.Active = current.Path;
    }
    private void FocusEditor()
    {
        if (dialogOpen || composing || sheetVisible) return;
        // Without this the keyboard would go from the hidden text to the next button.
        if (prefs.Mode == "read") { Reader?.Focus(FocusState.Programmatic); return; }
        Editor.Focus(FocusState.Programmatic);
        if (resting) EndRest();
    }

    private string Source()
    {
        Editor.TextDocument.GetText(TextGetOptions.UseLf, out string text);
        return LineBreaks(text.Replace("\r\n","\n").Replace('\r','\n'));
    }
    // Word and RichEdit write a vertical tab where a line goes on in the same paragraph. In a note it
    // is a line break like any other.
    private static string LineBreaks(string text) => text.Replace('\v', '\n');
    // TextChanging invalidates this on each native change including Undo.
    // Save and delayed Markdown rendering can share a single immutable read.
    private string Snapshot() => dirty ? editSnapshot ??= Source() : current!.Text;
    private void Edited()
    {
        dirty = true;
        editSnapshot = null;
        ++serial;
        suggests = !undoing;
        if (landings.Count > 0) FollowLandings();
        if (!composing) AfterEditing();
    }
    private void AfterEditing()
    {
        if (State != null) State.Text = blockedReason == null ? Tr("Editing") : Tr("Cannot save");
        Schedule(autosave, Math.Clamp(prefs.AutoSaveDelay, 100, 5000));
        LookSoon();
    }

    // The provisional path of the last note that got its name, and that name. A menu may still hold the first.
    private (string From, string To) named = ("", "");
    private string Settled(string path) => path == named.From ? named.To : path;
    private Row Settled(Row row) => row.Path == named.From && !row.IsFolder ? row with { Path = named.To } : row;

    // Leaving a new note finishes it. The timer keeps a draft until the first line is finished.
    private Task Save() => Save(finished: true);
    private async Task Save(bool finished)
    {
        if (!ready || composing) return;
        await saveGate.WaitAsync();
        try
        {
            if (composing || !dirty || current == null) return;
            var (open, note) = (current, current with { Text = Snapshot() });
            long tick = serial;
            var isNew = note.Version.Length == 0;
            var left = stray;
            if (isNew || note.Text != current.Text)
            {
                try
                {
                    var (saved, joined) = isNew ? (await vault.SaveNew(note, finished), false) : await SaveOrJoin(vault, open, note);
                    // A slow disk can answer after the note was left. That says nothing about the open one.
                    if (!ReferenceEquals(current, open)) return;
                    if (joined && (serial != tick || composing))
                    {
                        // What was written meanwhile is joined with the next save. Until then the file
                        // has what was sent, and the changes of the others with it.
                        current = open with { Text = note.Text };
                        SaveWorked();
                        ScheduleCheck();
                        return;
                    }
                    if (joined)
                    {
                        current = note;
                        dirty = false;
                        SaveWorked();
                        LoadNote(saved, Here, reveal: false);
                        tick = serial;
                    }
                    if (saved.Version.Length == 0)
                    {
                        bool blank = string.IsNullOrWhiteSpace(note.Text), settled = serial == tick;
                        if (blank) current = saved;
                        dirty = !blank || !settled;
                        SaveWorked();
                        if (!settled) return;
                        State.Text = blank ? "" : Tr("Draft saved");
                        if (!blank) Schedule(naming, 30_000);
                        return;
                    }
                    int tab = session.Tabs.IndexOf(note.Path);
                    current = saved;
                    session.Active = current.Path;
                    if (isNew) named = (note.Path, current.Path);
                    foreach (var place in landings.Where(place => OfVault(place) && place.Note == note.Path)) (place.Note, place.Unnamed) = (current.Path, false);
                    if (isNew && previewNote == note.Path) previewNote = current.Path;
                    if (isNew && tab >= 0) session.Tabs[tab] = current.Path;
                    if (isNew)
                    {
                        AddEntry(current.Path);
                        UpdateTitle();
                        RefreshTree();
                        if (!IsSmoke) prefs.Persist();
                    }
                }
                catch (Exception error)
                {
                    if (!ReferenceEquals(current, open)) return;
                    refused = note;
                    blockedReason = error.Message;
                    State.Text = Tr("Cannot save");
                    Recovery.Visibility = Visibility.Visible;
                    throw;
                }
            }
            dirty = serial != tick;
            SaveWorked();
            if (session.Peer != null) { syncNeedsHelp = false; syncLabel = awaitingReview ? ReviewLabel : Tr("Waiting to send"); ScheduleSync(); }
            State.Text = dirty ? Tr("Editing") : syncLabel;
            if (left != null)
            {
                stray = null;
                try { await ForgetDraft(vault, left); }
                catch (IOException) { }
                Guard(CheckDrafts);
            }
        }
        finally { saveGate.Release(); }
    }

    private void BeginMonitor()
    {
        watchedSince = Environment.TickCount64;
        watcher = new FileSystemWatcher(vault.Root)
        {
            IncludeSubdirectories = true,
            NotifyFilter = NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.Size | NotifyFilters.DirectoryName
        };
        // Directory notifications also cover empty folders and moves made in File Explorer.
        void Change(object sender, FileSystemEventArgs args) => DispatcherQueue.TryEnqueue(() =>
        {
            if (sender != watcher || closed) return;
            if (args.ChangeType == WatcherChangeTypes.Changed) touched = true;
            else rescan = true;
            ScheduleCheck();
        });
        watcher.Changed += Change;
        watcher.Created += Change;
        watcher.Deleted += Change;
        watcher.Renamed += Change;
        // After an error it can stay silent, and what it missed is not told again.
        watcher.Error += (sender, _) => DispatcherQueue.TryEnqueue(() => { if (sender == watcher && !closed) WatchFailed(); });
        watcher.EnableRaisingEvents = true;
    }
    // The folder can be away for a while, as on a drive that was pulled out, and some cannot report
    // their changes at all.
    private bool unwatched;
    private long watchedSince;
    private int watchPause;
    private const int FirstPause = 5000, LongestPause = 60_000;
    private void WatchAgain()
    {
        watcher?.Dispose();
        rescan = true;
        try
        {
            BeginMonitor();
            unwatched = false;
            toldLooks.Clear();
            ScheduleCheck();
        }
        catch (Exception e) when (e is ArgumentException or IOException or UnauthorizedAccessException) { WatchFailed(); }
    }
    // One error after a long time is followed by a new watcher at once. Where the last one did not last,
    // the next waits, longer each time. The folder is looked at meanwhile.
    private void WatchFailed()
    {
        watchPause = NextPause(watchPause, Environment.TickCount64 - watchedSince);
        if (watchPause == 0) { WatchAgain(); return; }
        watcher?.Dispose();
        watcher = null;
        unwatched = rescan = true;
        Schedule(rewatch, watchPause);
        ScheduleCheck();
    }
    private static int NextPause(int last, long lasted) => lasted > LongestPause ? 0 : Math.Clamp(last * 2, FirstPause, LongestPause);
    private void StopWatching()
    {
        watcher?.Dispose();
        watcher = null;
        rewatch.Stop();
        unwatched = false;
        watchPause = 0;
        toldLooks.Clear();
    }
    // A folder that is away says so once, and not each time that it is looked at.
    private readonly HashSet<string> toldLooks = [];
    private async Task TellOnce(Func<Task> look)
    {
        try { await look(); }
        catch (Exception e) when (unwatched && !toldLooks.Add(e.Message)) { }
    }
    // The list of files is another one. Otherwise only what stands in a file is.
    private bool rescan, touched;
    private void ScheduleCheck() => Schedule(monitor, 600);

    private async Task CheckExternal()
    {
        if (!ready || current == null) return;
        if (navigating || composing || dialogOpen || closing) { ScheduleCheck(); return; }
        if (rescan)
        {
            rescan = false;
            Guard(() => TellOnce(Refresh));
            Guard(() => TellOnce(CheckTabs));
        }
        else if (touched) LookAgain();
        touched = false;
        if (current.Version == "") return;
        var note = current;
        var owner = vault;
        Note? latest = null;
        try { latest = await owner.Call<Note?>("readCurrent", new() { ["path"] = note.Path }); }
        catch (IOException)
        {
            // The core never sent a deletion of it. The folder still tells that the file is gone.
            if (!await owner.Lacks(note.Path)) throw;
        }
        if (owner != vault || current != note || closing || closed || latest?.Version == current.Version) return;
        if (latest == null)
        {
            // Once is enough to say that what is written here has no file any more.
            if (!dirty || waitingExternal != "") await LookForNote(owner, current);
            return;
        }
        if (composing || navigating || dialogOpen) { ScheduleCheck(); return; }
        if (dirty)
        {
            string found = latest.Version;
            // Once is enough for each change. The state goes on saying it.
            if (waitingExternal == found) return;
            // Changes to other lines are joined without a question.
            try { await Save(finished: false); }
            catch (Exception) when (dirty) { }
            if (current != note || !dirty || composing || navigating || dialogOpen) return;
            waitingExternal = found;
            State.Text = Tr("Needs attention");
            Tell(Tr("Another program changed this note while you were writing. Both texts are kept."), "", InfoBarSeverity.Warning);
            SaveAgainSoon();
            return;
        }
        LoadNote(latest, Here, reveal: false);
    }

    private async Task Refresh()
    {
        if (!ready) return;
        EnsurePanels();
        int ticket = ++scanTicket;
        var owner = vault;
        string sort = Sorting switch { FileOrder.Descending => "nameDescending", FileOrder.Modified => "changed", _ => "name" };
        var list = await owner.Call<string[]>("list", new() { ["includeAttachments"] = true, ["sort"] = sort });
        var pages = await owner.Call<string[]>("sourceList");
        var directories = await owner.Call<string[]>("folders", new() { ["sort"] = sort });
        var marked = await owner.Call<string[]>("bookmarks");
        if (ticket != scanTicket || owner != vault) return;
        SetEntries(list);
        sources = pages;
        folders = directories;
        bookmarks = marked.ToHashSet();
        listed = true;
        if (current is { Version.Length: 0 } && !dirty && files.Contains(current.Path, StringComparer.OrdinalIgnoreCase))
        {
            bool shown = session.Tabs.Remove(current.Path);
            current = Blank(ParentPath(current.Path));
            if (shown) session.Tabs.Add(current.Path);
            UpdateTitle();
        }
        if (Query.Text.Trim().Length == 0) RefreshTree();
        await owner.Run("index");
        if (ticket != scanTicket || owner != vault) return;
        Guard(CheckLinks);
        LookAgain();
        if (Query.Text.Trim().Length > 0) await Search();
        await UpdateBacklinks();
    }
    private void Rescan(object sender, RoutedEventArgs e) => Guard(Refresh);
}
