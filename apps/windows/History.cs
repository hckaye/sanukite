using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

// Earlier versions of the note and text that was not saved, compared with the note as it is.
public sealed partial class Workspace
{
    // One entry of the list. Draft is the number of text that was not saved.
    private sealed record Entry(string Path, string Title, string Text, string? Draft = null);
    private enum VersionStep { Close, Restore, Copy, Discard, Service }

    private void DraftsClick(object sender, RoutedEventArgs e) => Guard(Versions);
    private Task Versions() => Navigate(async () =>
    {
        string? path = current is { Version.Length: > 0 } ? current.Path : null;
        var first = (await vault.Call<Revision[]>("drafts"))
            .Select(d => new Entry(d.Path, Tr("Not saved · {0}", d.Version == "" ? Tr("Untitled") : NoteTitle(d.Path)), d.Text, d.Id)).ToList();
        while (true)
        {
            var (step, entry, now) = await ChooseVersion(first, path);
            if (step == VersionStep.Close) return;
            if (step == VersionStep.Service)
            {
                if (await CloudHistory(vault, path!) is not { } text) return;
                first = [new Entry(path!, Tr("Sanukite Sync history"), text)];
                path = null;
                continue;
            }
            if (entry == null) return;
            if (step == VersionStep.Discard)
            {
                if (!await Confirm(Tr("Discard draft"), Label(Tr("This cannot be undone.")), Tr("Discard"), final: true)) continue;
                await DropDraft(entry);
                first.Remove(entry);
                continue;
            }
            if (step == VersionStep.Copy) await CopyRevision(entry.Text);
            else if (now != null) await ReturnTo(now, entry.Text);
            await DropDraft(entry);
            return;
        }
    });

    private async Task DropDraft(Entry entry)
    {
        if (entry.Draft == null) return;
        await vault.Run("discard", new() { ["id"] = entry.Draft });
        await CheckDrafts();
    }

    // Writes an earlier text into the note. What the note says now becomes a version itself.
    private async Task ReturnTo(Note now, string text)
    {
        var saved = await WriteVersion(now, text);
        OfferUndo(Tr("Returned to the earlier version."), async () =>
        {
            // Text written since then is not replaced.
            var latest = await vault.Read(saved.Path);
            if (latest.Version != saved.Version) throw new IOException(Tr("The note changed since then."));
            await WriteVersion(latest, now.Text);
        });
    }
    private async Task<Note> WriteVersion(Note now, string text)
    {
        var saved = await vault.Save(now with { Text = text });
        bool open = current?.Path == saved.Path;
        if (!open) RememberBack();
        LoadNote(saved, open ? Here : null);
        ScheduleSync();
        Guard(Refresh);
        return saved;
    }

    // The properties at the top are the same in most versions and say little.
    private static string Beginning(string text)
    {
        if (text.StartsWith("---\n") && text.IndexOf("\n---", 3, StringComparison.Ordinal) is int end && end > 0) text = text[(end + 4)..];
        var line = text.Split('\n').FirstOrDefault(part => part.Trim().Length > 0)?.Trim() ?? "";
        return line[..Math.Min(line.Length, 52)];
    }
    private static string When(Revision version) => version.Until is { } at
        ? Tr("Until {0}", DateTimeOffset.FromUnixTimeSeconds(at).LocalDateTime.ToString("g")) : Tr("Earlier version");

