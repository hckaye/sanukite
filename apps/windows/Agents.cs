using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private readonly DispatcherTimer agentTimer = new();
    private string? activeTask, conversation, finished;
    private TextBlock? answer;
    private bool expanded, reading, showAgent, sending, agentConfigured;
    private static readonly string[] Agents = ["codex","claude","gemini"];
    private void ConfigureAgent()
    {
        if (agentConfigured) return;
        agentConfigured = true;
        FindName(nameof(AgentPane));
        agentTimer.Tick += (_, _) => Guard(ReadAgent);
        Prompt.PreviewKeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Enter && IsKeyDown(VirtualKey.Control))
            {
                e.Handled = true;
                if (activeTask == null) Guard(SendPrompt);
            }
        };
        Model.SelectionChanged += (_, _) =>
        {
            if (ready) Guard(async () => { await ReleaseResult(); ResetThread(); await CheckAgents(); });
        };
    }
    private void LayoutAgent()
    {
        if (!agentConfigured) return;
        AgentPane.Height = expanded ? Math.Max(160, Shell.ActualHeight - 152) : Math.Clamp(Shell.ActualHeight * .42, 160, 420);
        AgentPane.Visibility = Visible(showAgent && !focused);
    }
    private async Task CheckAgents()
    {
        var installed = await vault.Call<AgentList>("agentAvailability");
        if (closed || sending || activeTask != null) return;
        bool available = Model.SelectedIndex switch { 0 => installed.Codex, 1 => installed.Claude, _ => installed.Gemini };
        Activity.Text = available ? "端末の CLI を使用" : "CLI のインストールとログインが必要です";
        SendButton.IsEnabled = available;
        if (!available) Message($"{Model.SelectedItem} をインストールし、CLI からログインしてください。");
    }
    private void AgentClick(object sender, RoutedEventArgs e) => Guard(ToggleAgent);
    private async Task ToggleAgent()
    {
        ConfigureAgent();
        showAgent = !showAgent;
        focused = false;
        Layout();
        if (!showAgent) { FocusEditor(); return; }
        if (Messages.Children.Count == 0) ResetThread();
        Prompt.Focus(FocusState.Programmatic);
        await CheckAgents();
    }
    private void ExpandAgent(object sender, RoutedEventArgs e)
    {
        expanded = !expanded;
        LayoutAgent();
    }
    private void ResetChat(object sender, RoutedEventArgs e)
    {
        if (activeTask != null || sending) { Message("先に実行を停止してください。"); return; }
        Guard(async () => { await ReleaseResult(); ResetThread(); });
    }
    private void ResetThread()
    {
        conversation = null;
        answer = null;
        Messages.Children.Clear();
        Prompt.Text = "";
        Messages.Children.Add(Label("ログイン済みの CLI を使います。依頼内容と参照したノートが AI 提供元へ送られる場合があります。"));
    }
    private void SendOrStop(object sender, RoutedEventArgs e)
    {
        if (activeTask == null) Guard(SendPrompt);
        else Guard(StopAgent);
    }
    private async Task SendPrompt()
    {
        var prompt = Prompt.Text.Trim();
        if (prompt == "" || sending || activeTask != null || composing || !SendButton.IsEnabled) return;
        string name = Model.SelectedItem.ToString()!;
        string agent = Agents[Model.SelectedIndex];
        var owner = vault;
        if (conversation == null && !await Confirm(name + " に依頼",
            Label(vault.Root + "\n\n端末の CLI をこの Vault で実行します。依頼内容と参照したノートが AI 提供元へ送信される場合があります。CLI が直接行う変更には MCP の承認が適用されません。"), "送信")) return;
        if (vault != owner) return;
        await StartPrompt(owner, prompt, name, agent);
    }
    private async Task StartPrompt(Vault owner, string prompt, string name, string agent)
    {
        sending = true;
        Model.IsEnabled = SendButton.IsEnabled = false;
        Activity.Text = "起動中";
        try
        {
            await Save();
            await ReleaseResult();
            Prompt.IsEnabled = false;
            // For an app, the core adds the rules of HTML apps and the form of an answer whose files can be reviewed.
            var result = await owner.Call<ResourceId>("agentStart", new()
                { ["agent"] = agent, ["prompt"] = prompt, ["session"] = conversation, ["app"] = AppRequest.IsChecked == true });
            if (owner != vault || closed) { await owner.Run("agentStop", new() { ["id"] = result.Id }); return; }
            activeTask = result.Id;
            Prompt.Text = "";
            Messages.Children.Add(Column(new TextBlock { Text = "あなた", Opacity = .7 },Label(prompt)));
            answer = Label("…");
            Messages.Children.Add(Column(new TextBlock { Text = name, Opacity = .7 },answer));
            SendButton.Content = "停止";
            Activity.Text = "実行中";
            Schedule(agentTimer, 280);
        }
        finally
        {
            sending = false;
            Prompt.IsEnabled = true;
            SendButton.IsEnabled = true;
            if (activeTask == null) { Model.IsEnabled = true; Activity.Text = "開始できませんでした"; }
        }
    }
    private async Task ReadAgent()
    {
        if (activeTask is not string id || reading) return;
        reading = true;
        try
        {
            var result = await vault.Call<Reading>("agentRead", new() { ["id"] = id });
            if (activeTask != id) return;
            if (answer != null && answer.Text != result.Text && result.Text != "")
            {
                answer.Text = result.Text;
                ThreadScroll.ChangeView(null, ThreadScroll.ScrollableHeight, null, true);
            }
            if (!result.Closed) return;
            if (result.Success && !string.IsNullOrWhiteSpace(result.Session)) conversation = result.Session;
            finished = id;
            activeTask = null;
            agentTimer.Stop();
            Model.IsEnabled = true;
            SendButton.Content = "送信";
            if (result.Success && result.Text != "")
                Messages.Children.Add(ToolButton("選択した範囲に置換を提案", "ノート内の選択箇所と AI の応答の差分を確認",
                    () => ProposeAnswer(id)));
            if (result.Success && result.Files is { Length: > 0 } files)
                Messages.Children.Add(ToolButton($"生成されたファイルを確認   {files.Length} 件", "回答に含まれるファイルと現在の内容の差分を確認してから保存",
                    () => ProposeFiles(id)));
            Activity.Text = result.Success ? "完了" : "失敗 · CLI のログイン状態を確認してください";
            ScheduleCheck();
        }
        catch { agentTimer.Stop(); throw; }
        finally { reading = false; }
    }
    private Task ProposeAnswer(string id) => Navigate(async () =>
    {
        if (id != finished || current == null) { Message("直前の応答だけを利用できます。"); return; }
        var selected = Editor.TextDocument.Selection;
        int start = TextMap.ByteAt(current.Text, selected.StartPosition);
        int end = TextMap.ByteAt(current.Text, selected.EndPosition);
        if (start >= end) { Message("置き換えたい箇所をノート内で選択してください。"); return; }
        var proposal = await vault.Call<Proposal>("agentPropose", new() { ["id"] = id, ["path"] = current.Path, ["version"] = current.Version, ["start"] = start, ["end"] = end });
        await Review([proposal]);
    });
    // Every file of the answer becomes a proposal. Nothing is written before the review approves it.
    private Task<Proposal[]> OfferFiles(string id) => vault.Call<Proposal[]>("agentPropose", new() { ["id"] = id, ["files"] = true });
    private Task ProposeFiles(string id) => Navigate(async () =>
    {
        if (id != finished) { Message("直前の応答だけを利用できます。"); return; }
        await Review(await OfferFiles(id));
    });
    private async Task ReleaseResult()
    {
        if (finished is not string id) return;
        finished = null;
        await vault.Run("agentStop", new() { ["id"] = id });
    }
    private async Task StopAgent()
    {
        if (activeTask is not string id) return;
        activeTask = null;
        agentTimer.Stop();
        Model.IsEnabled = true;
        SendButton.Content = "送信";
        Activity.Text = "停止";
        await vault.Run("agentStop", new() { ["id"] = id });
    }
    private async Task EndAgent()
    {
        if (!agentConfigured) return;
        if (sending) throw new IOException("AI の起動をお待ちください。");
        await StopAgent();
        await ReleaseResult();
        showAgent = expanded = false;
        ResetThread();
        LayoutAgent();
    }
}
