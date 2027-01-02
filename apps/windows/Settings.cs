using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Sanukite.Desktop;

// Enumerate once when opening settings. DirectWrite handles missing glyphs
// in the selected family without installing fonts or touching the registry.
internal static unsafe class InstalledFonts
{
    [StructLayout(LayoutKind.Explicit, Size = 92)]
    private struct LogFont
    {
        [FieldOffset(23)] public byte CharSet;
        [FieldOffset(28)] public fixed char Family[32];
    }

    [DllImport("gdi32.dll")] private static extern nint CreateCompatibleDC(nint source);
    [DllImport("gdi32.dll")] private static extern int DeleteDC(nint dc);
    [DllImport("gdi32.dll", ExactSpelling = true)]
    private static extern int EnumFontFamiliesExW(nint dc, LogFont* filter,
        delegate* unmanaged[Stdcall]<LogFont*, nint, uint, nint, int> callback, nint state, uint flags);

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static int Collect(LogFont* font, nint metrics, uint type, nint state)
    {
        if ((type & 4) != 0 && font->Family[0] is not ('@' or '\0'))
            ((HashSet<string>)GCHandle.FromIntPtr(state).Target!).Add(new string(font->Family));
        return 1;
    }

    private static string[] Enumerate()
    {
        var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { Preferences.DefaultFont, Preferences.DefaultCodeFont };
        var handle = GCHandle.Alloc(names);
        var dc = CreateCompatibleDC(0);
        try
        {
            var filter = new LogFont { CharSet = 1 };
            if (dc != 0) EnumFontFamiliesExW(dc, &filter, &Collect, GCHandle.ToIntPtr(handle), 0);
        }
        finally { handle.Free(); if (dc != 0) DeleteDC(dc); }
        return names.Order(StringComparer.CurrentCultureIgnoreCase).ToArray();
    }
    public static Task<string[]> Families { get; } = Task.Run(Enumerate);
}

public sealed partial class Workspace
{
    private void ApplyEditorSettings()
    {
        var place = ready && panelsReady ? PlaceNow(prefs.Mode == "read") : null;
        Editor.FontFamily = new FontFamily(prefs.Font);
        Editor.FontSize = Math.Clamp(prefs.FontSize, 11, 44);
        Editor.MaxWidth = prefs.LimitWidth ? 880 : double.PositiveInfinity;
        Editor.IsSpellCheckEnabled = prefs.SpellCheck;
        if (prefs.WrapLines != (Editor.TextWrapping == TextWrapping.Wrap))
        {
            Editor.TextWrapping = prefs.WrapLines ? TextWrapping.Wrap : TextWrapping.NoWrap;
            ScrollViewer.SetHorizontalScrollBarVisibility(Editor, prefs.WrapLines ? ScrollBarVisibility.Disabled : ScrollBarVisibility.Auto);
        }
        if (Stats != null)
        {
            Stats.Visibility = Visible(prefs.ShowStats);
            CountSoon();
        }
        ShowEditingTools();
        if (SourceEditor != null) SourceEditor.FontFamily = new FontFamily(prefs.CodeFont);
        previewState = default;
        if (place != null) ShowPlace(place.At, Aim.Below, place.Below);
    }

    private Window? settingsWindow;
    private Action<string>? showSection;
    private bool savingSettings;
    private const string Manual = "https://github.com/hckaye/sanukite/blob/main/docs/windows.md", Notices = "THIRD-PARTY-NOTICES.txt";

    private Task Settings() => ShowSettings("Appearance");

    private async Task ShowSettings(string section)
    {
        if (dialogOpen || composing || sourceComposing || !ready || closing) return;
        var owner = vault;
        var fonts = await InstalledFonts.Families;
        NoteOptions? options = null;
        if (settingsWindow == null && owner == vault)
        {
            try { options = await owner.Call<NoteOptions>("noteOptions"); }
            catch (IOException ex) { Warn(ex); }
        }
        if (vault != owner || dialogOpen || closed || composing || sourceComposing || closing) return;
        if (settingsWindow is { } existing)
        {
            showSection?.Invoke(section);
            if (!IsSmoke) existing.Activate();
            return;
        }

        var frame = new Window();
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        Action leave = () => { };
        var edits = options == null ? null : new OptionEdits(options);
        void Fill(bool again, ConnectionSettings.Form? form = null)
        {
            leave();
            leave = FillSettings(frame, fonts, edits, section, again, form, kept => Fill(true, kept));
        }
        frame.Closed += (_, _) =>
        {
            settingsWindow = null;
            showSection = null;
            leave();
            done.TrySetResult();
            if (!closed && !IsSmoke) window.Activate();
        };
        settingsWindow = frame;
        Fill(false);
        DisplayToolWindow(frame);
        await done.Task;
    }