    private async Task<(VersionStep Step, Entry? Chosen, Note? Now)> ChooseVersion(IReadOnlyList<Entry> first, string? path)
    {
        var owner = vault;
        var entries = new List<Entry>();
        double width = Math.Clamp(Shell.ActualWidth - 120, 280, 860), height = Math.Clamp(Shell.ActualHeight - 260, 180, 500);
        bool wide = width >= 620;
        var list = new ListView { SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(list, Tr("Drafts and history"));
        var older = new Button { Content = Tr("Show older versions"), HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
        var service = new Button { Content = Tr("History on Sanukite Sync…"), HorizontalAlignment = HorizontalAlignment.Stretch,
            Visibility = Visible(path != null && session.Provider == Official) };
        var side = new Grid { RowSpacing = 6, Height = wide ? height : height * .4 };
        side.RowDefinitions.Add(new());
        side.RowDefinitions.Add(new() { Height = GridLength.Auto });
        side.Children.Add(list);
        var more = Column(older, service);
        more.Spacing = 4;
        Grid.SetRow(more, 1);
        side.Children.Add(more);

        var place = Label("");
        var page = new ComboBox { ItemsSource = new[] { Tr("What restoring would change"), Tr("Full text") }, SelectedIndex = 0 };
        AutomationProperties.SetName(page, Tr("View"));
        var discard = new Button { Content = Tr("Discard draft"), Visibility = Visibility.Collapsed };
        var tools = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        tools.Children.Add(page);
        tools.Children.Add(discard);
        var area = new Border();
        var pane = new Grid { RowSpacing = 6, Height = wide ? height : height * .6 };
        pane.RowDefinitions.Add(new() { Height = GridLength.Auto });
        pane.RowDefinitions.Add(new() { Height = GridLength.Auto });
        pane.RowDefinitions.Add(new());
        pane.Children.Add(place);
        Grid.SetRow(tools, 1);
        pane.Children.Add(tools);
        Grid.SetRow(area, 2);
        pane.Children.Add(area);
        var layout = new Grid { Width = width, ColumnSpacing = 16, RowSpacing = 10 };
        if (wide)
        {
            layout.ColumnDefinitions.Add(new() { Width = new(250) });
            layout.ColumnDefinitions.Add(new());
            Grid.SetColumn(pane, 1);
        }
        else
        {
            layout.RowDefinitions.Add(new());
            layout.RowDefinitions.Add(new());
            Grid.SetRow(pane, 1);
        }
        layout.Children.Add(side);
        layout.Children.Add(pane);

        var step = VersionStep.Close;
        Entry? chosen = null;
        Note? now = null;
        Comparison? compared = null;
        ContentDialog? shown = null;
        string? before = null;
        // The version chosen last wins, however long the reading of an earlier choice takes.
        int ticket = 0;
        void ShowPage()
        {
            if (chosen == null) return;
            if (page.SelectedIndex == 0 && compared != null)
                area.Child = LineView(ChangedLines(compared));
            else
            {
                var body = Body(Tr("Full text"), chosen.Text);
                body.MaxHeight = double.PositiveInfinity;
                area.Child = body;
            }
        }
        async Task Show()
        {
            int stamp = ++ticket;
            // The buttons are about the version that is shown, so they wait for the one that comes.
            if (shown != null) shown.IsPrimaryButtonEnabled = shown.IsSecondaryButtonEnabled = discard.IsEnabled = false;
            if (list.SelectedIndex < 0 || list.SelectedIndex >= entries.Count) return;
            var entry = entries[list.SelectedIndex];
            Note? note = null;
            // A draft can belong to a note that has no file.
            try { note = await owner.Read(entry.Path); }
            catch (IOException) { }
            if (note is { Version.Length: 0 }) note = null;
            var changes = note == null ? null : await owner.Call<Comparison>("compare", new() { ["before"] = note.Text, ["after"] = entry.Text });
            if (stamp != ticket || closed || owner != vault || shown == null) return;
            (chosen, now, compared) = (entry, note, changes);
            place.Text = PlainPath(entry.Path);
            if (page.IsEnabled != (changes != null))
            {
                page.IsEnabled = changes != null;
                page.SelectedIndex = changes == null ? 1 : 0;
            }
            discard.Visibility = Visible(entry.Draft != null);
            discard.IsEnabled = true;
            shown.IsPrimaryButtonEnabled = note != null && note.Text != entry.Text;
            shown.IsSecondaryButtonEnabled = true;
            ShowPage();
        }
        void Add(Entry entry)
        {
            entries.Add(entry);
            var words = new StackPanel { Padding = new(0, 6, 0, 6) };
            words.Children.Add(new TextBlock { Text = entry.Title, TextTrimming = TextTrimming.CharacterEllipsis });
            words.Children.Add(new TextBlock { Text = Beginning(entry.Text), FontSize = 12, Opacity = .75, TextTrimming = TextTrimming.CharacterEllipsis });
            var item = new ListViewItem { Content = words, HorizontalContentAlignment = HorizontalAlignment.Stretch };
            AutomationProperties.SetName(item, entry.Title + "  " + Beginning(entry.Text));
            list.Items.Add(item);
        }
        // The core hands over 100 versions at a time, the latest first.
        async Task Load()
        {
            Enable(older, false, () => list.Focus(FocusState.Programmatic));
            var rows = path == null ? [] : await owner.Call<Revision[]>("history", new() { ["path"] = path, ["before"] = before });
            if (closed || owner != vault || shown == null) return;
            foreach (var row in rows) Add(new(path!, When(row), row.Text));
            before = rows.LastOrDefault()?.Id;
            older.Visibility = Visible(rows.Length == 100);
            older.IsEnabled = true;
            if (list.SelectedIndex < 0 && entries.Count > 0) list.SelectedIndex = 0;
            if (entries.Count > 0) return;
            tools.Visibility = Visibility.Collapsed;
            place.Text = Tr("No earlier versions yet. They are kept as you write.");
        }
        foreach (var entry in first) Add(entry);
        page.SelectionChanged += (_, _) => ShowPage();
        list.SelectionChanged += (_, _) => Guard(Show);
        older.Click += (_, _) => Guard(Load);
        var answer = await Ask(Tr("Drafts and history"), layout, Tr("Return to this version"), Tr("Save as another note"), Tr("Close"), dialog =>
        {
            shown = dialog;
            dialog.Resources["ContentDialogMaxWidth"] = width + 60;
            dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
            service.Click += (_, _) => { step = VersionStep.Service; dialog.Hide(); };
            discard.Click += (_, _) => { step = VersionStep.Discard; dialog.Hide(); };
            Guard(Load);
        });
        shown = null;
        ++ticket;
        if (answer == ContentDialogResult.Primary) step = VersionStep.Restore;
        else if (answer == ContentDialogResult.Secondary) step = VersionStep.Copy;
        return (step, chosen, now);
    }
}
