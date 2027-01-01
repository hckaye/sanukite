using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private readonly DispatcherTimer agentTimer = new();
    private string? activeTask, conversation, finished;
    private TextBlock? answer;
    private Button? compareAnswer, reviewFiles;
    private bool expanded, reading, showAgent, sending, agentConfigured;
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
        ConfigureChoices();
        Editor.SelectionChanged += (_, _) => UpdateComparison();
    }
    private void UpdateComparison()
    {
        if (compareAnswer == null) return;
        var selection = Editor.TextDocument.Selection;
        compareAnswer.IsEnabled = current != null && !sheetVisible && Editor.Visibility == Visibility.Visible &&
            selection.StartPosition != selection.EndPosition;
    }
    private void LayoutAgent()
    {
        if (!agentConfigured) return;
        double width = Shell.ActualWidth - Left.Width.Value;
        bool compact = width < 735;
        Grid.SetRow(AgentChoices, compact ? 1 : 0);
        Grid.SetColumn(AgentChoices, compact ? 0 : 1);
        Grid.SetColumnSpan(AgentChoices, compact ? 3 : 1);
        AgentChoices.Margin = new(0, compact ? 6 : 0, 0, 0);
        AgentChanges.Visibility = Visible(width >= 432);
        AISettingsLabel.Visibility = Visible(width >= 404);
        UpdateComparison();
        int minimum = compact ? 192 : 160;
        AgentPane.Height = expanded ? Math.Max(minimum, Shell.ActualHeight - 152) : Math.Clamp(Shell.ActualHeight * .42, minimum, 420);
        AgentPane.Visibility = Visible(showAgent && !focused);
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
        if (showAgent && AgentSetup.Visibility == Visibility.Visible) SetupButton.Focus(FocusState.Programmatic);
    }
    private void ExpandAgent(object sender, RoutedEventArgs e)
    {
        expanded = !expanded;
        LayoutAgent();
    }
    private void ResetChat(object sender, RoutedEventArgs e)
    {
        if (activeTask != null || sending) { Message(Tr("Stop the current request first.")); return; }
        Guard(ClearChat);
    }
    private async Task ClearChat()
    {
        string? previous = conversation;
        var owner = vault;
        conversation = null;
        answer = null;
        compareAnswer = reviewFiles = null;
        Messages.Children.Clear();
        Activity.Text = "";
        await ReleaseResult();
        if (previous != null) await owner.Run("agentForget", new() { ["session"] = previous });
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
        if (UsesApi && (prefs.ApiEndpoint.Length == 0 || SelectedModel.Length == 0))
        {
            if (prefs.ApiEndpoint.Length == 0) await ConfigureEndpoint();
            if (SelectedModel == "" && prefs.ApiEndpoint != "")
            {
                Activity.Text = Tr("Enter a model ID.");
                AgentModel.Focus(FocusState.Programmatic);
            }
            return;
        }
        string name = AgentProvider.SelectedItem.ToString()!;
        var owner = vault;
        if (conversation == null)
        {
            string details = UsesApi ? prefs.ApiEndpoint + "\n\n" + Tr("Messages in this chat will be sent to this endpoint.")
                : vault.Root + Tr("\n\nYour prompt and the notes accessed by the CLI may be sent to the AI provider. Direct file edits by the CLI bypass MCP approval.");
            if (UsesApi && new Uri(prefs.ApiEndpoint) is { Scheme: "http", IsLoopback: false })
                details += "\n" + Tr("HTTP sends the API key and messages without encryption.");
            if (!await Confirm(Tr("Send to {0}", name), Label(details), Tr("Send"))) return;
        }
        if (vault != owner || closed) return;
        await StartPrompt(owner, prompt);
    }
    private async Task StartPrompt(Vault owner, string prompt)
    {
        var name = AgentProvider.SelectedItem.ToString()!;
        string model = SelectedModel, effort = SelectedEffort;
        var fields = UsesApi ? ApiFields(prefs.ApiEndpoint, prefs.ApiProtocol, apiKey) : new JsonObject();
        fields["agent"] = Provider;
        fields["prompt"] = prompt;
        fields["session"] = conversation;
        fields["model"] = model;
        fields["effort"] = effort;
        fields["app"] = AppRequest.IsChecked == true;
        sending = true;
        bool here = HasFocus(AgentPane);
        EnableChoices(false);
        Prompt.IsEnabled = SendButton.IsEnabled = false;
        Activity.Text = Tr("Starting…");
        try
        {
            await Save();
            await ReleaseResult();
            var result = await owner.Call<ResourceId>("agentStart", fields);
            if (owner != vault || closed) { await owner.Run("agentStop", new() { ["id"] = result.Id }); return; }
            activeTask = result.Id;
            Prompt.Text = "";
            Messages.Children.Add(Column(new TextBlock { Text = Tr("You"), Opacity = .7 },Label(prompt)));
            answer = Label("…");
            if (model != "") name += " · " + model;
            if (effort != "") name += " · " + EffortLabel(effort);
            Messages.Children.Add(Column(new TextBlock { Text = name, Opacity = .7, TextWrapping = TextWrapping.Wrap }, answer));
            ShowLastWords();
            SendButton.Content = Tr("Stop");
            Activity.Text = Tr("Running");
            Schedule(agentTimer, 280);
        }
        finally
        {
            sending = false;
            Prompt.IsEnabled = true;
            SendButton.IsEnabled = true;
            if (here && !closed && showAgent) Prompt.Focus(FocusState.Programmatic);
            if (activeTask == null) { EnableChoices(true); Activity.Text = Tr("Could not start"); }
        }
    }
    private void ShowLastWords()
    {
        ThreadScroll.UpdateLayout();
        ThreadScroll.ChangeView(null, ThreadScroll.ScrollableHeight, null, true);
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
                // Whoever scrolled up to read stays there.
                bool follows = ThreadScroll.VerticalOffset >= ThreadScroll.ScrollableHeight - 24;
                answer.Text = result.Text;
                if (follows) ShowLastWords();
            }
            if (!result.Closed) return;
            if (result.Success && !string.IsNullOrWhiteSpace(result.Session)) conversation = result.Session;
            finished = id;
            activeTask = null;
            agentTimer.Stop();
            EnableChoices(true);
            SendButton.Content = Tr("Send");
            if (result.Success && result.Text != "")
            {
                compareAnswer = ToolButton(Tr("Compare with selection"), Tr("Compare the response with selected text"),
                    () => ProposeAnswer(id));
                UpdateComparison();
                Messages.Children.Add(compareAnswer);
            }
            if (result.Success && result.Files is { Length: > 0 } files)
            {
                reviewFiles = ToolButton(Tr("Review files ({0})", files.Length), Tr("Compare files before saving"),
                    () => ProposeFiles(id));
                Messages.Children.Add(reviewFiles);
            }
            Activity.Text = result.Success ? "" : Tr("Request failed");
            if (!UsesApi) ScheduleCheck();
        }
        catch { await StopAgent(); throw; }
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
        if (compareAnswer != null) Messages.Children.Remove(compareAnswer);
        if (reviewFiles != null) Messages.Children.Remove(reviewFiles);
        compareAnswer = reviewFiles = null;
        await vault.Run("agentStop", new() { ["id"] = id });
    }
    private async Task StopAgent()
    {
        if (activeTask is not string id) return;
        activeTask = null;
        agentTimer.Stop();
        EnableChoices(true);
        SendButton.Content = Tr("Send");
        Activity.Text = Tr("Stopped");
        if (answer?.Text == "…") answer.Text = Activity.Text;
        await vault.Run("agentStop", new() { ["id"] = id });
    }
    private async Task EndAgent()
    {
        if (!agentConfigured) return;
        if (sending) throw new IOException(Tr("Starting…"));
        await StopAgent();
        await ClearChat();
        ++optionsRevision;
        apiKey = "";
        apiModels = [];
        Prompt.Text = "";
        showAgent = expanded = false;
        LayoutAgent();
    }
}
