using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    // Only a selection hint. The authoritative undo history belongs to this Vault's core database.
    private readonly HashSet<string> approvals = [];
    private enum ReviewAction { Approve, Reject, Undo, SwitchList, RestoreCopy }
    private record Outcome(Proposal Item, bool Success, string Detail);
    private record Decision(ReviewAction Action, Proposal[] Items);

    private void ChangesClick(object sender, RoutedEventArgs e) => Guard(Changes);
    private Task Changes() => BrowseChanges(false);
    private Task UndoApproval() => BrowseChanges(true);
    private Task BrowseChanges(bool applied) => Navigate(async () =>
    {
        while (true)
        {
            var items = await vault.Call<Proposal[]>(applied ? "appliedProposals" : "proposals");
            if (items.Length == 0)
            {
                string empty = applied ? Tr("Nothing to undo. Changes that you approve appear here.")
                    : Tr("No suggested changes. Those of AI, plugins and apps wait here for your approval.");
                if (await Ask(Tr("Changes"), Label(empty), OtherList(applied), close: Tr("Close")) != ContentDialogResult.Primary) return;
            }
            else if (!await Review(items, applied, true)) return;
            applied = !applied;
        }
    });
    private static string OtherList(bool applied) => applied ? Tr("Pending") : Tr("Approval history");

    // All callers enter through Navigate, which saves first and locks the native
    // editing surface. Also guard an in-flight sync, an external write and IME.
    private string? ChangedReason(Proposal item, Note actual, bool undo)
    {
        if (sheet is { Loaded: true, Dirty: true } edited && edited.File.Path.Equals(item.Path, StringComparison.OrdinalIgnoreCase))
            return Tr("Save the source file first.");
        if (current != null && current.Path.Equals(item.Path, StringComparison.OrdinalIgnoreCase))
        {
            if (dirty || composing || blockedReason != null || waitingExternal != null || Source() != current.Text)
                return Tr("Unsaved changes in the editor.");
            if (current.Version != actual.Version)
                return Tr("The note changed on disk. Reopen it.");
        }
        bool matches = undo
            ? actual.Text == item.After.Replace("\r\n", "\n").Replace('\r', '\n')
            : actual.Version == item.Version && actual.Text == item.Before;
        return matches ? null : Tr("The file changed. Review the new version.");
    }

    private async Task<Outcome[]> ProcessChanges(Proposal[] selected, ReviewAction action)
    {
        if (action is not (ReviewAction.Approve or ReviewAction.Undo or ReviewAction.Reject))
            throw new ArgumentOutOfRangeException(nameof(action));
        var owner = vault;
        var results = new List<Outcome>(selected.Length);
        foreach (var item in selected)
        {
            try
            {
                if (closed || owner != vault || !navigating || !Editor.IsReadOnly || syncing || composing)
                    throw new IOException(Tr("Wait for editing or sync to finish."));
                if (action == ReviewAction.Reject)
                {
                    await owner.Run("reject", new() { ["id"] = item.Id });
                    results.Add(new(item, true, Tr("Rejected")));
                    continue;
                }
                bool undo = action == ReviewAction.Undo;
                var latest = await owner.Target(item.Path);
                if (ChangedReason(item, latest, undo) is string reason) throw new IOException(reason);
                // Rust rechecks the exact version, drafts and conflicts under the
                // Vault lock. Never write a stale preview using an ordinary save.
                var saved = await owner.Call<Note>(undo ? "undo" : "approve", new() { ["id"] = item.Id });
                bool active = current != null && current.Path.Equals(saved.Path, StringComparison.OrdinalIgnoreCase);
                bool keepDraft = active && (dirty || composing || waitingExternal != null || blockedReason != null);
                if (active && !keepDraft) LoadNote(saved, Here, reveal: false);
                string status = undo ? Tr("Undone") : Tr("Approved");
                results.Add(new(item, true, keepDraft ? status + Tr(". Unsaved changes remain.") : status));
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                results.Add(new(item, false, error.Message));
            }
        }
        if (action != ReviewAction.Reject && results.Any(r => r.Success))
        {
            var ids = results.Where(r => r.Success).Select(r => r.Item.Id);
            if (action == ReviewAction.Undo) approvals.ExceptWith(ids);
            else { approvals.Clear(); approvals.UnionWith(ids); }
            ScheduleSync();
            Guard(UpdateBacklinks);
        }
        if (results.Any(r => r.Success)) Guard(NotifySheet);
        if (action != ReviewAction.Reject && results.Any(r => r.Success && IsSource(r.Item.Path)))
        {
            // Code written by an agent: the tree lists a new file, and an open page of it stops.
            Guard(Refresh);
            Guard(CheckSheet);
        }
        return results.ToArray();
    }

    private async Task<bool> Review(Proposal[] items, bool undo = false, bool canSwitch = false)
    {
        while (items.Length > 0)
        {
            var decision = await ChooseChanges(items, undo, canSwitch);
            if (decision == null) return false;
            if (decision.Action == ReviewAction.SwitchList) return true;
            if (decision.Action == ReviewAction.RestoreCopy)
            {
                var item = decision.Items.Single();
                if (await Confirm(Tr("Restore previous version"), Column(Label(item.Path), Body(Tr("Save as new note"), item.Before)), Tr("Save a copy")))
                {
                    await CopyRevision(item.Before);
                    return false;
                }
                continue;
            }
            if (decision.Action == ReviewAction.Reject &&
                !await Confirm(Tr("Reject changes"), Label(Tr("Reject {0} suggestions? The notes will not change.", decision.Items.Length)), Tr("Reject")))
                continue;

            var outcomes = await ProcessChanges(decision.Items, decision.Action);
            if (outcomes is [{ Success: true } only])
            {
                if (decision.Action != ReviewAction.Approve) Message(only.Detail);
                else OfferUndo(only.Detail, async () =>
                {
                    var back = (await ProcessChanges([only.Item], ReviewAction.Undo)).Single();
                    Message(back.Detail, back.Success ? InfoBarSeverity.Informational : InfoBarSeverity.Error);
                });
                return false;
            }
            var successes = outcomes.Where(r => r.Success).Select(r => r.Item).ToArray();
            var failures = outcomes.Where(r => !r.Success).Select(r => r.Item).ToArray();
            var status = string.Join("\n\n", outcomes.Select(r => $"{(r.Success ? Tr("Done") : Tr("Pending"))}   {r.Item.Path}\n{r.Detail}"));
            bool canUndo = decision.Action == ReviewAction.Approve && successes.Length > 0;
            var answer = await Ask(Tr("Completed: {0}   Pending: {1}", successes.Length, failures.Length),
                new ScrollViewer { MaxHeight = 360, Content = Label(status) },
                failures.Length > 0 ? Tr("Review pending changes") : "", canUndo ? Tr("Review undo") : "", Tr("Close"));
            if (answer == ContentDialogResult.Primary) items = failures;
            else if (answer == ContentDialogResult.Secondary && canUndo)
            {
                items = successes.Reverse().ToArray();
                undo = true;
            }
            else return false;
        }
        return false;
    }

    // Show one comparison at a time even when a source proposes many notes.
    private async Task<Decision?> ChooseChanges(Proposal[] items, bool undo, bool canSwitch)
    {
        var groups = items.GroupBy(item => item.Source).ToArray();
        int initial = undo ? Math.Max(0, Array.FindIndex(groups, g => g.Any(p => approvals.Contains(p.Id)))) : 0;
        var sources = new ComboBox
        {
            ItemsSource = groups.Select(g => Tr("{0}  ·  {1}", SourceLabel(g.Key), g.Count())).ToArray(), SelectedIndex = initial,
            HorizontalAlignment = HorizontalAlignment.Stretch, MaxWidth = 340
        };
        AutomationProperties.SetName(sources, Tr("Suggested by"));
        var other = new Button { Content = OtherList(undo), Visibility = Visible(canSwitch) };
        var header = new Grid { ColumnSpacing = 8 };
        header.ColumnDefinitions.Add(new ColumnDefinition());
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.Children.Add(sources);
        Grid.SetColumn(other, 1);
        header.Children.Add(other);
        var rows = new ListView { MaxHeight = 126, SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(rows, Tr("Files"));
        var all = new CheckBox { Content = Tr("Select all from this source") };
        var page = new ComboBox { ItemsSource = new[]{ Tr("Compare"), Tr("Before"), Tr("Current"), Tr("After") }, SelectedIndex = 0 };
        AutomationProperties.SetName(page, Tr("View"));
        var restore = new Button { Content = Tr("Save previous version as a copy"), Visibility = Visible(undo) };
        var tools = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        tools.Children.Add(page);
        tools.Children.Add(restore);
        var text = new RichTextBlock
        {
            FontFamily = new FontFamily("Cascadia Mono, Consolas, Yu Gothic UI"),
            IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap
        };
        AutomationProperties.SetName(text, Tr("Changes"));
        var detail = new ScrollViewer
        {
            Content = text, Height = Math.Clamp((Shell.ActualHeight - 460) * .64, 88, 175),
            Padding = new(10, 6, 14, 6), Background = Themed("CanvasBrush"), CornerRadius = new(5)
        };
        var status = Label("");
        status.FontSize = 12;
        var owner = vault;
        var group = Array.Empty<Proposal>();
        var checks = Array.Empty<CheckBox>();
        int ticket = 0;
        Decision? decision = null;
        Proposal? focusedItem = null;
        string actual = "";

        void ShowPage()
        {
            if (focusedItem is not { } item) return;
            text.Blocks.Clear();
            var paragraph = new Paragraph();
            if (page.SelectedIndex == 0)
            {
                var block = ChangeBlock(item);
                paragraph.Inlines.Add(new Run { Text = Tr("From line {0}", block.line), Foreground = Themed("MutedBrush") });
                if (block.removed.Length > 0) paragraph.Inlines.Add(new Run { Text = "\n" + block.removed });
                if (block.added.Length > 0) paragraph.Inlines.Add(new Run { Text = "\n" + block.added, Foreground = Themed("JadeBrush") });
            }
            else paragraph.Inlines.Add(new Run { Text = page.SelectedIndex switch { 1 => item.Before, 2 => actual, _ => item.After } });
            text.Blocks.Add(paragraph);
            detail.ChangeView(null, 0, null, true);
        }
        async Task PreviewItem()
        {
            int index = rows.SelectedIndex;
            int stamp = ++ticket;
            if (index < 0 || index >= group.Length) return;
            var item = focusedItem = group[index];
            actual = status.Text = Tr("Checking version…");
            ShowPage();
            try
            {
                var saved = await owner.Target(item.Path);
                if (stamp != ticket || closed || owner != vault) return;
                actual = saved.Text;
                var reason = ChangedReason(item, saved, undo);
                status.Text = item.Path + "    " + (reason ?? (undo ? Tr("Matches approved version") : Tr("Matches proposed version")));
            }
            catch (IOException ex)
            {
                if (stamp != ticket || closed || owner != vault) return;
                actual = status.Text = item.Path + "    " + ex.Message;
            }
            if (page.SelectedIndex == 2) ShowPage();
        }

        void Configure(ContentDialog dialog)
        {
            Proposal[] Selected() => group.Where((_, i) => checks[i].IsChecked == true).ToArray();
            void Count()
            {
                int n = checks.Count(c => c.IsChecked == true);
                all.IsChecked = n == checks.Length ? true : n == 0 ? false : null;
                string count = n > 0 ? Tr("{0}", n) : Tr("selected");
                dialog.PrimaryButtonText = undo ? Tr("Undo ({0})", count) : Tr("Approve ({0})", count);
                dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = n > 0;
            }
            void Populate()
            {
                ++ticket;
                rows.Items.Clear();
                group = groups[sources.SelectedIndex].ToArray();
                checks = new CheckBox[group.Length];
                for (int i = 0; i < group.Length; i++)
                {
                    int index = i;
                    var item = group[i];
                    var check = new CheckBox
                    {
                        Content = new TextBlock { Text = item.Path, TextTrimming = TextTrimming.CharacterEllipsis },
                        IsChecked = group.Length == 1 || undo && approvals.Contains(item.Id),
                        HorizontalAlignment = HorizontalAlignment.Stretch
                    };
                    check.Click += (_, _) => { rows.SelectedIndex = index; Count(); };
                    checks[i] = check;
                    rows.Items.Add(check);
                }
                rows.SelectedIndex = 0;
                Count();
            }
            all.Click += (_, _) =>
            {
                foreach (var box in checks) box.IsChecked = all.IsChecked == true;
                Count();
            };
            page.SelectionChanged += (_, _) => ShowPage();
            rows.SelectionChanged += (_, _) => Guard(PreviewItem);
            sources.SelectionChanged += (_, _) => Populate();
            other.Click += (_, _) => { decision = new(ReviewAction.SwitchList, []); dialog.Hide(); };
            restore.Click += (_, _) =>
            {
                if (focusedItem == null) return;
                decision = new(ReviewAction.RestoreCopy, [focusedItem]);
                dialog.Hide();
            };
            dialog.PrimaryButtonClick += (_, _) =>
                decision = new(undo ? ReviewAction.Undo : ReviewAction.Approve, Selected());
            dialog.SecondaryButtonClick += (_, _) => decision = new(ReviewAction.Reject, Selected());
            Populate();
        }
        var content = Column(header, all, rows, tools, status, detail);
        content.Spacing = 6;
        content.Width = Math.Clamp(Shell.ActualWidth - 115, 250, 460);
        await Ask(undo ? Tr("Undo from history") : Tr("Review changes"),
            new ScrollViewer { MaxHeight = Math.Clamp(Shell.ActualHeight - 222, 200, 590), Content = content },
            Tr("Approve selected"), undo ? "" : Tr("Reject selected"), Tr("Close"), Configure);
        ++ticket;
        return decision;
    }

    // One replacement hunk, with full before/after documents available in adjacent views.
    private static (int line, string removed, string added) ChangeBlock(Proposal proposal)
    {
        var before = proposal.Before.Split('\n');
        var after = proposal.After.Split('\n');
        int head = 0, tail = 0, min = Math.Min(before.Length, after.Length);
        while (head < min && before[head] == after[head]) head++;
        while (head + tail < min && before[^(tail + 1)] == after[^(tail + 1)]) tail++;
        return (head + 1, string.Join("\n", before[head..^tail].Select(l => "− " + l)),
            string.Join("\n", after[head..^tail].Select(l => "+ " + l)));
    }
}
