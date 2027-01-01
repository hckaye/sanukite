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
                    : Tr("No suggested changes. They wait here for your approval.");
                if (await Ask(Tr("Suggested changes"), Label(empty), OtherList(applied), close: Tr("Close")) != ContentDialogResult.Primary) return;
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
            if (dirty || composing || blockedReason != null || waitingExternal != null || Source() != LineBreaks(current.Text))
                return Tr("Unsaved changes in the editor.");
            if (current.Version != actual.Version)
                return Tr("The note changed on disk. Reopen it.");
        }
        // A source file that is not there has no version. Only a suggestion to make it begins without one.
        if (actual.Version.Length == 0 && (undo || item.Version.Length > 0)) return Tr("“{0}” was deleted.", NoteTitle(item.Path));
        bool matches = undo
            ? actual.Text == item.After.Replace("\r\n", "\n").Replace('\r', '\n')
            : actual.Version == item.Version && actual.Text == item.Before;
        return matches ? null : Tr("The file changed. Review the new version.");
    }

    // Why a suggestion cannot be looked at or carried out. A note that is gone is no matter of its permissions.
    private static async Task<string> Refusal(Vault owner, Proposal item, Exception error)
    {
        try { if (await owner.Lacks(item.Path)) return Tr("“{0}” was deleted.", NoteTitle(item.Path)); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        return error.Message;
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
                results.Add(new(item, false, await Refusal(owner, item, error)));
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
        try { return await Decide(items, undo, canSwitch); }
        finally { Guard(CountSuggestions); }
    }
    private async Task<bool> Decide(Proposal[] items, bool undo, bool canSwitch)
    {
        // What was approved one after another, what the last decision came to, and what comes after it.
        List<Proposal> done = [];
        string told = "";
        Proposal? next = null;
        while (items.Length > 0)
        {
            var decision = await ChooseChanges(items, undo, canSwitch, told, next);
            if (decision == null) { OfferBack(done); return false; }
            if (decision.Action == ReviewAction.SwitchList) return true;
            if (decision.Action == ReviewAction.RestoreCopy)
            {
                var item = decision.Items.Single();
                if (await Confirm(Tr("Restore previous version"), Column(Label(PlainPath(item.Path)), Body(Tr("Save as new note"), item.Before)), Tr("Save a copy")))
                {
                    await CopyRevision(item.Before);
                    return false;
                }
                continue;
            }
            if (decision.Action == ReviewAction.Reject &&
                !await Confirm(Tr("Reject changes"), Label(Tr("Reject the selected suggestions ({0})? The notes will not change.", decision.Items.Length)), Tr("Reject")))
                continue;

            var outcomes = await ProcessChanges(decision.Items, decision.Action);
            // Those that were not chosen still wait.
            var open = decision.Action == ReviewAction.Undo ? [] : Others(items, decision.Items);
            bool worked = outcomes.All(r => r.Success), approved = decision.Action == ReviewAction.Approve;
            if (worked && (open.Length > 0 || outcomes.Length == 1))
            {
                if (approved) done.AddRange(outcomes.Select(r => r.Item));
                told = outcomes is [var only] ? $"{PlainPath(only.Item.Path)}    {only.Detail}" : Tr("Completed: {0}   Pending: {1}", outcomes.Length, open.Length);
                next = NextOf(items, decision.Items);
                items = open;
                if (open.Length > 0) continue;
                if (done.Count > 0) OfferBack(done, approved && done.Count == 1 ? outcomes[0].Detail : null);
                else Message(outcomes[0].Detail);
                return false;
            }
            var successes = outcomes.Where(r => r.Success).Select(r => r.Item).ToArray();
            var failures = outcomes.Where(r => !r.Success).Select(r => r.Item).ToArray();
            var status = string.Join("\n\n", outcomes.Select(r => $"{(r.Success ? Tr("Done") : Tr("Pending"))}   {PlainPath(r.Item.Path)}\n{r.Detail}"));
            bool canUndo = decision.Action == ReviewAction.Approve && successes.Length > 0;
            var answer = await Ask(Tr("Completed: {0}   Pending: {1}", successes.Length, failures.Length + open.Length),
                new ScrollViewer { MaxHeight = 360, Content = Label(status) },
                failures.Length + open.Length > 0 ? Tr("Review pending changes") : "", canUndo ? Tr("Review undo") : "", Tr("Close"));
            (told, next) = ("", null);
            if (answer == ContentDialogResult.Primary) items = [.. failures, .. open];
            else if (answer == ContentDialogResult.Secondary && canUndo)
            {
                items = successes.Reverse().ToArray();
                undo = true;
            }
            else { OfferBack(done); return false; }
        }
        return false;
    }
    private static Proposal[] Others(Proposal[] items, Proposal[] chosen)
    {
        var ids = chosen.Select(item => item.Id).ToHashSet();
        return [.. items.Where(item => !ids.Contains(item.Id))];
    }
    // The suggestion after the last one that was decided, of the same source if there is one.
    private static Proposal? NextOf(Proposal[] items, Proposal[] decided)
    {
        string last = decided[^1].Id, source = decided[^1].Source;
        var same = items.Where(item => item.Source == source).ToArray();
        int at = Array.FindIndex(same, item => item.Id == last);
        return Others([.. same[(at + 1)..], .. same[..at].Reverse()], decided).FirstOrDefault();
    }
    private void OfferBack(List<Proposal> done, string? words = null)
    {
        if (done.Count == 0) return;
        // The newest first, as a note can have got more than one of them.
        Proposal[] items = [.. done.AsEnumerable().Reverse()];
        OfferUndo(words ?? (items.Length == 1 ? Tr("Approved") : Tr("Approved: {0}", items.Length)), async () =>
        {
            var back = await ProcessChanges(items, ReviewAction.Undo);
            if (back.FirstOrDefault(r => !r.Success) is { } failed)
                Message($"{PlainPath(failed.Item.Path)}: {failed.Detail}", InfoBarSeverity.Error);
            else Message(back[0].Detail);
        });
    }

    // How many wait is told beside their button. Its last number stays when the vault does not answer.
    private async Task CountSuggestions()
    {
        if (!panelsReady) return;
        var owner = vault;
        int count;
        try { count = (await owner.Call<Proposal[]>("proposals")).Length; }
        catch (IOException) { return; }
        if (closed || owner != vault) return;
        ChangesCount.Value = count;
        ChangesCount.Visibility = Visible(count > 0);
        string name = count > 0 ? Tr("Suggested changes: {0}", count) : Tr("Suggested changes");
        AutomationProperties.SetName(ChangesButton, name);
        ToolTipService.SetToolTip(ChangesButton, name);
    }

    // Show one comparison at a time even when a source proposes many notes.
    private async Task<Decision?> ChooseChanges(Proposal[] items, bool undo, bool canSwitch, string told = "", Proposal? next = null)
    {
        var groups = items.GroupBy(item => item.Source).ToArray();
        int initial = Math.Max(0, Array.FindIndex(groups, g => g.Any(p => undo ? approvals.Contains(p.Id) : p.Id == next?.Id)));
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
        AutomationProperties.SetName(text, Tr("Differences"));
        var detail = new ScrollViewer
        {
            Content = text, Height = Math.Clamp((Shell.ActualHeight - 460) * .64, 88, 175),
            Padding = new(10, 6, 14, 6), Background = Themed("CanvasBrush"), CornerRadius = new(5)
        };
        AutomationProperties.SetName(detail, Tr("Differences"));
        var status = Label("");
        status.FontSize = 12;
        // What became of the suggestion before.
        var result = Label(told);
        result.Visibility = Visible(told.Length > 0);
        var owner = vault;
        var group = Array.Empty<Proposal>();
        var checks = Array.Empty<CheckBox>();
        int ticket = 0;
        // The boxes are set by code and not by a person.
        bool setting = false;
        Decision? decision = null;
        Proposal? focusedItem = null;
        string actual = "";
        Comparison? compared = null;

        void ShowPage()
        {
            if (focusedItem is not { } item) return;
            detail.IsTabStop = page.SelectedIndex == 0;
            if (page.SelectedIndex == 0 && compared != null) detail.Content = ChangedLines(compared);
            else
            {
                var paragraph = new Paragraph();
                paragraph.Inlines.Add(new Run { Text = page.SelectedIndex switch { 0 => Tr("Loading…"), 1 => LongLines.Brief(item.Before), 2 => LongLines.Brief(actual), _ => LongLines.Brief(item.After) } });
                text.Blocks.Clear();
                text.Blocks.Add(paragraph);
                detail.Content = text;
            }
            detail.ChangeView(null, 0, null, true);
        }
        async Task PreviewItem()
        {
            int index = rows.SelectedIndex;
            int stamp = ++ticket;
            if (index < 0 || index >= group.Length) return;
            var item = focusedItem = group[index];
            compared = null;
            actual = status.Text = Tr("Checking version…");
            ShowPage();
            var changes = await owner.Call<Comparison>("compare", new() { ["before"] = item.Before, ["after"] = item.After });
            if (stamp != ticket || closed || owner != vault) return;
            compared = changes;
            if (page.SelectedIndex == 0) ShowPage();
            try
            {
                var saved = await owner.Target(item.Path);
                if (stamp != ticket || closed || owner != vault) return;
                actual = saved.Text;
                var reason = ChangedReason(item, saved, undo);
                status.Text = PlainPath(item.Path) + "    " + (reason ?? (undo ? Tr("Matches approved version") : Tr("Matches proposed version")));
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                string reason = await Refusal(owner, item, ex);
                if (stamp != ticket || closed || owner != vault) return;
                actual = status.Text = PlainPath(item.Path) + "    " + reason;
            }
            if (page.SelectedIndex == 2) ShowPage();
        }

        void Configure(ContentDialog dialog)
        {
            Proposal[] Selected() => group.Where((_, i) => checks[i].IsChecked == true).ToArray();
            void Count()
            {
                int n = checks.Count(c => c.IsChecked == true);
                setting = true;
                all.IsChecked = n == checks.Length ? true : n == 0 ? false : null;
                setting = false;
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
                        Content = new TextBlock { Text = PlainPath(item.Path), TextTrimming = TextTrimming.CharacterEllipsis },
                        IsChecked = group.Length == 1 || undo && approvals.Contains(item.Id),
                        HorizontalAlignment = HorizontalAlignment.Stretch
                    };
                    // A screen reader turns a box without a click.
                    void Turned(object sender, RoutedEventArgs e)
                    {
                        if (setting) return;
                        rows.SelectedIndex = index;
                        Count();
                    }
                    check.Checked += Turned;
                    check.Unchecked += Turned;
                    checks[i] = check;
                    rows.Items.Add(check);
                }
                rows.SelectedIndex = Math.Max(0, Array.FindIndex(group, item => item.Id == next?.Id));
                Count();
            }
            void TurnAll(object sender, RoutedEventArgs e)
            {
                if (setting) return;
                // While some are left it takes them too.
                bool every = checks.Any(box => box.IsChecked != true);
                setting = true;
                foreach (var box in checks) box.IsChecked = every;
                Count();
            }
            all.Checked += TurnAll;
            all.Unchecked += TurnAll;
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
            if (told.Length > 0) dialog.Opened += (_, _) =>
            {
                rows.ScrollIntoView(rows.SelectedItem);
                Announce(result, told);
            };
        }
        var content = Column(result, header, all, rows, tools, status, detail);
        content.Spacing = 6;
        content.Width = Math.Clamp(Shell.ActualWidth - 115, 250, 460);
        await Ask(undo ? Tr("Undo from history") : Tr("Review changes"),
            new ScrollViewer { MaxHeight = Math.Clamp(Shell.ActualHeight - 222, 200, 590), Content = content },
            Tr("Approve selected"), undo ? "" : Tr("Reject selected"), Tr("Close"), Configure);
        ++ticket;
        return decision;
    }
}