    // What the fields for daily notes and templates say, and what the core has taken of it.
    private sealed class OptionEdits(NoteOptions options)
    {
        public NoteOptions Kept = options, Wanted = options;
        // Why a value was not taken, by the name of its field.
        public readonly Dictionary<string, string> Refused = [];
        public string Said = "";
        public readonly Dictionary<string, Action<string?>> Fields = [];
        public static readonly (string Name, Func<NoteOptions, string> Value, Func<NoteOptions, string, NoteOptions> With)[] Parts =
        [
            ("Daily notes folder", all => all.DailyFolder, (all, value) => all with { DailyFolder = value }),
            ("Date format", all => all.DateFormat, (all, value) => all with { DateFormat = value }),
            ("Daily note template", all => all.DailyTemplate, (all, value) => all with { DailyTemplate = value }),
            ("Templates folder", all => all.TemplateFolder, (all, value) => all with { TemplateFolder = value })
        ];
    }

    // The core takes the changed values together or none of them. So each one goes by itself with those
    // that are kept already, and a wrong one holds back no other. False while it runs already.
    private async Task<bool> KeepOptions(Vault owner, OptionEdits edits)
    {
        if (savingSettings) return false;
        savingSettings = true;
        try
        {
            NoteOptions tried;
            bool took;
            do
            {
                (tried, took) = (edits.Wanted, false);
                edits.Refused.Clear();
                foreach (var (name, value, with) in OptionEdits.Parts)
                {
                    var next = with(edits.Kept, value(tried));
                    if (next == edits.Kept) continue;
                    try
                    {
                        await owner.Call<NoteOptions>("setNoteOptions", new()
                        {
                            ["dailyFolder"] = next.DailyFolder, ["dailyTemplate"] = next.DailyTemplate,
                            ["templateFolder"] = next.TemplateFolder, ["dateFormat"] = next.DateFormat
                        });
                        (edits.Kept, took) = (next, true);
                    }
                    catch (IOException error) { edits.Refused[name] = error.Message; }
                }
            }
            while (edits.Wanted != tried || took && edits.Refused.Count > 0);
            // A folder or a template that was kept can be gone meanwhile. The core lets the others through.
            foreach (var (name, value, _) in OptionEdits.Parts)
                if (name != "Date format" && value(edits.Kept) is { Length: > 0 } path && !Path.Exists(Path.Combine(owner.Root, path)))
                    edits.Refused.TryAdd(name, Tr(name == "Daily note template" ? "Note not found." : "Folder not found."));
            return true;
        }
        finally { savingSettings = false; }
    }

