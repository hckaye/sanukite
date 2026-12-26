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
        Activity.Text = available ? "" : Tr("{0} not found", Model.SelectedItem);
        SendButton.IsEnabled = available;
    }
    private void AgentClick(object sender, RoutedEventArgs e) => Guard(ToggleAgent);
    private async Task ToggleAgent()
    {
        ConfigureAgent();
        showAgent = !showAgent;
        focused = false;
        Layout();
        if (!showAgent) { FocusEditor(); return; }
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
        if (activeTask != null || sending) { Message(Tr("Stop the current request first.")); return; }
        Guard(async () => { await ReleaseResult(); ResetThread(); });
    }
    private void ResetThread()
    {
        conversation = null;
        answer = null;
        Messages.Children.Clear();
        Prompt.Text = "";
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
        if (conversation == null && !await Confirm(Tr("Send to {0}", name),
            Label(vault.Root + Tr("\n\nYour prompt and the notes accessed by the CLI may be sent to the AI provider. Direct file edits by the CLI bypass MCP approval.")), Tr("Send"))) return;
        if (vault != owner) return;
        await StartPrompt(owner, prompt, name, agent);
    }
    private async Task StartPrompt(Vault owner, string prompt, string name, string agent)
    {
        sending = true;
        Model.IsEnabled = SendButton.IsEnabled = false;
        Activity.Text = Tr("Starting…");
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
            Messages.Children.Add(Column(new TextBlock { Text = Tr("You"), Opacity = .7 },Label(prompt)));
            answer = Label("…");
            Messages.Children.Add(Column(new TextBlock { Text = name, Opacity = .7 },answer));
            SendButton.Content = Tr("Stop");
            Activity.Text = Tr("Running");
            Schedule(agentTimer, 280);
        }
        finally
        {
            sending = false;
            Prompt.IsEnabled = true;
            SendButton.IsEnabled = true;
            if (activeTask == null) { Model.IsEnabled = true; Activity.Text = Tr("Could not start"); }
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
            SendButton.Content = Tr("Send");
            if (result.Success && result.Text != "")
                Messages.Children.Add(ToolButton(Tr("Compare with selection"), Tr("Compare the response with selected text"),
                    () => ProposeAnswer(id)));
            if (result.Success && result.Files is { Length: > 0 } files)
                Messages.Children.Add(ToolButton(Tr("Review files ({0})", files.Length), Tr("Compare files before saving"),
                    () => ProposeFiles(id)));
            Activity.Text = result.Success ? Tr("Done") : Tr("Request failed. Check CLI sign-in.");
            ScheduleCheck();
        }
        catch { agentTimer.Stop(); throw; }
        finally { reading = false; }
    }
    private Task ProposeAnswer(string id) => Navigate(async () =>
    {
        if (id != finished || current == null) { Message(Tr("Only the latest response is available.")); return; }
        var selected = Editor.TextDocument.Selection;
        int start = TextMap.ByteAt(current.Text, selected.StartPosition);
        int end = TextMap.ByteAt(current.Text, selected.EndPosition);
        if (start >= end) { Message(Tr("Select the text to replace.")); return; }
        var proposal = await vault.Call<Proposal>("agentPropose", new() { ["id"] = id, ["path"] = current.Path, ["version"] = current.Version, ["start"] = start, ["end"] = end });
        await Review([proposal]);
    });
    // Every file of the answer becomes a proposal. Nothing is written before the review approves it.
    private Task<Proposal[]> OfferFiles(string id) => vault.Call<Proposal[]>("agentPropose", new() { ["id"] = id, ["files"] = true });
    private Task ProposeFiles(string id) => Navigate(async () =>
    {
        if (id != finished) { Message(Tr("Only the latest response is available.")); return; }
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
        SendButton.Content = Tr("Send");
        Activity.Text = Tr("Stop");
        await vault.Run("agentStop", new() { ["id"] = id });
    }
    private async Task EndAgent()
    {
        if (!agentConfigured) return;
        if (sending) throw new IOException(Tr("Starting…"));
        await StopAgent();
        await ReleaseResult();
        showAgent = expanded = false;
        ResetThread();
        LayoutAgent();
    }
}
