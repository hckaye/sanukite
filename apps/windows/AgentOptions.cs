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
    private bool updatingChoices, providerAvailable;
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
            providerAvailable = SendButton.IsEnabled = false;
            EnableChoices(false);
            Guard(async () =>
            {
                try
                {
                    await ClearChat();
                    await CheckAgents();
                }
                finally { EnableChoices(true); }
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
            AgentProvider.ItemsSource = new[] { "Codex", "Claude Code", "Gemini CLI", Tr("OpenAI compatible") };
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
            if (!refreshModels && AgentEffort.IsEnabled) SendButton.IsEnabled = providerAvailable;
            EndpointButton.Visibility = Visible(UsesApi);
        }
        finally { updatingChoices = false; }
    }

    private async Task CheckAgents()
    {
        if (sending || activeTask != null || closed) return;
        string agent = Provider;
        SendButton.IsEnabled = false;
        var choices = LoadChoices(true);
        var installed = UsesApi ? null : await vault.Call<AgentList>("agentAvailability");
        await choices;
        if (closed || sending || activeTask != null || Provider != agent) return;
        bool available = agent switch { "codex" => installed!.Codex, "claude" => installed!.Claude,
            "gemini" => installed!.Gemini, _ => true };
        Activity.Text = !available ? Tr("{0} not found", AgentProvider.SelectedItem)
            : UsesApi && Uri.TryCreate(prefs.ApiEndpoint, UriKind.Absolute, out var url) ? url.Authority : "";
        providerAvailable = SendButton.IsEnabled = available;
    }

    private static JsonObject ApiFields(string endpoint, string protocol, string key) => new()
    {
        ["endpoint"] = endpoint, ["protocol"] = protocol, ["apiKey"] = key
    };

    private void EditEndpoint(object sender, RoutedEventArgs e) => Guard(ConfigureEndpoint);

    private async Task ConfigureEndpoint()
    {
        if (!UsesApi || activeTask != null || sending || dialogOpen) return;
        var address = new TextBox { Header = Tr("Endpoint URL"), PlaceholderText = "http://localhost:1234/v1",
            Text = prefs.ApiEndpoint, IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, MaxLength = 4096 };
        var protocol = new ComboBox { Header = Tr("API type"), HorizontalAlignment = HorizontalAlignment.Stretch,
            ItemsSource = new[] { "Chat Completions", "Responses" }, SelectedIndex = prefs.ApiProtocol == "responses" ? 1 : 0 };
        var key = new PasswordBox { Header = Tr("API key (optional, kept in memory)"), Password = apiKey,
            PasswordRevealMode = PasswordRevealMode.Hidden, MaxLength = 8192 };
        var model = new ComboBox { Header = Tr("Model ID"), IsEditable = true,
            IsTextSearchEnabled = false, HorizontalAlignment = HorizontalAlignment.Stretch };
        var fetch = new Button { Content = Tr("Fetch models") };
        var status = Label("");
        var warning = Label(Tr("HTTP sends the API key and messages without encryption."));
        var column = Column(address, protocol, key, warning, model, fetch, status);
        string[] models = apiModels;
        SetModels(model, models, SelectedModel, false);
        foreach (var (control, label) in new (FrameworkElement, object)[] {
            (address, address.Header), (protocol, protocol.Header), (key, key.Header), (model, model.Header) })
            AutomationProperties.SetName(control, label.ToString());
        string Endpoint() => address.Text.Trim();
        string Protocol() => protocol.SelectedIndex == 1 ? "responses" : "chat";
        string ModelId() => (model.Text ?? "").Trim();
        bool open = true, loading = false;
        var result = await Ask(Tr("API settings"), new ScrollViewer { Content = column }, Tr("Apply"), init: dialog =>
        {
            void Validate()
            {
                bool ok = Uri.TryCreate(Endpoint(), UriKind.Absolute, out var url) && url.Scheme is "http" or "https"
                    && url.Host != "" && url.UserInfo == "" && url.Query == "" && url.Fragment == ""
                    && !Endpoint().Contains('\\') && Endpoint().StartsWith(url.Scheme + "://", StringComparison.OrdinalIgnoreCase)
                    && !Endpoint().Split('/')[2].Contains('@');
                var path = ok ? url!.AbsolutePath.TrimEnd('/') : "";
                bool chat = path.EndsWith("/chat/completions", StringComparison.Ordinal);
                bool responses = path.EndsWith("/responses", StringComparison.Ordinal);
                if (chat || responses) protocol.SelectedIndex = chat ? 0 : 1;
                protocol.IsEnabled = !loading && !chat && !responses;
                warning.Visibility = Visible(ok && url!.Scheme == "http" && !url.IsLoopback);
                address.Description = Endpoint().Length > 0 && !ok ? Tr("Invalid endpoint URL") : null;
                fetch.IsEnabled = !loading && ok;
                dialog.IsPrimaryButtonEnabled = !loading && ok;
                status.Visibility = Visible(status.Text.Length > 0);
            }
            string last = Endpoint();
            protocol.SelectionChanged += (_, _) => key.Password = "";
            address.TextChanged += (_, _) =>
            {
                if (last != Endpoint())
                {
                    last = Endpoint();
                    key.Password = "";
                    status.Text = "";
                    models = [];
                    SetModels(model, models, "", false);
                }
                Validate();
            };
            fetch.Click += async (_, _) =>
            {
                if (loading || !fetch.IsEnabled) return;
                loading = true;
                address.IsEnabled = key.IsEnabled = model.IsEnabled = false;
                status.Text = Tr("Fetching models…");
                Validate();
                try
                {
                    var list = await vault.Call<string[]>("agentModels", ApiFields(Endpoint(), Protocol(), key.Password.Trim()));
                    if (!open) return;
                    models = list;
                    string current = ModelId();
                    SetModels(model, models, current == "" && list.Length == 1 ? list[0] : current, false);
                    status.Text = Tr("{0} models", list.Length);
                    model.IsEnabled = true;
                    model.Focus(FocusState.Programmatic);
                    model.IsDropDownOpen = true;
                }
                catch (Exception ex) { if (open) status.Text = ex.Message; }
                finally
                {
                    if (open)
                    {
                        address.IsEnabled = key.IsEnabled = model.IsEnabled = true;
                        loading = false;
                        Validate();
                    }
                }
            };
            Validate();
        });
        open = false;
        if (result != ContentDialogResult.Primary || closed || !UsesApi) return;
        string token = key.Password.Trim();
        if (Endpoint() != prefs.ApiEndpoint || Protocol() != prefs.ApiProtocol || apiKey != token)
        {
            await ClearChat();
            if (Endpoint() != prefs.ApiEndpoint)
                foreach (string id in prefs.Efforts.Keys.Where(s => s.StartsWith("openai/", StringComparison.Ordinal)).ToArray())
                    prefs.Efforts.Remove(id);
        }
        prefs.ApiEndpoint = Endpoint();
        prefs.ApiProtocol = Protocol();
        prefs.Models[Provider] = ModelId();
        apiKey = token;
        apiModels = models;
        if (!IsSmoke) prefs.Persist();
        await CheckAgents();
        if (SelectedModel == "") AgentModel.Focus(FocusState.Programmatic);
    }
}
