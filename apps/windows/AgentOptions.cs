using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private static readonly string[] Agents = ["codex", "claude", "gemini", "openai"];
    private string[] efforts = [], apiModels = [];
    private string apiKey = "";
    private int optionsRevision;
    private bool updatingChoices, providerChecked, providerMissing;
    private static string[] ProviderNames => ["Codex", "Claude Code", "Gemini CLI", Tr("OpenAI-compatible")];
    private string Provider => prefs.AgentProvider;
    private bool UsesApi => Provider == "openai";
    private string SelectedModel => prefs.Models.GetValueOrDefault(Provider, "");
    private string EffortKey => Provider + "/" + SelectedModel;
    private string SelectedEffort => AgentEffort.SelectedIndex > 0 ? efforts[AgentEffort.SelectedIndex - 1] : "";

    private void ConfigureChoices()
    {
        LocalizeChoices();
        AgentProvider.SelectionChanged += (_, _) =>
        {
            if (updatingChoices || AgentProvider.SelectedIndex < 0) return;
            string agent = Agents[AgentProvider.SelectedIndex];
            if (agent == Provider) return;
            prefs.AgentProvider = agent;
            apiKey = "";
            apiModels = [];
            providerChecked = SendButton.IsEnabled = false;
            bool here = HasFocus(AgentProvider);
            EnableChoices(false);
            Guard(async () =>
            {
                try
                {
                    await ClearChat();
                    await CheckAgents();
                }
                finally
                {
                    EnableChoices(true);
                    if (here && !closed && showAgent) AgentProvider.Focus(FocusState.Programmatic);
                }
            });
        };
        AgentModel.SelectionChanged += (_, _) =>
        {
            if (updatingChoices) return;
            string model = !UsesApi && AgentModel.SelectedIndex == 0 ? "" : (AgentModel.SelectedItem as string ?? "").Trim();
            if (SelectedModel == model) return;
            prefs.Models[Provider] = model;
            Guard(() => LoadChoices(false));
        };
        AgentEffort.SelectionChanged += (_, _) =>
        {
            if (updatingChoices || AgentEffort.SelectedIndex < 0) return;
            if (SelectedEffort == "") prefs.Efforts.Remove(EffortKey);
            else prefs.Efforts[EffortKey] = SelectedEffort;
        };
    }

    private void LocalizeChoices()
    {
        updatingChoices = true;
        try
        {
            if (!Agents.Contains(Provider)) prefs.AgentProvider = Agents[0];
            AgentProvider.ItemsSource = ProviderNames;
            AgentProvider.SelectedIndex = Array.IndexOf(Agents, Provider);
        }
        finally { updatingChoices = false; }
    }

    private void EnableChoices(bool enabled)
    {
        AgentProvider.IsEnabled = AgentModel.IsEnabled = AgentEffort.IsEnabled = enabled;
        EndpointButton.IsEnabled = AppRequest.IsEnabled = enabled;
    }

    private static void SetModels(ComboBox box, string[] models, string selected, bool allowDefault)
    {
        var items = new List<string>();
        if (allowDefault) items.Add(Tr("Default model"));
        if (selected != "" && !models.Contains(selected)) items.Add(selected);
        items.AddRange(models);
        box.ItemsSource = items.ToArray();
        box.SelectedIndex = selected == "" ? (allowDefault ? 0 : -1) : items.IndexOf(selected);
        box.PlaceholderText = Tr("Model ID");
    }

    private static string EffortLabel(string effort) => effort switch
    {
        "none" => Tr("None"),
        "minimal" => Tr("Minimal"),
        "low" => Tr("Low"),
        "medium" => Tr("Medium"),
        "high" => Tr("High"),
        "xhigh" => Tr("Extra high"),
        "max" => Tr("Maximum"),
        _ => effort
    };

    private async Task LoadChoices(bool refreshModels)
    {
        int revision = ++optionsRevision;
        string agent = Provider, model = SelectedModel;
        AgentEffort.IsEnabled = SendButton.IsEnabled = false;
        var result = await vault.Call<AgentOptions>("agentOptions", new() { ["agent"] = agent, ["model"] = model });
        if (closed || revision != optionsRevision || Provider != agent) return;
        updatingChoices = true;
        try
        {
            if (refreshModels)
                SetModels(AgentModel, UsesApi ? apiModels : result.Models, model, !UsesApi);
            efforts = result.Efforts;
            AgentEffort.ItemsSource = new[] { Tr("Effort (default)") }.Concat(efforts.Select(EffortLabel)).ToArray();
            AgentEffort.SelectedIndex = Array.IndexOf(efforts, prefs.Efforts.GetValueOrDefault(EffortKey, "")) + 1;
            AgentEffort.Visibility = Visible(efforts.Length > 0);
            AgentEffort.IsEnabled = activeTask == null && !sending;
            if (!refreshModels && AgentEffort.IsEnabled) SendButton.IsEnabled = providerChecked;
        }
        finally { updatingChoices = false; }
    }

    private async Task CheckAgents()
    {
        if (sending || activeTask != null || closed) return;
        string agent = Provider;
        SendButton.IsEnabled = false;
        var choices = LoadChoices(true);
        var installed = UsesApi && prefs.ApiEndpoint.Length > 0 ? null : await vault.Call<AgentList>("agentAvailability");
        await choices;
        if (closed || sending || activeTask != null || Provider != agent) return;
        bool available = agent switch { "codex" => installed!.Codex, "claude" => installed!.Claude,
            "gemini" => installed!.Gemini, _ => true };
        Activity.Text = !available ? Tr("{0} not found", AgentProvider.SelectedItem)
            : UsesApi && Uri.TryCreate(prefs.ApiEndpoint, UriKind.Absolute, out var url) ? url.Authority : "";
        if (UsesApi && apiKey.Length == 0)
        {
            if (prefs.TryReadApiKey(out string? stored)) apiKey = stored ?? "";
            else Activity.Text = Tr("Re-enter the API key.");
        }
        if (UsesApi && prefs.ApiEndpoint.Length == 0) Activity.Text = Tr("No endpoint configured");
        // The button works without them too, and then it says what is missing.
        providerChecked = SendButton.IsEnabled = true;
        providerMissing = !available || UsesApi && prefs.ApiEndpoint.Length == 0;
        bool nothing = prefs.ApiEndpoint.Length == 0 && installed is { Codex: false, Claude: false, Gemini: false };
        AgentSetup.Visibility = Visible(nothing);
        ThreadScroll.Visibility = AgentInput.Visibility = AgentChoices.Visibility = Visible(!nothing);
    }

    // What the panel needs and the way there, in place of the answers. A message that was typed stays.
    private void ShowSetup()
    {
        AgentSetup.Visibility = Visibility.Visible;
        ThreadScroll.Visibility = Visibility.Collapsed;
        Announce(SetupWords, SetupWords.Text);
    }

    private static JsonObject ApiFields(string endpoint, string protocol, string key) => new()
    {
        ["endpoint"] = endpoint, ["protocol"] = protocol, ["apiKey"] = key
    };

    private void EditEndpoint(object sender, RoutedEventArgs e) => Guard(ConfigureEndpoint);

    private Task ConfigureEndpoint() => ShowSettings("AI");
}
