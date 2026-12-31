using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private sealed class ConnectionSettings
    {
        private readonly Workspace owner;
        public ComboBox Service { get; } = new() { Width = 222, ItemsSource = ProviderNames };
        private readonly TextBox address = new() { Header = Tr("Endpoint URL"), PlaceholderText = "http://localhost:1234/v1",
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, MaxLength = 4096 };
        private readonly ComboBox protocol = new() { Header = Tr("API type"), ItemsSource = new[] { "Chat Completions", "Responses" } };
        private readonly PasswordBox key = new() { Header = Tr("API key (optional)"), PasswordRevealMode = PasswordRevealMode.Hidden, MaxLength = 8192 };
        private readonly CheckBox remember = new() { Content = Tr("Save API key on this PC") };
        private readonly ComboBox model = new() { Header = Tr("Model ID"), IsEditable = true, IsTextSearchEnabled = false };
        private readonly Button fetch = new() { Content = Tr("Fetch models"), VerticalAlignment = VerticalAlignment.Bottom };
        private readonly TextBlock status = Label("");
        private readonly TextBlock warning = Label(Tr("HTTP sends the API key and messages without encryption."));
        private readonly string initialProvider, initialModel, initialToken;
        private readonly bool savedKey;
        private string lastAddress;
        private string[] models;
        private bool closed, loading;
        public bool ShowPanel { get; private set; }
        public StackPanel View { get; }
        public Action? Changed { get; set; }
        public bool CanSave { get; private set; }
        private string Provider => Agents[Math.Max(0, Service.SelectedIndex)];
        private string Endpoint => address.Text.Trim();
        private string Protocol => protocol.SelectedIndex == 1 ? "responses" : "chat";
        private string Model => (model.Text ?? "").Trim();
        private string Token => key.Password.Trim();
        private bool SaveKey => remember.IsChecked == true && Token.Length > 0;
        private bool Edited => Endpoint != owner.prefs.ApiEndpoint || Protocol != owner.prefs.ApiProtocol ||
            initialToken != Token || savedKey != SaveKey || initialModel != Model;

        // What someone filled in so far, for the same form in another language.
        internal sealed record Form(int Service, string Address, int Protocol, string Key, bool Remember, string Model, string[] Models);
        public Form? Unfinished => CanSave && !Edited && Provider == initialProvider ? null
            : new(Service.SelectedIndex, address.Text, protocol.SelectedIndex, key.Password, remember.IsChecked == true, Model, models);

        public ConnectionSettings(Workspace owner, Form? form = null)
        {
            this.owner = owner;
            initialProvider = owner.Provider;
            initialModel = owner.prefs.Models.GetValueOrDefault("openai", "");
            Service.SelectedIndex = Math.Max(0, Array.IndexOf(Agents, initialProvider));
            lastAddress = address.Text = owner.prefs.ApiEndpoint;
            protocol.SelectedIndex = owner.prefs.ApiProtocol == "responses" ? 1 : 0;
            models = owner.apiModels;
            SetModels(model, models, initialModel, false);
            if (!owner.prefs.TryReadApiKey(out string? stored)) status.Text = Tr("Re-enter the API key.");
            initialToken = key.Password = owner.apiKey.Length == 0 ? stored ?? "" : owner.apiKey;
            savedKey = stored != null;
            remember.IsChecked = savedKey;
            if (form != null)
            {
                Service.SelectedIndex = form.Service;
                address.Text = form.Address;
                lastAddress = Endpoint;
                protocol.SelectedIndex = form.Protocol;
                key.Password = form.Key;
                remember.IsChecked = form.Remember;
                SetModels(model, models = form.Models, form.Model, false);
            }
            ToolTipService.SetToolTip(remember, Tr("Encrypted for your Windows account"));
            var row = new Grid { ColumnSpacing = 12 };
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(model);
            Grid.SetColumn(fetch, 1);
            row.Children.Add(fetch);
            var top = new Grid { ColumnSpacing = 16 };
            top.ColumnDefinitions.Add(new ColumnDefinition());
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(162) });
            top.Children.Add(address);
            Grid.SetColumn(protocol, 1);
            top.Children.Add(protocol);
            var title = Subheading(Tr("OpenAI-compatible API"));
            title.Margin = new(0, 6, 0, 0);
            View = Column(title, top, key, remember, warning, row, status);
            foreach (var (field, name) in new (FrameworkElement, object)[] { (protocol,protocol.Header),
                (address,address.Header), (key,key.Header), (model,model.Header) })
            {
                field.HorizontalAlignment = HorizontalAlignment.Stretch;
                AutomationProperties.SetName(field, name.ToString());
            }
            AutomationProperties.SetLiveSetting(status, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
            Validate();
            Service.SelectionChanged += (_, _) => Validate();
            address.TextChanged += (_, _) =>
            {
                if (lastAddress == Endpoint) return;
                lastAddress = Endpoint;
                models = [];
                SetModels(model, models, "", false);
                ClearCredentials();
            };
            protocol.SelectionChanged += (_, _) => ClearCredentials();
            key.PasswordChanged += (_, _) => { if (!closed) Edit(); };
            remember.Click += (_, _) => Edit();
            model.SelectionChanged += (_, _) => { if (!loading) Edit(); };
            model.TextSubmitted += (_, _) => Edit();
            fetch.Click += async (_, _) => await FetchModels();
        }

        private void ClearCredentials()
        {
            key.Password = "";
            remember.IsChecked = false;
            status.Text = "";
            Edit();
        }

        private void Edit()
        {
            if (closed) return;
            if (Edited && Endpoint.Length != 0) Service.SelectedIndex = Array.IndexOf(Agents, "openai");
            Validate();
        }

        private void Validate()
        {
            if (closed) return;
            string raw = Endpoint;
            bool ok = Uri.TryCreate(raw, UriKind.Absolute, out var url) && url.Scheme is "http" or "https"
                && url.Host != "" && url.UserInfo == "" && url.Query == "" && url.Fragment == ""
                && !raw.Contains('\\') && raw.StartsWith(url.Scheme + "://", StringComparison.OrdinalIgnoreCase)
                && !raw.Split('/')[2].Contains('@');
            var path = ok ? url!.AbsolutePath.TrimEnd('/') : "";
            bool chat = path.EndsWith("/chat/completions", StringComparison.Ordinal);
            bool responses = path.EndsWith("/responses", StringComparison.Ordinal);
            if (chat || responses) protocol.SelectedIndex = chat ? 0 : 1;
            protocol.IsEnabled = !loading && !chat && !responses;
            warning.Visibility = Visible(ok && url!.Scheme == "http" && !url.IsLoopback);
            bool required = Provider == "openai" && (Edited || initialProvider != "openai");
            address.Description = raw.Length > 0 && !ok ? Tr("Invalid endpoint URL") :
                required && raw.Length == 0 ? Tr("Enter the endpoint URL.") : null;
            remember.IsEnabled = !loading && Token.Length > 0;
            fetch.IsEnabled = !loading && ok;
            status.Visibility = Visible(status.Text.Length > 0);
            CanSave = !loading && (ok || raw.Length == 0 && !required);
            Changed?.Invoke();
        }

        private async Task FetchModels()
        {
            if (loading || !fetch.IsEnabled) return;
            Service.SelectedIndex = Array.IndexOf(Agents, "openai");
            loading = true;
            bool here = fetch.FocusState != FocusState.Unfocused, found = false;
            Service.IsEnabled = address.IsEnabled = key.IsEnabled = model.IsEnabled = false;
            status.Text = Tr("Fetching models…");
            Validate();
            try
            {
                var list = await owner.vault.Call<string[]>("agentModels", ApiFields(Endpoint, Protocol, Token));
                if (closed) return;
                models = list;
                string current = Model;
                SetModels(model, list, current == "" && list.Length == 1 ? list[0] : current, false);
                status.Text = Tr("Models: {0}", list.Length);
                found = model.IsEnabled = true;
                model.Focus(FocusState.Programmatic);
                model.IsDropDownOpen = true;
            }
            catch (Exception ex) { if (!closed) status.Text = ex.Message; }
            finally
            {
                if (!closed)
                {
                    Service.IsEnabled = address.IsEnabled = key.IsEnabled = model.IsEnabled = true;
                    loading = false;
                    Validate();
                    if (here && !found) fetch.Focus(FocusState.Programmatic);
                }
            }
        }

        public void Close()
        {
            closed = true;
            key.Password = "";
            Changed = null;
        }

        public async Task<bool> Apply()
        {
            bool connection = Edited;
            if (!connection && Provider == initialProvider) return true;
            if (owner.activeTask != null || owner.sending || owner.dialogOpen)
            {
                status.Text = Tr("Stop the current request first.");
                Validate();
                return false;
            }
            var prefs = owner.prefs;
            string token = Token;
            if (connection)
                Preferences.SaveApiKey(Endpoint, Protocol, SaveKey ? token : null);
            if (owner.agentConfigured && (Provider != owner.Provider || owner.UsesApi &&
                (Endpoint != prefs.ApiEndpoint || Protocol != prefs.ApiProtocol || token != owner.apiKey)))
                await owner.ClearChat();
            if (connection)
            {
                if (Endpoint != prefs.ApiEndpoint)
                    foreach (string id in prefs.Efforts.Keys.Where(s => s.StartsWith("openai/", StringComparison.Ordinal)).ToArray())
                        prefs.Efforts.Remove(id);
                prefs.ApiEndpoint = Endpoint;
                prefs.ApiProtocol = Protocol;
                prefs.Models["openai"] = Model;
            }
            ShowPanel = true;
            prefs.AgentProvider = Provider;
            owner.apiKey = owner.UsesApi ? token : "";
            owner.apiModels = owner.UsesApi ? models : [];
            return true;
        }
    }
}
