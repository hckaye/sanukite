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

    private async Task Settings()
    {
        if (dialogOpen || composing || sourceComposing || !ready) return;
        var fonts = await InstalledFonts.Families;
        if (dialogOpen || closed || composing || sourceComposing) return;
        bool compact = Shell.ActualWidth < 770;
        var width = Math.Clamp(Shell.ActualWidth - 136, 316, 800);
        var height = Math.Clamp(Shell.ActualHeight - 248, 210, 500);
        var surface = new Grid { Width = width, Height = height, ColumnSpacing = 24, RowSpacing = 12 };
        surface.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(compact ? 0 : 178) });
        surface.ColumnDefinitions.Add(new ColumnDefinition());
        surface.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        surface.RowDefinitions.Add(new RowDefinition());
        var search = new TextBox { PlaceholderText = Tr("Search settings"), IsSpellCheckEnabled = false };
        AutomationProperties.SetName(search, Tr("Search settings"));
        var menu = new ListView { SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(menu, Tr("Settings sections"));
        var picker = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(picker, Tr("Settings sections"));
        var pages = new StackPanel { Spacing = 18, Padding = new Thickness(0,0,14,12) };
        var scroll = new ScrollViewer { Content = pages, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        if (compact)
        {
            surface.ColumnSpacing = 0;
            var top = new Grid { ColumnSpacing = 8 };
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(.48, GridUnitType.Star) });
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(.52, GridUnitType.Star) });
            top.Children.Add(search);
            Grid.SetColumn(picker, 1);
            top.Children.Add(picker);
            Grid.SetColumn(top, 1);
            surface.Children.Add(top);
        }
        else
        {
            surface.Children.Add(search);
            Grid.SetRow(menu, 1);
            surface.Children.Add(menu);
            Grid.SetRowSpan(scroll, 2);
        }
        Grid.SetRow(scroll, compact ? 1 : 0);
        Grid.SetColumn(scroll, 1);
        surface.Children.Add(scroll);
        var groups = new List<(string Title, StackPanel Page, List<(string Name, FrameworkElement Row)> Rows)>();
        void Section(string name, string glyph)
        {
            var tab = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
            tab.Children.Add(new FontIcon { Glyph = glyph, FontSize = 16 });
            tab.Children.Add(new TextBlock { Text = name, VerticalAlignment = VerticalAlignment.Center });
            var item = new ListViewItem { Content = tab };
            AutomationProperties.SetName(item, name);
            menu.Items.Add(item);
            picker.Items.Add(name);
            var section = new StackPanel { Spacing = 6 };
            section.Children.Add(new TextBlock { Text = name, FontSize = 19, FontWeight = FontWeights.SemiBold,
                Margin = new Thickness(0, 2, 0, 8) });
            pages.Children.Add(section);
            groups.Add((name, section, []));
        }
        void Setting(string name, FrameworkElement control, Action? reset = null, Func<bool>? changed = null)
        {
            var row = new Grid { ColumnSpacing = 10, Padding = new Thickness(0, 6, 0, 6), MinHeight = 44,
                BorderBrush = Themed("RuleBrush"), BorderThickness = new Thickness(0,0,0,1) };
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(32) });
            var title = new TextBlock { Text = name, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(title);
            control.MaxWidth = Math.Min(222, (width - (compact ? 0 : 202)) * .48);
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

        Section(Tr("Keyboard shortcuts"), "\uE765");
        foreach (var command in Commands().Where(c => c.Key != Windows.System.VirtualKey.None))
        {
            var parts = command.Label.Split("  ", 2, StringSplitOptions.TrimEntries);
            Setting(parts[0], new TextBlock { Text = parts.ElementAtOrDefault(1) ?? "", Foreground = Themed("MutedBrush") });
        }
        var empty = new TextBlock { Text = Tr("No results"), Foreground = Themed("MutedBrush") };
        pages.Children.Add(empty);
        void Display()
        {
            int index = compact ? picker.SelectedIndex : menu.SelectedIndex;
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
        menu.SelectionChanged += (_, _) => { search.Text = ""; Display(); };
        picker.SelectionChanged += (_, _) => { search.Text = ""; Display(); };
        search.TextChanged += (_, _) => Display();
        menu.SelectedIndex = picker.SelectedIndex = 0;
        Display();
        string? folder = null;
        if (await Ask(Tr("Settings"), surface, Tr("Apply"), init: dialog =>
        {
            dialog.Resources["ContentDialogMaxWidth"] = width + 56;
            dialog.Resources["ContentDialogMinWidth"] = width + 48;
            void Validate()
            {
                folder = attachments.Text.Trim().TrimEnd('/');
                bool valid = folder.Length == 0 || folder.Split('/').All(IsValidName);
                dialog.IsPrimaryButtonEnabled = valid && double.IsFinite(size.Value);
                attachments.Description = valid ? null : Tr("Invalid folder name");
            }
            attachments.TextChanged += (_, _) => Validate();
            size.ValueChanged += (_, _) => Validate();
            Validate();
        }) != ContentDialogResult.Primary) return;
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
        prefs.Order = (FileOrder)sort.SelectedIndex;
        session.NewNoteInFolder = newNote.SelectedIndex == 1;
        session.AttachmentFolder = folder ?? "";
        Shell.RequestedTheme = prefs.Theme;
        string previous = UiText.Language;
        UiText.Configure(prefs.Language);
        if (previous != UiText.Language)
        {
            Bindings.Update();
            if (agentConfigured)
            {
                LocalizeChoices();
                if (activeTask == null && !sending) await CheckAgents();
            }
            syncLabel = session.Peer == null ? Tr("Saved") : Tr("Checking sync…");
            VaultLabel.Text = vault.Name;
            ScheduleSync();
        }
        ApplyEditorSettings();
        if (!IsSmoke) prefs.Persist();
        UpdateTitle();
        Layout();
        await Refresh();
        await Render();
    }
}
