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
                string empty = applied ? "取り消せる承認はありません。" : "確認待ちの変更はありません。";
                if (await Ask("変更", Label(empty), OtherList(applied), close: "閉じる") != ContentDialogResult.Primary) return;
            }
            else if (!await Review(items, applied, true)) return;
            applied = !applied;
        }
    });
    private static string OtherList(bool applied) => applied ? "確認待ち" : "承認履歴";

    // All callers enter through Navigate, which saves first and locks the native
    // editing surface. Also guard an in-flight sync, an external write and IME.
    private string? ChangedReason(Proposal item, Note actual, bool undo)
    {
        if (sheet is { Loaded: true, Dirty: true } edited && edited.File.Path.Equals(item.Path, StringComparison.OrdinalIgnoreCase))
            return "編集中のソースを保護しました。保存してから確認してください。";
        if (current != null && current.Path.Equals(item.Path, StringComparison.OrdinalIgnoreCase))
        {
            if (dirty || composing || blockedReason != null || waitingExternal != null || Source() != current.Text)
                return "編集中の原稿を保護しました。保存状態を確認してください。";
            if (current.Version != actual.Version)
                return "外部の変更があります。ノートを再度開いてください。";
        }
        bool matches = undo
            ? actual.Text == item.After.Replace("\r\n", "\n").Replace('\r', '\n')
            : actual.Version == item.Version && actual.Text == item.Before;
        return matches ? null : "版が変わりました。現在の内容と比較してください。";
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
                    throw new IOException("処理を保留しました。同期や入力の完了後に再試行してください。");
                if (action == ReviewAction.Reject)
                {
                    await owner.Run("reject", new() { ["id"] = item.Id });
                    results.Add(new(item, true, "却下しました"));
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
                string status = undo ? "取り消しました" : "承認しました";
                results.Add(new(item, true, keepDraft ? status + "。未保存の原稿を別途確認してください。" : status));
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
                if (await Confirm("変更前の内容を復元", Column(Label(item.Path), Body("新しいノートに保存", item.Before)), "別のノートに保存"))
                {
                    await CopyRevision(item.Before);
                    return false;
                }
                continue;
            }
            if (decision.Action == ReviewAction.Reject &&
                !await Confirm("提案を却下", Label($"選択した {decision.Items.Length} 件の提案を削除します。ノートの内容は変わりません。"), "却下"))
                continue;

            var outcomes = await ProcessChanges(decision.Items, decision.Action);
            if (outcomes is [{ Success: true } only])
            {
                Message(only.Detail + (decision.Action == ReviewAction.Approve ? "「承認履歴」から取り消せます。" : ""));
                return false;
            }
            var successes = outcomes.Where(r => r.Success).Select(r => r.Item).ToArray();
            var failures = outcomes.Where(r => !r.Success).Select(r => r.Item).ToArray();
            var status = string.Join("\n\n", outcomes.Select(r => $"{(r.Success ? "完了" : "保留")}   {r.Item.Path}\n{r.Detail}"));
            bool canUndo = decision.Action == ReviewAction.Approve && successes.Length > 0;
            var answer = await Ask($"完了 {successes.Length} 件   保留 {failures.Length} 件",
                new ScrollViewer { MaxHeight = 360, Content = Label(status) },
                failures.Length > 0 ? "保留分を再確認" : "", canUndo ? "承認分の取り消しを確認" : "", "閉じる");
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
            ItemsSource = groups.Select(g => $"{SourceLabel(g.Key)}   ·   {g.Count()} 件").ToArray(), SelectedIndex = initial,
            HorizontalAlignment = HorizontalAlignment.Stretch, MaxWidth = 340
        };
        AutomationProperties.SetName(sources, "提案元");
        var other = new Button { Content = OtherList(undo), Visibility = Visible(canSwitch) };
        var header = new Grid { ColumnSpacing = 8 };
        header.ColumnDefinitions.Add(new ColumnDefinition());
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.Children.Add(sources);
        Grid.SetColumn(other, 1);
        header.Children.Add(other);
        var rows = new ListView { MaxHeight = 126, SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(rows, "変更するノート");
        var all = new CheckBox { Content = "この提案元をすべて選択" };
        var page = new ComboBox { ItemsSource = new[]{ "差分", "変更前", "現在のノート", "変更後" }, SelectedIndex = 0 };
        AutomationProperties.SetName(page, "表示する内容");
        var restore = new Button { Content = "変更前の内容を別のノートに復元", Visibility = Visible(undo) };
        var tools = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        tools.Children.Add(page);
        tools.Children.Add(restore);
        var text = new RichTextBlock
        {
            FontFamily = new FontFamily("Cascadia Mono, Consolas, Yu Gothic UI"),
            IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap
        };
        AutomationProperties.SetName(text, "変更の内容");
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
                paragraph.Inlines.Add(new Run { Text = $"{block.line} 行目から", Foreground = Themed("MutedBrush") });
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
            actual = status.Text = "現在の版を確認中…";
            ShowPage();
            try
            {
                var saved = await owner.Target(item.Path);
                if (stamp != ticket || closed || owner != vault) return;
                actual = saved.Text;
                var reason = ChangedReason(item, saved, undo);
                status.Text = item.Path + "    " + (reason ?? (undo ? "承認後の内容と一致" : "提案時の版と一致"));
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
                string count = n > 0 ? $"{n} 件" : "選択分";
                dialog.PrimaryButtonText = undo ? $"{count}を取り消す" : $"{count}を承認";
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
        await Ask(undo ? "承認履歴から取り消す" : "変更を確認",
            new ScrollViewer { MaxHeight = Math.Clamp(Shell.ActualHeight - 222, 200, 590), Content = content },
            "選択分を承認", undo ? "" : "選択分を却下", "閉じる", Configure);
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