    // Every choice applies at once. Another language builds the window again. Returns what to do
    // when the page goes away.
    private Action FillSettings(Window frame, string[] fonts, OptionEdits? edits, string start, bool again,
        ConnectionSettings.Form? form, Action<ConnectionSettings.Form?> rebuild)
    {
        var owner = vault;
        var connection = new ConnectionSettings(this, form);
        edits?.Fields.Clear();
        var paints = new List<Action>();
        // The colours come from the main window, so they are taken again when its theme changes.
        void Paint(Action set) { set(); paints.Add(set); }
        var surface = new Grid { RequestedTheme = prefs.Theme };
        Paint(() => surface.Background = Themed("CanvasBrush"));
        // As wide as the longest name of a section, in either language.
        surface.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto, MinWidth = 206, MaxWidth = 320 });
        surface.ColumnDefinitions.Add(new ColumnDefinition());
        surface.RowDefinitions.Add(new RowDefinition());
        surface.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var side = new Grid { BorderThickness = new(0,0,1,0), Padding = new(12,20,12,14), RowSpacing = 14 };
        Paint(() => { side.Background = Themed("PanelBrush"); side.BorderBrush = Themed("RuleBrush"); });
        side.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        side.RowDefinitions.Add(new RowDefinition());
        side.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Grid.SetRowSpan(side, 2);
        surface.Children.Add(side);
        var search = new TextBox { PlaceholderText = Tr("Search settings"), IsSpellCheckEnabled = false };
        AutomationProperties.SetName(search, Tr("Search settings"));
        side.Children.Add(search);
        var menu = new ListView { SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(menu, Tr("Settings sections"));
        Grid.SetRow(menu, 1);
        side.Children.Add(menu);

        var folderTitle = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        folderTitle.Children.Add(new FontIcon { Glyph = "\uE8B7", FontSize = 15 });
        folderTitle.Children.Add(new TextBlock { Text = Tr("Settings folder"), TextTrimming = TextTrimming.CharacterEllipsis });
        var openFolder = ToolButton(folderTitle, Tr("Open settings folder"), async () =>
        {
            Directory.CreateDirectory(Preferences.Home);
            await Windows.System.Launcher.LaunchFolderPathAsync(Preferences.Home);
        });
        ToolTipService.SetToolTip(openFolder, Preferences.SettingsFile);
        Grid.SetRow(openFolder, 2);
        side.Children.Add(openFolder);

        var pages = new StackPanel { Spacing = 24, Padding = new(28,22,30,24), MaxWidth = 790, HorizontalAlignment = HorizontalAlignment.Stretch };
        var scroll = new ScrollViewer { Content = pages, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        Grid.SetColumn(scroll, 1);
        surface.Children.Add(scroll);

        var error = Label("");
        error.Visibility = Visibility.Collapsed;
        error.Margin = new(28,10,28,14);
        Grid.SetColumn(error, 1);
        Grid.SetRow(error, 1);
        surface.Children.Add(error);
        // Below the settings while they are open. Afterwards in the main window.
        void Tell(Exception problem)
        {
            if (settingsWindow != frame) { Warn(problem); return; }
            error.Text = problem.Message;
            error.Visibility = Visibility.Visible;
            Announce(error, problem.Message, urgent: true);
        }
        async void Do(Func<Task> work)
        {
            try { error.Visibility = Visibility.Collapsed; await work(); }
            catch (Exception ex) { Tell(ex); }
        }
        void Keep()
        {
            try { if (!IsSmoke) prefs.Persist(); }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { Tell(ex); }
        }
        void KeepLook()
        {
            ApplyEditorSettings();
            Schedule(syntax, 1);
            Keep();
        }

        var empty = new TextBlock { Text = Tr("No results"), HorizontalAlignment = HorizontalAlignment.Center, Margin = new(0, 150, 0, 0) };
        Paint(() => empty.Foreground = Themed("MutedBrush"));
        var groups = new List<(string Key, StackPanel Page, List<(string Name, FrameworkElement Row)> Rows)>();
        void Section(string key, string glyph)
        {
            string name = Tr(key);
            var tab = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
            tab.Children.Add(new FontIcon { Glyph = glyph, FontSize = 16 });
            tab.Children.Add(new TextBlock { Text = name, VerticalAlignment = VerticalAlignment.Center });
            var item = new ListViewItem { Content = tab };
            AutomationProperties.SetName(item, name);
            menu.Items.Add(item);
            var section = new StackPanel { Spacing = 6 };
            section.Children.Add(new TextBlock { Text = name, FontSize = 23, FontWeight = FontWeights.SemiBold,
                Margin = new Thickness(0, 2, 0, 8) });
            pages.Children.Add(section);
            groups.Add((key, section, []));
        }
        void Block(string name, FrameworkElement content)
        {
            groups[^1].Page.Children.Add(content);
            groups[^1].Rows.Add((name, content));
        }
        void Setting(string name, FrameworkElement control, Action? reset = null, Func<bool>? changed = null, string? hint = null)
        {
            var row = new Grid { ColumnSpacing = 10, Padding = new Thickness(0, 6, 0, 6), MinHeight = 44,
                BorderThickness = new Thickness(0,0,0,1) };
            Paint(() => row.BorderBrush = Themed("RuleBrush"));
            // The arrow stands before the control, so every control ends at the same edge.
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(32) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var title = new TextBlock { Text = name, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
            if (hint == null) row.Children.Add(title);
            else
            {
                var more = new TextBlock { Text = hint, FontSize = 12, TextWrapping = TextWrapping.Wrap };
                Paint(() => more.Foreground = Themed("MutedBrush"));
                var words = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
                words.Children.Add(title);
                words.Children.Add(more);
                row.Children.Add(words);
                AutomationProperties.SetHelpText(control, hint);
            }
            control.MaxWidth = 222;
            control.HorizontalAlignment = HorizontalAlignment.Right;
            control.VerticalAlignment = VerticalAlignment.Center;
            // Text says itself. A name would hide it from a screen reader.
            if (control is not TextBlock) AutomationProperties.SetName(control, name);
            Grid.SetColumn(control, 2);
            row.Children.Add(control);
            if (reset != null)
            {
                var button = ToolButton(new FontIcon { Glyph = "\uE777", FontSize = 13 },
                    Tr("Reset {0}", name), () =>
                    {
                        // The arrow leaves with the change, so the keyboard goes to what it changed.
                        reset();
                        (control as Control)?.Focus(FocusState.Programmatic);
                        return Task.CompletedTask;
                    });
                void RefreshReset() => button.Visibility = Visible(changed?.Invoke() != false);
                switch (control)
                {
                    case ComboBox input: input.SelectionChanged += (_, _) => RefreshReset(); break;
                    case ToggleSwitch input: input.Toggled += (_, _) => RefreshReset(); break;
                    case TextBox input: input.TextChanged += (_, _) => RefreshReset(); break;
                    case AutoSuggestBox input: input.TextChanged += (_, _) => RefreshReset(); break;
                    case Button input: input.RegisterPropertyChangedCallback(ContentControl.ContentProperty, (_, _) => RefreshReset()); break;
                    case NumberBox input: input.ValueChanged += (_, _) => RefreshReset(); break;
                }
                RefreshReset();
                Grid.SetColumn(button, 1);
                row.Children.Add(button);
            }
            Block(name, row);
        }
        ComboBox Choice(string name, string[] choices, int selected, int initial, Action<int> apply)
        {
            int last = selected >= 0 ? selected : initial;
            var combo = new ComboBox { ItemsSource = choices, Width = 222, IsTextSearchEnabled = true, SelectedIndex = last };
            combo.SelectionChanged += (_, _) =>
            {
                if (combo.SelectedIndex < 0 || combo.SelectedIndex == last) return;
                apply(last = combo.SelectedIndex);
            };
            Setting(name, combo, () => combo.SelectedIndex = initial, () => combo.SelectedIndex != initial);
            return combo;
        }
        void SwitchSetting(string name, bool enabled, bool initial, Action<bool> apply, string? hint = null)
        {
            var toggle = new ToggleSwitch { IsOn = enabled, OnContent = "", OffContent = "", MinWidth = 44 };
            toggle.Toggled += (_, _) => apply(toggle.IsOn);
            Setting(name, toggle, () => toggle.IsOn = initial, () => toggle.IsOn != initial, hint);
        }

        Section("Appearance", "\uE790");
        var language = Choice(Tr("Language"), [Tr("System default"), "日本語", "English"],
            prefs.Language switch { "ja" => 1, "en" => 2, _ => 0 }, 0, index =>
            {
                prefs.Language = index switch { 1 => "ja", 2 => "en", _ => "system" };
                Keep();
                if (!ChangeLanguage()) return;
                // The box that changed is part of what is built again.
                frame.DispatcherQueue.TryEnqueue(() => { if (settingsWindow == frame) rebuild(connection.Unfinished); });
            });
        Choice(Tr("Theme"), [Tr("System default"), Tr("Light"), Tr("Dark")], (int)prefs.Theme, 0, index =>
        {
            surface.RequestedTheme = Shell.RequestedTheme = prefs.Theme = (ElementTheme)index;
            if (graphWindow?.Content is Grid graph) graph.RequestedTheme = prefs.Theme;
            Keep();
        });
        var sample = new TextBlock { Text = "Aa Bb 123   あいうえお 漢字", TextWrapping = TextWrapping.Wrap };
        var source = new TextBlock { Text = "let total = 42", TextWrapping = TextWrapping.Wrap };
        void Preview()
        {
            sample.FontFamily = new FontFamily(prefs.Font);
            source.FontFamily = new FontFamily(prefs.CodeFont);
            sample.FontSize = source.FontSize = prefs.FontSize;
            sample.LineHeight = source.LineHeight = prefs.FontSize * 1.7 * prefs.LineSpacing / Preferences.DefaultLineSpacing;
        }
        Choice(Tr("Text font"), fonts, Array.IndexOf(fonts, prefs.Font), Array.IndexOf(fonts, Preferences.DefaultFont),
            index => { prefs.Font = fonts[index]; Preview(); KeepLook(); });
        Choice(Tr("Code font"), fonts, Array.IndexOf(fonts, prefs.CodeFont), Array.IndexOf(fonts, Preferences.DefaultCodeFont),
            index => { prefs.CodeFont = fonts[index]; Preview(); KeepLook(); });
        var size = new NumberBox { Minimum = 11, Maximum = 44, SmallChange = 1, Value = Editor.FontSize,
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, Width = 132 };
        size.ValueChanged += (_, _) =>
        {
            // An empty box keeps the size that is in use.
            if (!double.IsFinite(size.Value) || size.Value == prefs.FontSize) return;
            prefs.FontSize = size.Value;
            Preview();
            KeepLook();
        };
        Setting(Tr("Font size"), size, () => size.Value = Preferences.DefaultFontSize, () => size.Value != Preferences.DefaultFontSize);
        var spacing = new NumberBox { Minimum = 1.3, Maximum = 2.2, SmallChange = 0.1, Value = prefs.LineSpacing,
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, Width = 132 };
        spacing.ValueChanged += (_, _) =>
        {
            double value = Math.Round(spacing.Value, 1);
            if (!double.IsFinite(value) || value == prefs.LineSpacing) return;
            prefs.LineSpacing = value;
            Respace();
            Preview();
            KeepLook();
        };
        Setting(Tr("Line spacing"), spacing, () => spacing.Value = Preferences.DefaultLineSpacing,
            () => Math.Round(spacing.Value, 1) != Preferences.DefaultLineSpacing);
        var preview = new Border { BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(7), Padding = new Thickness(16,12,16,12),
            Child = Column(sample, source), Margin = new Thickness(0,5,0,8) };
        Paint(() =>
        {
            preview.Background = Themed("PanelBrush");
            preview.BorderBrush = Themed("RuleBrush");
            source.Foreground = Themed("MutedBrush");
        });
        groups[^1].Page.Children.Add(preview);
        Preview();
        SwitchSetting(Tr("Limit line width"), prefs.LimitWidth, false, on => { prefs.LimitWidth = on; KeepLook(); });
        SwitchSetting(Tr("Show character count"), prefs.ShowStats, true, on => { prefs.ShowStats = on; KeepLook(); });
        SwitchSetting(Tr("Show editing toolbar"), prefs.ShowTools, true, on => { prefs.ShowTools = on; KeepLook(); });

        Section("Editor", "\uE70F");
        string[] views = ["live", "source", "split", "read"];
        Choice(Tr("Default view"), views.Select(ModeName).ToArray(), Array.IndexOf(views, prefs.DefaultView ?? prefs.Mode), 0, index =>
        {
            prefs.DefaultView = views[index];
            if (sheetVisible) prefs.Mode = views[index];
            else SelectMode(views[index], focus: false);
            Keep();
        });
        SwitchSetting(Tr("Continue lists on Enter"), prefs.ContinueLists, true, on => { prefs.ContinueLists = on; Keep(); });
        SwitchSetting(Tr("Paste web pages as Markdown"), prefs.PasteMarkdown, true, on => { prefs.PasteMarkdown = on; Keep(); },
            Tr("Headings, lists, links and tables keep their form."));
        SwitchSetting(Tr("Wrap long lines"), prefs.WrapLines, true, on => { prefs.WrapLines = on; KeepLook(); });
        int[] steps = [2,4,8], delays = [300,500,1000,2000];
        Choice(Tr("Indent size"), ["2", "4", "8"], Array.IndexOf(steps, prefs.TabSize), 1,
            index => { prefs.TabSize = steps[index]; Keep(); });
        SwitchSetting(Tr("Spell check"), prefs.SpellCheck, false, on => { prefs.SpellCheck = on; KeepLook(); });
        // An earlier version had other steps. Its delay stays until someone chooses another one.
        Choice(Tr("Auto-save delay"), ["300 ms","500 ms","1 s","2 s"],
            Array.IndexOf(delays, delays.MinBy(step => Math.Abs(step - prefs.AutoSaveDelay))), 0,
            index => { prefs.AutoSaveDelay = delays[index]; Keep(); });

        Section("Files and links", "\uE8B7");
        Choice(Tr("New note location"), [Tr("Vault root"),Tr("Current folder")], session.NewNoteInFolder ? 1 : 0, 0,
            index => { session.NewNoteInFolder = index == 1; Keep(); });
        var attachments = new TextBox { Text = session.AttachmentFolder, Width = 222, PlaceholderText = Tr("Vault root") };
        attachments.TextChanged += (_, _) =>
        {
            string folder = attachments.Text.Trim().TrimEnd('/');
            bool valid = folder.Length == 0 || folder.Split('/').All(IsValidName);
            attachments.Description = valid ? null : Tr("Invalid folder name");
            if (valid && owner == vault) session.AttachmentFolder = folder;
        };
        attachments.LostFocus += (_, _) => Keep();
        Setting(Tr("Attachment folder"), attachments, () => attachments.Text = Tr("Attachments"),
            () => attachments.Text != Tr("Attachments"));
        Choice(Tr("Sort by"), SortLabels, (int)Sorting, 0, index => SortBy((FileOrder)index));
        SwitchSetting(Tr("Show attachments"), session.ShowAttachments, false, on => { if (owner == vault) ShowAttachments(on); });
        var path = Label(vault.Root);
        path.FontSize = 13;
        Block(Tr("Vault location"), Column(Subheading(Tr("Vault location")), path));
        var settingsPath = Label(Preferences.SettingsFile);
        settingsPath.FontSize = 13;
        Block(Tr("Settings file") + " session.json", Column(Subheading(Tr("Settings file")), settingsPath));

        // The fields that name a folder or a note are written when someone leaves them.
        // What is wrong stands below its field until it is right, and is sent again each time.
        async Task KeepAll()
        {
            if (edits == null || !await KeepOptions(owner, edits)) return;
            foreach (var (name, show) in edits.Fields) show(edits.Refused.GetValueOrDefault(name));
            string wrong = string.Join("\n", edits.Refused.Select(one => $"{Tr(one.Key)}: {one.Value}"));
            if (wrong != "" && settingsWindow != frame) Message(wrong, InfoBarSeverity.Error);
            else if (wrong != "" && wrong != edits.Said) Announce(pages, wrong, urgent: true);
            edits.Said = wrong;
        }
        if (edits != null)
        {
            var options = edits.Wanted;
            Section("Daily notes and templates", "\uE787");
            void PathField(string key, string value, string hint, Func<string[]> paths, Func<string, NoteOptions> with)
            {
                var field = new AutoSuggestBox { Text = value, PlaceholderText = hint, Width = 222 };
                void UpdatePaths() => field.ItemsSource = paths()
                    .Where(p => p.Contains(field.Text.Trim(), StringComparison.CurrentCultureIgnoreCase))
                    .Take(60).ToArray();
                edits.Fields[key] = problem => field.Description = problem;
                edits.Fields[key](edits.Refused.GetValueOrDefault(key));
                field.GotFocus += (_, _) => { UpdatePaths(); field.IsSuggestionListOpen = true; };
                field.TextChanged += (_, e) =>
                {
                    edits.Wanted = with(field.Text.Trim());
                    if (e.Reason == AutoSuggestionBoxTextChangeReason.UserInput) UpdatePaths();
                };
                field.SuggestionChosen += (_, e) => field.Text = (string)e.SelectedItem;
                field.LostFocus += (_, _) => Do(KeepAll);
                Setting(Tr(key), field, () => { edits.Wanted = with(field.Text = ""); Do(KeepAll); }, () => field.Text.Length != 0);
            }
            var dates = new[] { "YYYY-MM-DD", "YYYYMMDD", "YYYY/MM/YYYY-MM-DD", "YYYY年MM月DD日" };
            PathField("Daily notes folder", options.DailyFolder, Tr("Vault root"), () => folders,
                text => edits.Wanted with { DailyFolder = text.TrimEnd('/') });
            var date = Choice(Tr("Date format"), dates, Array.IndexOf(dates, options.DateFormat), 0,
                index => { edits.Wanted = edits.Wanted with { DateFormat = dates[index] }; Do(KeepAll); });
            edits.Fields["Date format"] = problem => date.Description = problem;
            // A note is called by its name here too. Its file has the ending.
            PathField("Daily note template", PlainPath(options.DailyTemplate), Tr("None"), () => files.Select(PlainPath).ToArray(),
                text => edits.Wanted with { DailyTemplate = text.Length == 0 || PlainPath(text) != text ? text : text + ".md" });
            PathField("Templates folder", options.TemplateFolder, Tr("Automatic"), () => folders,
                text => edits.Wanted with { TemplateFolder = text.TrimEnd('/') });
        }

        Section("Sync", "\uE895");
        var connect = new Button { Content = Tr("Open"), MinWidth = 100 };
        connect.Click += (_, _) =>
        {
            frame.Close();
            Guard(SyncPanel);
        };
        Setting(Tr("Sync and conflicts"), connect);

        Section("AI", "\uE8BD");
        // Half of an address is no connection, so this one part waits for its button.
        var save = new Button { Content = Tr("Save"), MinWidth = 100, IsEnabled = connection.CanSave,
            Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        connection.Changed = () => save.IsEnabled = connection.CanSave && !savingSettings;
        save.Click += (_, _) => Do(Connect);
        Setting(Tr("AI provider"), connection.Service);
        Block(string.Join(" ", Tr("AI settings"), Tr("AI provider"), Tr("OpenAI-compatible API"),
            Tr("Endpoint URL"), Tr("API type"), Tr("API key (optional)"), Tr("Model ID"), Tr("Fetch models"),
            Tr("Connection"), "endpoint API key model Chat Completions Responses Codex Claude Gemini"), Column(connection.View, save));
        async Task Connect()
        {
            if (savingSettings || settingsWindow != frame || closed || owner != vault) return;
            if (dialogOpen || navigating || closing || composing || sourceComposing)
                throw new IOException(Tr("Finish editing in the main window first."));
            savingSettings = true;
            scroll.IsEnabled = false;
            try
            {
                if (!await connection.Apply()) return;
                if (connection.ShowPanel) await ShowConnection();
                Keep();
            }
            finally
            {
                savingSettings = false;
                if (settingsWindow == frame) { scroll.IsEnabled = true; save.IsEnabled = connection.CanSave; }
            }
            frame.Close();
            if (!connection.ShowPanel) return;
            if (UsesApi && SelectedModel == "") AgentModel.Focus(FocusState.Programmatic);
            else Prompt.Focus(FocusState.Programmatic);
        }

        Section("Keyboard shortcuts", "\uE765");
        var commands = Commands();
        var keyEditor = new ShortcutEditor(commands, prefs, error);
        keyEditor.Changed = () =>
        {
            prefs.KeyBindings = new(keyEditor.Changes);
            RefreshWords();
            Keep();
        };
        foreach (var command in commands)
        {
            var button = keyEditor.EditorFor(command);
            Setting(command.Title.Split("   ", 2)[0], button, () => keyEditor.Reset(command, button), () => keyEditor.Customized(command));
        }
        foreach (var (name, keys) in new[]
        {
            (Tr("Open a tab by its place"), "Ctrl+1 – Ctrl+8"), (Tr("Last tab"), "Ctrl+9"),
            (Tr("Toggle a task or follow a link"), "Ctrl+Enter"), (Tr("Indent a list item"), "Tab"),
            (Tr("Outdent a list item"), "Shift+Tab"), (Tr("Menu of a note or folder"), "Shift+F10")
        }) Setting(name, new TextBlock { Text = keys });

        Section("Help", "\uE897");
        Button Help(string name, Action open)
        {
            var button = new Button { Content = name };
            button.Click += (_, _) => open();
            return button;
        }
        Block(string.Join(" ", Tr("About Sanukite"), Tr("Manual"), Tr("Keyboard shortcuts"), Tr("Licences of the parts")), Column(
            Label(Tr("Version {0}", typeof(App).Assembly.GetName().Version?.ToString(3))),
            Label(Tr("Notes stay on your devices as Markdown files. Sync and AI are used only when you set them up.")),
            Label(Tr("Licensed under the Apache License 2.0.")),
            Help(Tr("Manual"), () => Do(() => OpenWeb(Manual))),
            Help(Tr("Keyboard shortcuts"), () => Show("Keyboard shortcuts")),
            Help(Tr("Licences of the parts"), () => Do(OpenLicences))));

        pages.Children.Add(empty);
        void Display()
        {
            int index = menu.SelectedIndex;
            string query = search.Text.Trim();
            bool found = false;
            for (int i = 0; i < groups.Count; i++)
            {
                var (key, section, rows) = groups[i];
                bool all = query.Length == 0 ? i == index : Tr(key).Contains(query, StringComparison.CurrentCultureIgnoreCase);
                bool match = all;
                foreach (var (label, row) in rows)
                {
                    bool show = all || query.Length > 0 && label.Contains(query, StringComparison.CurrentCultureIgnoreCase);
                    row.Visibility = Visible(show);
                    match |= show;
                }
                section.Visibility = Visible(match);
                found |= match;
            }
            preview.Visibility = Visible(query.Length == 0 || groups[0].Rows.Any(pair =>
                pair.Row.Visibility == Visibility.Visible && (pair.Name == Tr("Text font") ||
                pair.Name == Tr("Code font") || pair.Name == Tr("Font size") || pair.Name == Tr("Line spacing"))));
            empty.Visibility = Visible(!found);
            scroll.ChangeView(null, 0, null, true);
        }
        void Show(string key)
        {
            search.Text = "";
            menu.SelectedIndex = Math.Max(0, groups.FindIndex(group => group.Key == key));
            Display();
        }
        menu.SelectionChanged += (_, _) => { search.Text = ""; Display(); };
        menu.IsItemClickEnabled = true;
        menu.ItemClick += (_, _) => search.Text = "";
        search.TextChanged += (_, _) => Display();
        Show(again ? "Appearance" : start);
        surface.KeyDown += (_, e) =>
        {
            if (e.Key == Windows.System.VirtualKey.Escape) frame.Close();
            else if (e.Key == Windows.System.VirtualKey.F && IsKeyDown(Windows.System.VirtualKey.Control)) search.Focus(FocusState.Keyboard);
            else return;
            e.Handled = true;
        };
        if (again) surface.Loaded += (_, _) => language.Focus(FocusState.Programmatic);
        Windows.Foundation.TypedEventHandler<FrameworkElement, object> recolor = (_, _) =>
        {
            foreach (var paint in paints) paint();
            DarkCaption(frame);
        };
        Shell.ActualThemeChanged += recolor;
        showSection = Show;
        frame.Title = Tr("Settings") + "  ·  Sanukite";
        frame.Content = surface;
        return () =>
        {
            Shell.ActualThemeChanged -= recolor;
            connection.Close();
            Keep();
            Guard(KeepAll);
        };
    }

    // Returns false when the words stay as they are, as with the language of the system.
    private bool ChangeLanguage()
    {
        string previous = UiText.Language;
        UiText.Configure(prefs.Language);
        if (previous == UiText.Language) return false;
        syncLabel = session.Peer == null ? Tr("Saved") : Tr("Checking sync…");
        VaultLabel.Text = vault.Name;
        ScheduleSync();
        if (agentConfigured)
        {
            LocalizeChoices();
            if (showAgent) Guard(CheckAgents);
        }
        RefreshWords();
        previewState = default;
        Schedule(syntax, 1);
        return true;
    }

    // The bindings write the first words of every control again, so the current ones follow.
    private void RefreshWords()
    {
        listedTargets = null;
        ConfigureShortcuts();
        Bindings.Update();
        UpdateTitle();
        ShowState();
        Layout();
        RefreshTree();
        Guard(UpdateBacklinks);
        Guard(CountSuggestions);
    }

    private async Task ShowConnection()
    {
        if (agentConfigured)
        {
            LocalizeChoices();
            if (showAgent) await CheckAgents();
        }
        focused = false;
        if (showAgent) Layout();
        else await ToggleAgent();
    }

    // The packages have the list in the folder above the app.
    private static async Task OpenLicences()
    {
        string? list = new[] { AppContext.BaseDirectory, Path.Combine(AppContext.BaseDirectory, "..") }
            .Select(folder => Path.GetFullPath(Path.Combine(folder, Notices))).FirstOrDefault(File.Exists);
        if (list == null) throw new IOException(Tr("This build has no list. Packages of Sanukite contain it."));
        await Windows.System.Launcher.LaunchFileAsync(await Windows.Storage.StorageFile.GetFileFromPathAsync(list));
    }

    private void DarkCaption(Window frame)
    {
        int dark = Shell.ActualTheme == ElementTheme.Dark ? 1 : 0;
        _ = DwmSetWindowAttribute(WinRT.Interop.WindowNative.GetWindowHandle(frame), 20, in dark, sizeof(int));
    }

    private void DisplayToolWindow(Window frame)
    {
        var area = Microsoft.UI.Windowing.DisplayArea.GetFromWindowId(AppWindow.Id, Microsoft.UI.Windowing.DisplayAreaFallback.Nearest).WorkArea;
        var bounds = AppWindow.Position;
        double scale = XamlRoot.RasterizationScale;
        int w = Math.Min(area.Width, (int)(920 * scale));
        int h = Math.Min(area.Height, (int)(676 * scale));
        var presenter = Microsoft.UI.Windowing.OverlappedPresenter.Create();
        presenter.PreferredMinimumWidth = Math.Min(w, (int)(716 * scale));
        presenter.PreferredMinimumHeight = Math.Min(h, (int)(456 * scale));
        frame.AppWindow.SetPresenter(presenter);
        int x = Math.Clamp(bounds.X + (AppWindow.Size.Width - w) / 2, area.X, area.X + area.Width - w);
        int y = Math.Clamp(bounds.Y + (AppWindow.Size.Height - h) / 2, area.Y, area.Y + area.Height - h);
        frame.AppWindow.MoveAndResize(new(x, y, w, h));
        DarkCaption(frame);
        if (IsSmoke) { frame.AppWindow.Show(false); frame.AppWindow.Hide(); }
        else frame.Activate();
    }
}
