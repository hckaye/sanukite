using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using System.Text.Json;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private record ActionItem(string Label, Action Run, VirtualKey Key = VirtualKey.None,
        VirtualKeyModifiers Mods = VirtualKeyModifiers.Control);

    private ActionItem[] Commands() => [
        new("新規ノート    Ctrl+N", () => NewNote(), VirtualKey.N),
        new("ノートを検索    Ctrl+O", Find, VirtualKey.O),
        new("保存    Ctrl+S", () => Guard(sheetVisible ? SaveSource : Save), VirtualKey.S),
        new("タブを閉じる    Ctrl+W", () =>
        {
            if ((sheetVisible ? sheet?.Path : current?.Path) is { } path) Guard(() => CloseTab(path));
        }, VirtualKey.W),
        new("名前・場所を変更    F2", () => Rename(), VirtualKey.F2, VirtualKeyModifiers.None),
        new("前の場所に戻る    Alt+←", () => GoBack(), VirtualKey.Left, VirtualKeyModifiers.Menu),
        new("リンクを挿入    Ctrl+K", () => AddLink(), VirtualKey.K),
        new("チェックリストを挿入", () => Insert("- [ ] ")),
        new("編集と閲覧を切り替え    Ctrl+E", ToggleReading, VirtualKey.E),
        new("ライブプレビュー", () => SelectMode("live")),
        new("左右に分割してプレビュー    Ctrl+Shift+E", () => SelectMode("split"), VirtualKey.E,
            VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift),
        new("集中モード    F11", () => ToggleFocus(), VirtualKey.F11, VirtualKeyModifiers.None),
        new("サイドバー    Ctrl+B", () => ToggleLeft(), VirtualKey.B),
        new("アウトラインとリンク", () => ToggleRight()),
        new("HTML アプリとソースを開く", () => Guard(ChooseSheet)),
        new("フォルダーを開く", () => Guard(OpenVault)),
        new("同期先と競合", () => Guard(SyncPanel)),
        new("過去の版", () => Guard(sheetVisible ? SourceHistory : History)),
        new(MissingTitle, () => Guard(MissingNotes)),
        new("下書きの復旧", () => Guard(Drafts)),
        new("提案を確認", () => Guard(Changes)),
        new("承認履歴を確認・取り消す", () => Guard(UndoApproval)),
        new("JavaScript 拡張", () => Guard(Plugins)),
        new("中黒の箇条書きを Markdown に変換", () => Guard(() => Transform("markdownList"))),
        new(TaskListLabel, () => Guard(() => Transform("taskList"))),
        new("AI エージェント    Ctrl+\u0060", () => Guard(ToggleAgent), (VirtualKey)192),
        new("設定", () => Guard(Settings)),
        new("コマンド    Ctrl+P", () => Guard(Palette), VirtualKey.P)
    ];
    private void ConfigureShortcuts()
    {
        foreach (var command in Commands().Where(c => c.Key != VirtualKey.None))
        {
            var accel = new KeyboardAccelerator { Key = command.Key, Modifiers = command.Mods };
            accel.Invoked += (_, args) =>
            {
                if (!ready || dialogOpen || composing || composingQuery || closing || navigating) return;
                if (Prompt != null && Prompt.FocusState != FocusState.Unfocused && (int)command.Key != 192) return;
                args.Handled = true;
                command.Run();
            };
            Shell.KeyboardAccelerators.Add(accel);
        }
    }

    private async Task<ContentDialogResult> Ask(string title, UIElement content, string primary,
        string alternate = "", string close = "キャンセル", Action<ContentDialog>? init = null)
    {
        if (dialogOpen || composing || closed) return ContentDialogResult.None;
        var dialog = new ContentDialog {
            XamlRoot = Shell.XamlRoot, RequestedTheme = prefs.Theme, Title = title, Content = content,
            PrimaryButtonText = primary, SecondaryButtonText = alternate, CloseButtonText = close
        };
        dialogOpen = true;
        try { init?.Invoke(dialog); return await dialog.ShowAsync(); }
        finally { dialogOpen = false; }
    }
    private async Task<bool> Confirm(string title, UIElement content, string action) =>
        await Ask(title, content, action) == ContentDialogResult.Primary;
    private static StackPanel Column(params UIElement[] children)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var child in children) box.Children.Add(child);
        return box;
    }
    private async Task<string?> Pick(string title, string[] options)
    {
        if (options.Length == 0) { Message("該当する項目はありません。"); return null; }
        var field = new TextBox { PlaceholderText = "絞り込み" };
        var choices = new ListView { ItemsSource = options, SelectedIndex = 0, MaxHeight = 320, MinHeight = 80, IsItemClickEnabled = true };
        AutomationProperties.SetName(choices, title);
        field.TextChanged += (_, _) =>
        {
            choices.ItemsSource = options.Where(s => s.Contains(field.Text, StringComparison.CurrentCultureIgnoreCase)).ToArray();
            choices.SelectedIndex = choices.Items.Count > 0 ? 0 : -1;
        };
        string? chosen = null;
        var result = await Ask(title, Column(field, choices), "選択", init: dialog =>
        {
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.Opened += (_, _) => field.Focus(FocusState.Keyboard);
            field.KeyDown += (_, e) =>
            {
                if (e.Key == VirtualKey.Down) { choices.Focus(FocusState.Keyboard); e.Handled = true; }
            };
            choices.ItemClick += (_, e) => { chosen = (string)e.ClickedItem; dialog.Hide(); };
        });
        return chosen ?? (result == ContentDialogResult.Primary ? (string?)choices.SelectedItem : null);
    }
    private void PaletteClick(object sender, RoutedEventArgs e) => Guard(Palette);
    private async Task Palette()
    {
        var commands = Commands().ToList();
        foreach (var plugin in session.Plugins.Values)
            foreach (var item in plugin.Commands)
                commands.Add(new($"{plugin.Id}   /   {item.Title}", () => Guard(() => Transform(item.Id, plugin.Id))));
        string? selected = await Pick("コマンド", commands.Select(c => c.Label).ToArray());
        commands.FirstOrDefault(c => c.Label == selected)?.Run();
    }
    private void PreferencesClick(object sender, RoutedEventArgs e) => Guard(Settings);
    private async Task Settings()
    {
        var theme = new ComboBox { Header = "外観", ItemsSource = new[]{"Windows に合わせる", "ライト", "ダーク"}, SelectedIndex = (int)prefs.Theme };
        var size = new Slider { Header = "文字サイズ", Minimum = 13, Maximum = 32, StepFrequency = 1, Value = Editor.FontSize };
        var currentSize = Label("日本語の本文と Markdown");
        size.ValueChanged += (_, _) => currentSize.FontSize = size.Value;
        currentSize.FontSize = size.Value;
        if (!await Confirm("設定", Column(theme, size, currentSize, Label("保存先\n" + vault.Root)), "適用")) return;
        Shell.RequestedTheme = prefs.Theme = (ElementTheme)theme.SelectedIndex;
        prefs.FontSize = Editor.FontSize = size.Value;
        prefs.Persist();
        UpdateTitle();
        Schedule(syntax, 1);
    }

    private static TextBox Body(string title, string text, bool edit = false) => new()
    {
        Header = title, Text = text, TextWrapping = TextWrapping.Wrap, AcceptsReturn = true,
        IsReadOnly = !edit, MaxHeight = 180, MinHeight = 72, IsSpellCheckEnabled = false
    };

    internal sealed record CloudVersion(long Seq, long Created, long Size);
    internal sealed record CloudText(string? Text);
    private async Task<string?> CloudHistory(Vault owner, string path)
    {
        if ((await owner.Call<SyncResult>("status")).Review)
            throw new IOException("先に「保存と同期」で同期する内容を確認してください。");
        long before = 0;
        var peer = session.Peer;
        bool Relevant() => owner == vault && current?.Path == path && !closed &&
            session.Provider == Official && session.Peer == peer;
        while (Relevant())
        {
            var rows = await owner.Call<CloudVersion[]>("officialHistory", new() { ["credentials"] = SyncKey(), ["path"] = path, ["before"] = before });
            if (!Relevant()) return null;
            var options = rows.Select(row =>
                $"{DateTimeOffset.FromUnixTimeMilliseconds(row.Created).LocalDateTime:yyyy/MM/dd HH:mm:ss}    版 {row.Seq}    {row.Size:N0} B").ToList();
            if (rows.Length == 64) options.Add("さらに古い版を見る");
            var selected = await Pick("Sanukite Sync の履歴", options.ToArray());
            if (selected == null || !Relevant()) return null;
            var index = options.IndexOf(selected);
            if (index == rows.Length) { before = rows[^1].Seq; continue; }
            var version = await owner.Call<CloudText>("officialRevision",
                new() { ["credentials"] = SyncKey(), ["path"] = path, ["seq"] = rows[index].Seq });
            if (!Relevant()) return null;
            if (version.Text != null) return version.Text;
            Message("この版は削除記録です。削除前の版を選んでください。");
        }
        return null;
    }

    private async Task History()
    {
        if (current is null) return;
        var owner = vault;
        var path = current.Path;
        var source = session.Provider == Official
            ? await Ask("過去の版", Label(path), "この端末", Official)
            : ContentDialogResult.Primary;
        string? text;
        if (source == ContentDialogResult.Primary)
        {
            var revisions = await owner.Call<Revision[]>("history", new() { ["path"] = path });
            if (owner != vault || current?.Path != path) return;
            text = (await RevisionChoice("過去の版", revisions))?.Text;
        }
        else if (source == ContentDialogResult.Secondary) text = await CloudHistory(owner, path);
        else return;
        if (text == null || owner != vault || current?.Path != path) return;
        if (await Confirm("別のノートに復元", Body("履歴", text), "復元") && owner == vault && current?.Path == path)
            await Navigate(() => CopyRevision(text));
    }
    private const string MissingTitle = "削除・移動前のノートを復元";
    private Task MissingNotes() => Navigate(async () =>
    {
        var path = await Pick(MissingTitle, await vault.Call<string[]>("missingNotes"));
        if (path == null) return;
        var preview = await vault.Call<Note>("missingNote", new() { ["path"] = path });
        var choice = await Ask(MissingTitle, Column(Label(path), Body("この端末に残る版", preview.Text),
            Label("移動先のファイルは残ります。復元したノートも同期の対象になります。")), "元の場所に復元", "新規メモに保存");
        if (choice == ContentDialogResult.Primary)
        {
            LoadNote(await vault.Call<Note>("restoreMissing", new() { ["path"] = path, ["version"] = preview.Version }));
            ScheduleSync();
            Guard(Refresh);
        }
        else if (choice == ContentDialogResult.Secondary) await CopyRevision(preview.Text);
    });

    private async Task<Revision?> RevisionChoice(string title, Revision[] revisions)
    {
        var options = revisions.Select((r, i) => $"{i + 1}  {r.Path}    {r.Text.ReplaceLineEndings(" ").Trim()[..Math.Min(r.Text.ReplaceLineEndings(" ").Trim().Length, 52)]}").ToArray();
        var selected = await Pick(title, options);
        return selected is null ? null : revisions[Array.IndexOf(options, selected)];
    }
    private async Task CopyRevision(string text)
    {
        var saved = await vault.Save(Blank() with { Text = text });
        LoadNote(saved);
        ScheduleSync();
        Guard(Refresh);
    }

    private void DraftsClick(object sender, RoutedEventArgs e) => Guard(Drafts);
    private async Task CheckDrafts()
    {
        var owner = vault;
        var drafts = await owner.Call<Revision[]>("drafts");
        if (owner == vault) Recovery.Visibility = Visible(drafts.Length > 0);
    }

    private async Task Drafts()
    {
        if (composing || navigating) return;
        navigating = true;
        Editor.IsReadOnly = true;
        try
        {
            if (dirty)
            {
                var local = Source();
                var decision = await Ask("保存できなかった変更", Body("手元の原稿", local), "別のノートに保存", "再試行");
                if (decision == ContentDialogResult.Primary)
                {
                    var old = current!;
                    await CopyRevision(local);
                    var drafts = await vault.Call<Revision[]>("drafts");
                    foreach (var draft in drafts.Where(d => d.Path == old.Path && d.Version == old.Version && d.Text == local))
                        await vault.Run("discard", new() { ["id"] = draft.Id });
                    await CheckDrafts();
                }
                else if (decision == ContentDialogResult.Secondary) await Save();
                return;
            }
            var records = await vault.Call<Revision[]>("drafts");
            var item = await RevisionChoice("下書きを復旧", records);
            if (item == null) return;
            var result = await Ask("下書き", Body(item.Path, item.Text), "別のノートに保存", "破棄");
            if (result == ContentDialogResult.Primary) await CopyRevision(item.Text);
            else if (result != ContentDialogResult.Secondary ||
                !await Confirm("下書きを破棄", Label("破棄すると復元できません。"), "破棄")) return;
            await vault.Run("discard", new() { ["id"] = item.Id });
            await CheckDrafts();
        }
        finally { navigating = false; Editor.IsReadOnly = false; }
    }
    private const string TaskListLabel = "選択範囲の未完了タスク";
    private void PluginsClick(object sender, RoutedEventArgs e) => Guard(Plugins);
    private async Task Plugins()
    {
        string[] choices = ["選択範囲の中黒を Markdown に変換", TaskListLabel, "外部拡張フォルダーを選択…", ..session.Plugins.Keys];
        var selected = await Pick("JavaScript 拡張", choices);
        if (selected == choices[0]) await Transform("markdownList");
        else if (selected == choices[1]) await Transform("taskList");
        else if (selected == choices[2])
        {
            var directory = await PickFolder();
            if (directory == null) return;
            var plugin = await vault.Call<Plugin>("install", new() { ["directory"] = directory });
            var info = Label($"{directory}\n\nこの Vault で許可する権限\n{string.Join("\n", plugin.Permissions)}\n\nコマンド\n{string.Join("\n", plugin.Commands.Select(c => c.Title))}");
            if (!await Confirm(plugin.Id, info, "許可")) return;
            await vault.Run("grant", new() { ["directory"] = directory, ["hash"] = plugin.Hash });
            session.Plugins[plugin.Id] = plugin;
            prefs.Persist();
        }
        else if (selected != null && session.Plugins.TryGetValue(selected, out var plugin))
        {
            var command = await Pick(plugin.Id, [..plugin.Commands.Select(c => c.Title), "無効にする"]);
            if (command == "無効にする")
            {
                await vault.Run("revoke", new() { ["id"] = selected });
                session.Plugins.Remove(selected);
                prefs.Persist();
            }
            else if (plugin.Commands.FirstOrDefault(c => c.Title == command) is { } item)
                await Transform(item.Id, plugin.Id);
        }
    }

    private Task Transform(string command, string? plugin = null) => Navigate(async () =>
    {
        if (current == null) return;
        if (sheetVisible) { Message("ノートを表示してから実行してください。"); return; }
        var selection = Editor.TextDocument.Selection;
        int start = TextMap.ByteAt(current.Text, selection.StartPosition);
        int end = TextMap.ByteAt(current.Text, selection.EndPosition);
        if (end <= start) { Message("対象のテキストを選択してください。"); return; }
        var result = await vault.Call<JsonElement>("command", new() { ["path"] = current.Path, ["version"] = current.Version, ["start"] = start, ["end"] = end, ["command"] = command, ["plugin"] = plugin });
        if (result.TryGetProperty("items", out var items))
        {
            string title = plugin == null ? TaskListLabel : $"{plugin}  /  {command}";
            await Ask(title, PluginList(items), "", close:"閉じる");
            return;
        }
        await Review([result.Deserialize(WireJson.Default.Proposal) ?? throw new IOException("提案を読み取れません")]);
    });

    private static ScrollViewer PluginList(JsonElement items)
    {
        var body = Column(Label(items.GetArrayLength() == 0 ? "該当する項目はありません" :
            $"{items.GetArrayLength()} 件  ·  読み取り専用"));
        foreach (var item in items.EnumerateArray())
        {
            body.Children.Add(Subheading(item.GetProperty("title").GetString()!));
            if (item.TryGetProperty("description", out var detail))
                body.Children.Add(Label(detail.GetString()!));
        }
        return new ScrollViewer { Content = body, MaxHeight = 400 };
    }
}
