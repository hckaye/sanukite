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
        Editor.FontFamily = new FontFamily(prefs.Font);
        Editor.FontSize = Math.Clamp(prefs.FontSize, 11, 44);
        Editor.MaxWidth = prefs.LimitWidth ? 880 : double.PositiveInfinity;
        Editor.IsSpellCheckEnabled = prefs.SpellCheck;
        if (Stats != null) Stats.Visibility = Visible(prefs.ShowStats);
        if (EditingTools != null) EditingTools.Visibility = Visible(prefs.ShowTools);
        if (SourceEditor != null) SourceEditor.FontFamily = new FontFamily(prefs.CodeFont);
        previewState = default;
    }

    private Window? settingsWindow;
    private Action? showConnectionSettings;
    private bool savingSettings;

    private Task Settings() => ShowSettings(false);

    private async Task ShowSettings(bool ai)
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
            if (ai) showConnectionSettings?.Invoke();
            if (!IsSmoke) existing.Activate();
            return;
        }

        var surface = new Grid { RequestedTheme = prefs.Theme, Background = Themed("CanvasBrush") };
        surface.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(206) });
        surface.ColumnDefinitions.Add(new ColumnDefinition());
        surface.RowDefinitions.Add(new RowDefinition());
        surface.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var side = new Grid { Background = Themed("PanelBrush"), BorderBrush = Themed("RuleBrush"),
            BorderThickness = new(0,0,1,0), Padding = new(12,20,12,14), RowSpacing = 14 };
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

        var saveButton = new Button { Content = Tr("Save"), MinWidth = 100, Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        var cancel = new Button { Content = Tr("Cancel"), MinWidth = 100 };
        var actions = new StackPanel { HorizontalAlignment = HorizontalAlignment.Right, Orientation = Orientation.Horizontal, Spacing = 10 };
        actions.Children.Add(saveButton);
        actions.Children.Add(cancel);
        var error = Label("");
        error.Visibility = Visibility.Collapsed;
        var footer = new Border { BorderBrush = Themed("RuleBrush"), BorderThickness = new(0,1,0,0), Padding = new(24,14,28,14),
            Child = Column(error, actions) };
        Grid.SetColumn(footer, 1);
        Grid.SetRow(footer, 1);
        surface.Children.Add(footer);
        var groups = new List<(string Title, StackPanel Page, List<(string Name, FrameworkElement Row)> Rows)>();
        void Section(string name, string glyph)
        {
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
            groups.Add((name, section, []));
        }
        void Setting(string name, FrameworkElement control, Action? reset = null, Func<bool>? changed = null)
        {
            var row = new Grid { ColumnSpacing = 10, Padding = new Thickness(0, 6, 0, 6), MinHeight = 44,
                BorderBrush = Themed("RuleBrush"), BorderThickness = new Thickness(0,0,0,1) };
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.15, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(32) });
            var title = new TextBlock { Text = name, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(title);
            control.MaxWidth = 222;
            control.HorizontalAlignment = HorizontalAlignment.Right;
            control.VerticalAlignment = VerticalAlignment.Center;
            AutomationProperties.SetName(control, name);
            Grid.SetColumn(control, 1);
            row.Children.Add(control);
            if (reset != null)
            {
                var button = ToolButton(new FontIcon { Glyph = "\uE777", FontSize = 13 },
                    Tr("Reset {0}", name), () => { reset(); return Task.CompletedTask; });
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
                Grid.SetColumn(button, 2);
                row.Children.Add(button);
            }
            var group = groups[^1];
            group.Page.Children.Add(row);
            group.Rows.Add((name,row));
        }
        ComboBox Choice(string name, string[] choices, int selected, int initial)
        {
            var combo = new ComboBox { ItemsSource = choices, Width = 222, IsTextSearchEnabled = true,
                SelectedIndex = selected >= 0 ? selected : initial };
            Setting(name, combo, () => combo.SelectedIndex = initial, () => combo.SelectedIndex != initial);
            return combo;
        }
        ToggleSwitch SwitchSetting(string name, bool enabled, bool initial)
        {
            var toggle = new ToggleSwitch { IsOn = enabled, OnContent = "", OffContent = "", MinWidth = 44 };
            Setting(name, toggle, () => toggle.IsOn = initial, () => toggle.IsOn != initial);
            return toggle;
        }

        Section(Tr("Appearance"), "\uE790");
        var language = Choice(Tr("Language"), [Tr("System"), "日本語", "English"],
            prefs.Language switch { "ja" => 1, "en" => 2, _ => 0 }, 0);
        var theme = Choice(Tr("Theme"), [Tr("System"), Tr("Light"), Tr("Dark")], (int)prefs.Theme, 0);
        var body = Choice(Tr("Text font"), fonts, Array.IndexOf(fonts, prefs.Font), Array.IndexOf(fonts, Preferences.DefaultFont));
        var code = Choice(Tr("Code font"), fonts, Array.IndexOf(fonts, prefs.CodeFont), Array.IndexOf(fonts, Preferences.DefaultCodeFont));
        var size = new NumberBox { Minimum = 11, Maximum = 44, SmallChange = 1, Value = Editor.FontSize,
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, Width = 132 };
        Setting(Tr("Font size"), size, () => size.Value = 17, () => size.Value != 17);
        var sample = new TextBlock { Text = "Aa Bb 123   あいうえお 漢字", TextWrapping = TextWrapping.Wrap };
        var source = new TextBlock { Text = "let total = 42", Foreground = Themed("MutedBrush"), TextWrapping = TextWrapping.Wrap };
        var preview = new Border { Background = Themed("PanelBrush"), BorderBrush = Themed("RuleBrush"),
            BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(7), Padding = new Thickness(16,12,16,12),
            Child = Column(sample, source), Margin = new Thickness(0,5,0,8) };
        groups[^1].Page.Children.Add(preview);
        void Preview()
        {
            sample.FontFamily = new FontFamily((string)body.SelectedItem);
            source.FontFamily = new FontFamily((string)code.SelectedItem);
            sample.FontSize = source.FontSize = double.IsFinite(size.Value) ? size.Value : 17;
        }
        body.SelectionChanged += (_, _) => Preview();
        code.SelectionChanged += (_, _) => Preview();
        size.ValueChanged += (_, _) => Preview();
        Preview();
        var stats = SwitchSetting(Tr("Show character count"), prefs.ShowStats, true);
        var toolbar = SwitchSetting(Tr("Show editing toolbar"), prefs.ShowTools, true);

        Section(Tr("Editor"), "\uE70F");
        var readable = SwitchSetting(Tr("Limit line width"), prefs.LimitWidth, false);
        var spell = SwitchSetting(Tr("Spell check"), prefs.SpellCheck, false);
        var indent = SwitchSetting(Tr("Continue lists on Enter"), prefs.ContinueLists, true);
        var tab = Choice(Tr("Indent size"), ["2", "4", "8"], Array.IndexOf(new[] { 2,4,8 }, prefs.TabSize), 1);
        int[] delays = [250,450,1000,2000];
        var save = Choice(Tr("Auto-save delay"), ["250 ms","450 ms","1 s","2 s"], Array.IndexOf(delays, prefs.AutoSaveDelay), 1);
        Section(Tr("Files and links"), "\uE8B7");
        var newNote = Choice(Tr("New note location"), [Tr("Vault root"),Tr("Current folder")], session.NewNoteInFolder ? 1 : 0, 0);
        var attachments = new TextBox { Text = session.AttachmentFolder, Width = 222, PlaceholderText = Tr("Vault root") };
        Setting(Tr("Attachment folder"), attachments, () => attachments.Text = Tr("Attachments"),
            () => attachments.Text != Tr("Attachments"));
        var sort = Choice(Tr("Sort by"), [Tr("Name (A–Z)"), Tr("Name (Z–A)"), Tr("Last modified")], (int)prefs.Order, 0);
        var path = Label(vault.Root);
        path.FontSize = 13;
        var location = Column(Subheading(Tr("Vault location")),path);
        groups[^1].Page.Children.Add(location);
        groups[^1].Rows.Add((Tr("Vault location"), location));

        var settingsPath = Label(Preferences.SettingsFile);
        settingsPath.FontSize = 13;
        var file = Column(Subheading(Tr("Settings file")), settingsPath);
        groups[^1].Page.Children.Add(file);
        groups[^1].Rows.Add((Tr("Settings file") + " session.json", file));

        Func<NoteOptions>? readOptions = null;
        if (options != null)
        {
            Section(Tr("Daily notes and templates"), "\uE787");
            AutoSuggestBox PathField(string name, string value, string hint, Func<string[]> paths)
            {
                var field = new AutoSuggestBox { Text = value, PlaceholderText = hint, Width = 222 };
                void UpdatePaths() => field.ItemsSource = paths()
                    .Where(p => p.Contains(field.Text.Trim(), StringComparison.CurrentCultureIgnoreCase))
                    .Take(60).ToArray();
                field.GotFocus += (_, _) => { UpdatePaths(); field.IsSuggestionListOpen = true; };
                field.TextChanged += (_, e) =>
                {
                    if (e.Reason == AutoSuggestionBoxTextChangeReason.UserInput) UpdatePaths();
                };
                field.SuggestionChosen += (_, e) => field.Text = (string)e.SelectedItem;
                Setting(name, field, () => field.Text = "", () => field.Text.Length != 0);
                return field;
            }
            var dates = new[] { "YYYY-MM-DD", "YYYYMMDD", "YYYY/MM/YYYY-MM-DD", "YYYY年MM月DD日" };
            var dailyFolder = PathField(Tr("Daily notes folder"), options.DailyFolder, Tr("Vault root"), () => folders);
            var format = Choice(Tr("Date format"), dates, Array.IndexOf(dates, options.DateFormat), 0);
            var dailyTemplate = PathField(Tr("Daily note template"), options.DailyTemplate, Tr("None"), () => files);
            var templateFolder = PathField(Tr("Templates folder"), options.TemplateFolder, Tr("Automatic"), () => folders);
            readOptions = () => new(dailyFolder.Text.Trim().TrimEnd('/'), dailyTemplate.Text.Trim(),
                templateFolder.Text.Trim().TrimEnd('/'), (string)format.SelectedItem);
        }

        int aiIndex = groups.Count;
        Section(Tr("AI"), "\uE8BD");
        var connection = new ConnectionSettings(this);
        Setting(Tr("AI provider"), connection.Service);
        groups[^1].Page.Children.Add(connection.View);
        groups[^1].Rows.Add((string.Join(" ", Tr("AI settings"), Tr("AI provider"), Tr("OpenAI-compatible API"),
            Tr("Endpoint URL"), Tr("API type"), Tr("API key (optional)"), Tr("Model ID"), Tr("Fetch models"),
            Tr("Connection"), "endpoint API key model Chat Completions Responses Codex Claude Gemini"), connection.View));

        Section(Tr("Keyboard shortcuts"), "\uE765");
        var commands = Commands();
        var keyEditor = new ShortcutEditor(commands, prefs, error);
        foreach (var command in commands)
        {
            var button = keyEditor.EditorFor(command);
            Setting(command.Title, button, () => keyEditor.Reset(command, button), () => keyEditor.Customized(command));
        }
        var empty = new TextBlock { Text = Tr("No results"), Foreground = Themed("MutedBrush") };
        pages.Children.Add(empty);
        void Display()
        {
            int index = menu.SelectedIndex;
            string query = search.Text.Trim();
            bool found = false;
            for (int i = 0; i < groups.Count; i++)
            {
                var (title, section, rows) = groups[i];
                bool all = query.Length == 0 ? i == index : title.Contains(query, StringComparison.CurrentCultureIgnoreCase);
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
                pair.Name == Tr("Code font") || pair.Name == Tr("Font size"))));
            empty.Visibility = Visible(!found);
            scroll.ChangeView(null, 0, null, true);
        }
        void Select(int index)
        {
            search.Text = "";
            menu.SelectedIndex = index;
            Display();
        }
        menu.SelectionChanged += (_, _) => { search.Text = ""; Display(); };
        menu.IsItemClickEnabled = true;
        menu.ItemClick += (_, _) => search.Text = "";
        search.TextChanged += (_, _) => Display();
        Select(ai ? aiIndex : 0);
        string folder = "";
        void Validate()
        {
            folder = attachments.Text.Trim().TrimEnd('/');
            bool valid = folder.Length == 0 || folder.Split('/').All(IsValidName);
            attachments.Description = valid ? null : Tr("Invalid folder name");
            saveButton.IsEnabled = valid && double.IsFinite(size.Value) && connection.CanSave && !savingSettings;
        }
        connection.Changed = Validate;
        attachments.TextChanged += (_, _) => Validate();
        size.ValueChanged += (_, _) => Validate();
        Validate();

        var frame = new Window { Content = surface, Title = Tr("Settings") + "  ·  Sanukite" };
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        frame.Closed += (_, _) =>
        {
            settingsWindow = null;
            showConnectionSettings = null;
            connection.Close();
            done.TrySetResult();
        };
        frame.AppWindow.Closing += (_, e) => e.Cancel = savingSettings;
        async Task Commit()
        {
            if (savingSettings || !saveButton.IsEnabled || settingsWindow != frame || closed || owner != vault) return;
            if (dialogOpen || navigating || closing || composing || sourceComposing)
            {
                error.Text = Tr("Finish editing in the main window first.");
                error.Visibility = Visibility.Visible;
                return;
            }
            savingSettings = true;
            scroll.IsEnabled = saveButton.IsEnabled = cancel.IsEnabled = false;
            try
            {
                if (readOptions?.Invoke() is { } changed && changed != options)
                {
                    options = await owner.Call<NoteOptions>("setNoteOptions", new()
                    {
                        ["dailyFolder"] = changed.DailyFolder, ["dailyTemplate"] = changed.DailyTemplate,
                        ["templateFolder"] = changed.TemplateFolder, ["dateFormat"] = changed.DateFormat
                    });
                    if (closed || owner != vault || settingsWindow != frame) return;
                }
                if (!await connection.Apply()) { Select(aiIndex); return; }
                await Apply();
                savingSettings = false;
                frame.Close();
                if (connection.ShowPanel)
                {
                    if (UsesApi && SelectedModel == "") AgentModel.Focus(FocusState.Programmatic);
                    else Prompt.Focus(FocusState.Programmatic);
                }
            }
            catch (Exception ex)
            {
                if (IsSmoke) done.TrySetException(ex);
                error.Text = ex.Message;
                error.Visibility = Visibility.Visible;
            }
            finally
            {
                savingSettings = false;
                if (settingsWindow == frame)
                {
                    scroll.IsEnabled = cancel.IsEnabled = true;
                    Validate();
                }
            }
        }
        cancel.Click += (_, _) => frame.Close();
        saveButton.Click += (_, _) => Guard(Commit);
        surface.KeyDown += (_, e) =>
        {
            if (e.Key == Windows.System.VirtualKey.Escape && !savingSettings) frame.Close();
            else if (e.Key == Windows.System.VirtualKey.S && IsKeyDown(Windows.System.VirtualKey.Control)) Guard(Commit);
            else if (e.Key == Windows.System.VirtualKey.F && IsKeyDown(Windows.System.VirtualKey.Control)) search.Focus(FocusState.Keyboard);
            else return;
            e.Handled = true;
        };
        settingsWindow = frame;
        showConnectionSettings = () => Select(aiIndex);
        DisplayToolWindow(frame);
        await done.Task;
        return;

        async Task Apply()
        {
            prefs.Language = language.SelectedIndex switch { 1 => "ja", 2 => "en", _ => "system" };
            prefs.Theme = (ElementTheme)theme.SelectedIndex;
            prefs.Font = (string)body.SelectedItem;
            prefs.CodeFont = (string)code.SelectedItem;
            prefs.FontSize = size.Value;
            prefs.LimitWidth = readable.IsOn;
            prefs.ShowStats = stats.IsOn;
            prefs.ShowTools = toolbar.IsOn;
            prefs.SpellCheck = spell.IsOn;
            prefs.TabSize = int.Parse((string)tab.SelectedItem);
            prefs.ContinueLists = indent.IsOn;
            prefs.AutoSaveDelay = delays[save.SelectedIndex];
            bool sortChanged = (int)prefs.Order != sort.SelectedIndex;
            prefs.Order = (FileOrder)sort.SelectedIndex;
            session.NewNoteInFolder = newNote.SelectedIndex == 1;
            session.AttachmentFolder = folder;
            Shell.RequestedTheme = prefs.Theme;
            string previous = UiText.Language;
            UiText.Configure(prefs.Language);
            prefs.KeyBindings = keyEditor.Changes;
            ConfigureShortcuts();
            Bindings.Update();
            if (previous != UiText.Language)
            {
                syncLabel = session.Peer == null ? Tr("Saved") : Tr("Checking sync…");
                VaultLabel.Text = vault.Name;
                ScheduleSync();
            }
            if (agentConfigured && (connection.ShowPanel || previous != UiText.Language))
            {
                LocalizeChoices();
                if (showAgent && activeTask == null && !sending) await CheckAgents();
            }
            if (connection.ShowPanel)
            {
                focused = false;
                if (!showAgent) await ToggleAgent();
            }
            ApplyEditorSettings();
            if (!IsSmoke) prefs.Persist();
            UpdateTitle();
            Layout();
            if (sortChanged && prefs.Order == FileOrder.Modified) await Refresh();
            else if (sortChanged || previous != UiText.Language) RefreshTree();
            await Render();
        }
    }

    private void DisplayToolWindow(Window frame)
    {
        var area = Microsoft.UI.Windowing.DisplayArea.GetFromWindowId(AppWindow.Id, Microsoft.UI.Windowing.DisplayAreaFallback.Nearest).WorkArea;
        var bounds = AppWindow.Position;
        double scale = XamlRoot.RasterizationScale;
        int w = Math.Min(area.Width, (int)(880 * scale));
        int h = Math.Min(area.Height, (int)(676 * scale));
        var presenter = Microsoft.UI.Windowing.OverlappedPresenter.Create();
        presenter.PreferredMinimumWidth = Math.Min(w, (int)(674 * scale));
        presenter.PreferredMinimumHeight = Math.Min(h, (int)(456 * scale));
        frame.AppWindow.SetPresenter(presenter);
        int x = Math.Clamp(bounds.X + (AppWindow.Size.Width - w) / 2, area.X, area.X + area.Width - w);
        int y = Math.Clamp(bounds.Y + (AppWindow.Size.Height - h) / 2, area.Y, area.Y + area.Height - h);
        frame.AppWindow.MoveAndResize(new(x, y, w, h));
        int dark = Shell.ActualTheme == ElementTheme.Dark ? 1 : 0;
        _ = DwmSetWindowAttribute(WinRT.Interop.WindowNative.GetWindowHandle(frame), 20, in dark, sizeof(int));
        if (IsSmoke) { frame.AppWindow.Show(false); frame.AppWindow.Hide(); }
        else frame.Activate();
    }
}
