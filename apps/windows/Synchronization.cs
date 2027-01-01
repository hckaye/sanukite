using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private const string Official = "Sanukite Sync";
    internal sealed record Managed(string Credentials, string Endpoint, string Key, string Slot, string Refresh, string Token);
    internal sealed record Profile(string Account, long Expires, bool Active, long Used, string? Source, long Capacity, long? ReadUntil, string? StorageNotice);
    internal sealed record PaymentUrl(string Url, string? Reference);
    internal sealed record CloudKey(string Key);
    private sealed record Token(string Access, string Refresh)
    {
        public static Token Read(JsonElement response) =>
            new(response.GetProperty("token").GetString()!, response.GetProperty("refresh").GetString()!);
    }
    private static string? OperatorFile
    {
        get
        {
            string? file = Environment.GetEnvironmentVariable("SANUKITE_OFFICIAL_CONFIG");
            return file != null && Path.IsPathFullyQualified(file) && File.Exists(file) ? file : null;
        }
    }
    private readonly DispatcherTimer syncTimer = new();
    private static string ReviewLabel => Tr("Review sync");
    private bool syncing, awaitingReview;
    // Something was saved while a sync ran. That one may have passed it already.
    private bool syncAgain;
    private string? lastSyncError;
    private bool retryHelps;
    // Something waits for a person: a conflict, a draft or a sign-in.
    private bool syncNeedsHelp;
    private static readonly Dictionary<string,string> Providers = new()
    {
        ["Dropbox"] = "dropbox", ["GitHub"] = "github", ["OneDrive"] = "onedrive",
        ["Google Drive"] = "google", ["Box"] = "box"
    };

    private void ConfigureSync() => syncTimer.Tick += (_, _) => { syncTimer.Stop(); Guard(Synchronize); };
    private void ScheduleSync(int delay = 800)
    {
        if (ready && !closed && !IsSmoke && !awaitingReview && !session.OsFolder && session.Peer != null) Schedule(syncTimer, delay);
    }
    private void SyncClick(object sender, RoutedEventArgs e) => Guard(SyncPanel);

    // What the notice about sync says, and the failure that was told last.
    private string? syncNotice, toldSync;
    // The state line says that the connection is lost for now, and every pause in the writing tries
    // again. Only what waits for the person gets a notice, and only once.
    private void SyncFailed(Exception problem)
    {
        if (problem is TemporaryException || problem.Message == toldSync) return;
        // A way to take something back and text that is not saved stay. The next try tells it then.
        if (Notice is { IsOpen: true } open && open.Message != syncNotice) return;
        toldSync = problem.Message;
        syncNotice = Tr("Sync: {0}", problem.Message);
        Message(syncNotice, InfoBarSeverity.Warning, Tr("Sync and conflicts"), SyncPanel);
    }
    private void SyncWorked()
    {
        toldSync = null;
        if (syncNotice is not { } words) return;
        syncNotice = null;
        CloseNotice(words);
    }

    private async Task SyncPanel()
    {
        if (vault.IsOfflineFolder)
        {
            Message(Tr("Open a vault to sync notes."));
            return;
        }
        if (blockedReason != null || waitingExternal != null) { await Versions(); return; }
        if (syncing) { Message(Tr("Syncing…")); return; }
        if (session.Peer == null)
        {
            string[] choices = [Tr("On this device"), Tr("OS sync folder"), Tr("Connect to Sanukite Server"), ..Providers.Keys];
            if (OperatorFile != null) choices = [..choices, Official];
            var selected = await Pick(Tr("Choose a sync service"), choices);
            if (selected == null) return;
            if (selected == choices[1])
            {
                if (await Confirm(Tr("OS sync folder"), Label(Tr("Open a local copy of a folder managed by your sync provider.")), Tr("Select")) &&
                    await PickFolder() is { } path)
                {
                    await Navigate(() => Switch(path, osFolder: true));
                }
            }
            else if (selected == Official)
            {
                if (session.OsFolder) throw new IOException(Tr("Disable OS sync first."));
                syncing = true;
                try { await ManagedConnect(); }
                finally { syncing = false; }
                if (session.Peer != null) await ReviewConnection();
            }
            else if (Providers.TryGetValue(selected, out var provider))
            {
                if (session.OsFolder) throw new IOException(Tr("Disable OS sync and select “On this device”."));
                await ConnectProvider(selected, provider);
            }
            else if (selected == choices[2])
            {
                if (session.OsFolder) throw new IOException(Tr("Disable OS sync and select “On this device”."));
                var invite = new PasswordBox { Header = Tr("Invitation link") };
                var destination = Label("");
                destination.Visibility = Visibility.Collapsed;
                var pin = new PasswordBox { Header = Tr("PIN (if required)"), MaxLength = 12, IsEnabled = false };
                var warning = Label(vault.Root + Tr("\n\nThe server administrator can read notes and attachments. Deletions sync across devices."));
                var owner = vault;
                // A code that the camera reads goes into the field like a pasted invitation.
                var scanner = new InviteScanner(DispatcherQueue, code => invite.Password = code);
                var choice = await Ask("Sanukite Server", Column(warning, invite, scanner.Area, destination, pin), Tr("Connect"), init: dialog =>
                {
                    int revision = 0;
                    dialog.IsPrimaryButtonEnabled = false;
                    dialog.Closing += (_, _) => { ++revision; _ = scanner.Stop(); };
                    _ = scanner.Prepare();
                    invite.PasswordChanged += async (_, _) =>
                    {
                        int check = ++revision;
                        dialog.IsPrimaryButtonEnabled = pin.IsEnabled = false;
                        pin.Password = "";
                        string code = invite.Password.Trim();
                        destination.Visibility = Visible(code != "");
                        destination.Text = Tr("Checking server…");
                        if (code == "") return;
                        try
                        {
                            var origin = await owner.InviteOrigin(code);
                            if (check != revision) return;
                            destination.Text = Tr("Server  {0}", origin);
                            dialog.IsPrimaryButtonEnabled = pin.IsEnabled = true;
                        }
                        catch (Exception) { if (check == revision) destination.Text = Tr("Invalid invitation."); }
                    };
                });
                if (choice != ContentDialogResult.Primary || owner != vault || !pin.IsEnabled) return;
                syncing = true;
                try
                {
                    var result = await owner.Call<Pairing>("pair", new() { ["invite"] = invite.Password.Trim(), ["pin"] = pin.Password, ["device"] = Environment.MachineName, ["review"] = true });
                    owner.SetCredentials(result.Credentials);
                    session.Peer = $"{result.Origin}  ·  {result.Vault}";
                    session.Provider = null;
                    prefs.Persist();
                }
                finally { syncing = false; }
                await ReviewConnection();
            }
            else
            {
                session.OsFolder = false;
                prefs.Persist();
                Message(Tr("App sync paused. OS settings are unchanged."));
            }
            return;
        }

        var selectedVault = vault;
        await Save();
        var status = await selectedVault.Call<SyncDetails>("syncDetails");
        if (selectedVault != vault || closed || closing || syncing) return;
        awaitingReview = status.Review;
        if (session.Provider == Official && vault.GetCredentials() is string managed)
        {
            var actions = new List<string> { Tr("Sync"), Tr("Subscription and storage") };
            if (!status.Review) actions.Add(Tr("Delete old versions…"));
            var menu = await Pick(Official, [.. actions]);
            if (menu == null) return;
            if (menu == Tr("Delete old versions…"))
            {
                await CleanUpCloudHistory(selectedVault);
                return;
            }
            if (menu == Tr("Subscription and storage"))
            {
                var data = JsonSerializer.Deserialize(managed, WireJson.Default.Managed)!;
                await Account(data.Endpoint, data.Token, true);
                return;
            }
        }
        var decision = await Ask(Tr("Sync"), QueueView(status), status.Review ? Tr("Review") : Tr("Sync now"),
            status.Conflicts > 0 ? Tr("Resolve conflicts") : status.Missing > 0 ? Tr("Needs attention") : Tr("Disconnect"), Tr("Close"));
        if (decision == ContentDialogResult.Primary)
        {
            if (status.Review) { await ReviewConnection(); return; }
            if (lastSyncError != null && !retryHelps && session.Provider != null && vault.GetCredentials() is { } credentials &&
                await Confirm(Tr("Refresh credentials"), Label(Tr("Refresh saved credentials and try again?")), Tr("Update")))
            {
                var owner = vault;
                if (session.Provider == Official) await RefreshManaged(owner, credentials);
                else
                {
                    var updated = await owner.Call<UpdatedKey>("refresh", new() { ["credentials"] = credentials });
                    owner.SetCredentials(updated.Credentials);
                }
            }
            await Synchronize();
        }
        if (decision != ContentDialogResult.Secondary) return;
        if (status.Conflicts > 0) { await Navigate(ResolveConflicts); return; }
        var deletion = Tr("Delete missing files ({0})…", status.Missing);
        if (status.Missing > 0)
        {
            var action = await Pick(Tr("Needs attention"), [deletion, Tr("Disconnect")]);
            if (action == null) return;
            if (action == Tr("Disconnect")) status = status with { Missing = 0 };
        }
        if (status.Missing > 0)
        {
            if (!await Confirm(deletion, Label(Tr("These files are no longer in this folder. Delete them from the sync destination and your other devices as well? This device keeps the last versions in its history.")), Tr("Delete"), final: true)) return;
            await selectedVault.Run("deleteMissing", new() { ["count"] = status.Missing });
            await Synchronize();
        }
        else if (await Confirm(Tr("Disconnect"), Label(DisconnectNotice(status)), Tr("Disconnect")))
        {
            syncTimer.Stop();
            if (syncing) throw new IOException(Tr("Sync in progress."));
            await vault.Run("disconnect");
            vault.SetCredentials(null);
            session.Peer = null;
            session.Provider = null;
            awaitingReview = syncNeedsHelp = false;
            syncLabel = State.Text = Tr("Saved");
            lastSyncError = null;
            SyncWorked();
            ToolTipService.SetToolTip(State, null);
            prefs.Persist();
        }
    }

    private async Task ManagedConnect()
    {
        string file = OperatorFile ?? throw new IOException(Tr("Service not configured."));
        using var config = JsonDocument.Parse(await File.ReadAllBytesAsync(file));
        string endpoint = config.RootElement.GetProperty("endpoint").GetString()!;
        var settings = JsonNode.Parse(config.RootElement.GetProperty("oidc").GetRawText());
        if (!Uri.TryCreate(endpoint, UriKind.Absolute, out var url) || url.Scheme != "https")
            throw new IOException(Tr("Check the HTTPS URL."));
        var slot = new ComboBox { ItemsSource = new[] { "1","2","3" }, SelectedIndex = 0, Header = Tr("Vault number") };
        var key = new PasswordBox { Header = Tr("Recovery key (leave blank for a new vault)") };
        var qr = new CheckBox { Content = Tr("Sign in with a QR code"),
            Visibility = settings?["device_url"] == null ? Visibility.Collapsed : Visibility.Visible };
        if (!await Confirm(Official, Column(Label(Tr("{0}\n{1}\n\nAn existing vault requires its recovery key.", endpoint, vault.Root)),slot,key,qr), Tr("Sign in"))) return;
        string recovery = key.Password.Trim();
        if (recovery.Length == 0)
        {
            recovery = (await vault.Call<CloudKey>("officialKey")).Key;
            if (!await Confirm(Tr("Save recovery key"), Column(
                Label(Tr("For new vaults only. Losing this key and all your devices makes recovery impossible.")),
                Body(Tr("Recovery key"), recovery)), Tr("I saved the key"), final: true)) return;
        }
        Token? token;
        if (qr.IsChecked == true) token = await DeviceLogin(settings!);
        else
        {
            var auth = await vault.Call<Authorization>("oidcBegin", new() { ["settings"] = settings });
            string? callback = await BrowserLogin(Official, auth, settings!["redirect_uri"]!.GetValue<string>());
            if (callback == null) return;
            token = Token.Read(await vault.Call<JsonElement>("oidcComplete", new() { ["pending"] = auth.Pending, ["callback"] = callback }));
        }
        if (token == null || !await Account(endpoint, token.Access, false)) return;
        string number = slot.SelectedItem.ToString()!;
        var binding = await vault.Call<Pairing>("officialConnect", new() { ["endpoint"] = endpoint, ["token"] = token.Access, ["vault"] = number, ["key"] = recovery, ["review"] = true });
        vault.SetCredentials(JsonSerializer.Serialize(new Managed(binding.Credentials, endpoint,recovery,number,token.Refresh,token.Access), WireJson.Default.Managed));
        session.Peer = Tr("{0}  ·  Vault {1}", endpoint, number);
        session.Provider = Official;
        prefs.Persist();
    }
    private Task<Token?> DeviceLogin(JsonNode settings)
    {
        var owner = vault;
        var preparing = Column(Label(Tr("Loading QR code…")), new ProgressBar { IsIndeterminate = true });
        return WaitForLogin(Tr("Sign in with a QR code"), preparing, async (dialog, cancel) =>
        {
            var step = await owner.Call<JsonElement>("oidcDeviceBegin", new() { ["settings"] = settings }, cancel);
            cancel.ThrowIfCancellationRequested();
            using var stream = new MemoryStream(step.GetProperty("qr").GetBytesFromBase64());
            using var source = stream.AsRandomAccessStream();
            var bitmap = new Microsoft.UI.Xaml.Media.Imaging.BitmapImage();
            await bitmap.SetSourceAsync(source);
            cancel.ThrowIfCancellationRequested();
            var expires = DateTimeOffset.FromUnixTimeSeconds(step.GetProperty("expires").GetInt64()).ToLocalTime();
            dialog.Content = Column(new Image { Source = bitmap, Width = 248, Height = 248 },
                Label(Tr("Scan with another device. Check the URL and code before approving.")),
                Label(step.GetProperty("url").GetString()!),
                Label(Tr("{0}  ·  Expires at {1}", step.GetProperty("user_code").GetString(), expires.ToString("T"))));
            while (true)
            {
                await Task.Delay(TimeSpan.FromSeconds(step.GetProperty("interval").GetInt32()), cancel);
                step = await owner.Call<JsonElement>("oidcDevicePoll", new() { ["pending"] = step.GetProperty("pending").GetString() }, cancel);
                cancel.ThrowIfCancellationRequested();
                if (step.TryGetProperty("token", out _)) return Token.Read(step);
            }
        });
    }
    private static async Task RefreshManaged(Vault owner, string saved)
    {
        var data = JsonSerializer.Deserialize(saved, WireJson.Default.Managed)!;
        if (data.Refresh.Length == 0) throw new IOException(Tr("Reconnect to the sync service."));
        var token = Token.Read(await owner.Call<JsonElement>("oidcRefresh", new() { ["refresh"] = data.Refresh }));
        var binding = await owner.Call<Pairing>("officialConnect", new() { ["endpoint"] = data.Endpoint, ["token"] = token.Access, ["vault"] = data.Slot, ["key"] = data.Key });
        owner.SetCredentials(JsonSerializer.Serialize(data with { Credentials = binding.Credentials, Refresh = token.Refresh, Token = token.Access }, WireJson.Default.Managed));
    }
    private static async Task OpenStripe(string value)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var url) || url.Scheme != "https" ||
            url.Host is not ("checkout.stripe.com" or "billing.stripe.com") ||
            !await Windows.System.Launcher.LaunchUriAsync(url)) throw new IOException(Tr("Cannot open checkout."));
    }
    private async Task<bool> Account(string endpoint, string token, bool linked)
    {
        bool sales = false;
        if (OperatorFile is { } file)
        {
            using var config = JsonDocument.Parse(await File.ReadAllBytesAsync(file));
            sales = config.RootElement.GetProperty("endpoint").GetString() == endpoint &&
                config.RootElement.TryGetProperty("sales_enabled", out var enabled) && enabled.ValueKind == JsonValueKind.True;
        }
        var profile = await vault.Call<Profile>("officialAccount", new() { ["endpoint"] = endpoint, ["token"] = token });
        string manage = Tr("Manage subscription in Stripe"), restore = Tr("Restore Stripe purchase"), delete = Tr("Delete account");
        string month = Tr("Subscribe monthly"), year = Tr("Subscribe annually");
        string done = linked ? Tr("Close") : Tr("Connect this vault");
        List<string> actions = [done];
        if (profile.Source == "stripe") actions.Add(manage);
        if (!profile.Active)
        {
            if (sales) { actions.Add(month); actions.Add(year); }
            actions.Add(restore);
        }
        actions.Add(delete);
        var options = new ComboBox { ItemsSource = actions, SelectedIndex = 0, Header = Tr("Account") };
        string expiry = profile.Expires > 0 ? DateTimeOffset.FromUnixTimeMilliseconds(profile.Expires).ToLocalTime().ToString("d") : Tr("No subscription");
        string details = Tr("{0}  ·  {1}  ·  Expires {2}\nStorage  {3} / {4} bytes\n{5}",
            profile.Active ? Tr("Active") : Tr("No subscription"), profile.Source, expiry, profile.Used.ToString("N0"), profile.Capacity.ToString("N0"), profile.Account);
        if (!string.IsNullOrEmpty(profile.StorageNotice)) details += "\n" + profile.StorageNotice;
        if (profile.ReadUntil is long until && until > 0) details += Tr("\nExport by {0}", (DateTimeOffset.FromUnixTimeMilliseconds(until).ToLocalTime()).ToString("d"));
        if (!await Confirm(Official, Column(Label(details),options), Tr("Next"))) return false;
        switch ((string)options.SelectedItem)
        {
            case var optionManage when optionManage == manage:
                await OpenStripe((await vault.Call<PaymentUrl>("officialManage", new() { ["endpoint"] = endpoint, ["token"] = token })).Url);
                return false;
            case var optionDelete when optionDelete == delete:
                if (!await Confirm(Tr("Delete account"), Label(Tr("All vaults in Sanukite Sync will be permanently deleted. Local copies remain. Cancel store subscriptions separately.")), Tr("Request deletion"), final: true)) return false;
                await vault.Run("officialDelete", new() { ["endpoint"] = endpoint, ["token"] = token, ["account"] = profile.Account });
                if (linked)
                {
                    syncTimer.Stop();
                    await vault.Run("disconnect");
                    vault.SetCredentials(null);
                    session.Peer = session.Provider = null;
                    awaitingReview = false;
                    prefs.Persist();
                    State.Text = syncLabel = Tr("Saved");
                }
                Message(Tr("Deletion requested."));
                return false;
            case var selection when selection == month || selection == year || selection == restore:
                string option = (string)options.SelectedItem;
                var reference = new PasswordBox { Header = Tr("Stripe payment reference") };
                if (option != restore)
                {
                    if (!sales || !await Confirm(option, Label(Tr("Check pricing, renewal and cancellation terms in your browser.")), Tr("Open checkout"))) return false;
                    var checkout = await vault.Call<PaymentUrl>("officialCheckout", new() { ["endpoint"] = endpoint, ["token"] = token, ["period"] = option == month ? "month" : "year" });
                    reference.Password = checkout.Reference ?? "";
                    await OpenStripe(checkout.Url);
                }
                if (!await Confirm(Tr("Verify purchase"), reference, Tr("Verify"))) return false;
                profile = await vault.Call<Profile>("officialSubscription", new() { ["endpoint"] = endpoint, ["token"] = token, ["source"] = "stripe", ["reference"] = reference.Password.Trim() });
                if (!profile.Active) { Message(Tr("No active subscription found.")); return false; }
                break;
        }
        return !linked;
    }

    private async Task<string?> BrowserLogin(string name, Authorization auth, string redirectUri, bool github = false)
    {
        if (!Uri.TryCreate(auth.Url, UriKind.Absolute, out var url) || url.Scheme != "https" || url.UserInfo != "")
            throw new IOException(Tr("Check the sign-in URL."));
        using var callback = github ? null : new BrowserRedirect(redirectUri, url);
        if (!await Windows.System.Launcher.LaunchUriAsync(url))
            throw new IOException(Tr("Cannot open browser."));
        if (github)
        {
            var code = new TextBox { Text = auth.UserCode, IsReadOnly = true, Header = Tr("Device code") };
            return await Confirm(name, Column(Label(Tr("Enter this code on GitHub and approve access.")), code), Tr("Approved"))
                ? "" : null;
        }
        if (!callback!.Automatic)
        {
            var manual = new PasswordBox { Header = Tr("Redirect URL after sign-in") };
            var hint = Label(Tr("Paste the entire URL. Do not share it."));
            return await Confirm(name, Column(hint, manual), Tr("Connect")) ? callback.ValidateManual(manual.Password.Trim()) : null;
        }

        var progress = new ProgressBar { IsIndeterminate = true };
        var message = Label(Tr("Waiting for sign-in in your browser (3 minutes)…"));
        return await WaitForLogin(name, Column(message, progress), (_, cancel) => callback.ReceiveAsync(cancel), TimeSpan.FromMinutes(3));
    }

    private async Task<T?> WaitForLogin<T>(string title, UIElement content,
        Func<ContentDialog, CancellationToken, Task<T>> login, TimeSpan? timeout = null) where T : class
    {
        var owner = vault;
        var opened = new TaskCompletionSource<ContentDialog>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var deadline = new CancellationTokenSource();
        if (timeout.HasValue) deadline.CancelAfter(timeout.Value);
        bool cancelled = false, finished = false;
        var closing = Ask(title, content, "", init: dialog =>
        {
            dialog.Opened += (_, _) => opened.TrySetResult(dialog);
            dialog.Closing += (_, _) =>
            {
                if (finished) return;
                cancelled = true;
                deadline.Cancel();
            };
        });
        if (await Task.WhenAny(closing, opened.Task) == closing) { await closing; return null; }
        var waiting = await opened.Task;
        try
        {
            // An in-flight native network request can outlive the dialog. Ignore late results.
            var result = await login(waiting, deadline.Token).WaitAsync(deadline.Token);
            return cancelled || closed || owner != vault ? null : result;
        }
        catch (OperationCanceledException) when (cancelled) { return null; }
        catch (OperationCanceledException) { throw new IOException(Tr("Sign-in timed out. Try again.")); }
        finally
        {
            finished = true;
            if (!cancelled) waiting.Hide();
            await closing;
        }
    }

    private async Task ConnectProvider(string name, string provider)
    {
        var owner = vault;
        var preset = await owner.Call<JsonElement>("providerPreset", new() { ["provider"] = provider });
        if (owner != vault || closing || closed || syncing || navigating) return;
        bool registered = preset.ValueKind == JsonValueKind.Object;
        var clientId = new TextBox { Header = Tr("Client ID") };
        var redirect = new TextBox { Header = Tr("Redirect URI"), Text = "http://127.0.0.1:47838/callback" };
        var destination = new TextBox { Header = provider switch
        {
            "github" => Tr("Private repository (owner/name)"),
            "dropbox" or "onedrive" => Tr("Sync folder name"),
            _ => Tr("Sync folder ID")
        }};
        var broker = new TextBox { Header = Tr("Token endpoint (HTTPS, if required)") };
        if (registered)
        {
            clientId.Text = preset.GetProperty("client_id").GetString()!;
            redirect.Text = preset.GetProperty("redirect_uri").GetString()!;
            broker.Text = preset.GetProperty("broker").GetString()!;
        }
        if (provider is "onedrive" or "dropbox") destination.Text = owner.Name;
        var create = new CheckBox { Content = Tr("Create sync folder"), Visibility = Visible(provider is "onedrive" or "dropbox") };
        if (provider == "github") redirect.Visibility = Visibility.Collapsed;
        if (provider is not ("box" or "google")) broker.Visibility = Visibility.Collapsed;
        var notice = Label(owner.Root + Tr("\nNotes and attachments will sync. ") +
            (provider == "github" ? Tr("Git keeps a history of changes and deletions.") : Tr("Service administrators may be able to read them.")));
        var details = Column(clientId, redirect);
        UIElement registration = registered
            ? new Expander { Header = Tr("App registration"), Content = details, HorizontalAlignment = HorizontalAlignment.Stretch }
            : details;
        var form = Column(notice, destination, create, broker, registration);
        if (!await Confirm(name, new ScrollViewer { MaxHeight = 430, Content = form }, Tr("Sign in with browser"))) return;
        if (owner != vault || closing || closed || syncing || navigating) return;
        var settings = new JsonObject
        {
            ["provider"] = provider, ["client_id"] = clientId.Text.Trim(),
            ["redirect_uri"] = redirect.Text.Trim(), ["root"] = destination.Text.Trim()
        };
        if (broker.Text.Trim() != "") settings["broker"] = broker.Text.Trim();
        syncing = true;
        try
        {
            var auth = await owner.Call<Authorization>("oauthBegin", new() { ["settings"] = settings });
            var callback = await BrowserLogin(name, auth, redirect.Text.Trim(), provider == "github");
            if (callback == null) return;
            var result = await owner.Call<Pairing>("oauthComplete", new() { ["pending"] = auth.Pending, ["callback"] = callback, ["create"] = create.IsChecked == true, ["review"] = true });
            owner.SetCredentials(result.Credentials);
            session.Peer = destination.Text.Trim();
            session.Provider = name;
            prefs.Persist();
        }
        finally { syncing = false; }
        await ReviewConnection();
    }

    private Vault? listening;
    private async Task WatchChanges(Vault owner, string credentials)
    {
        if (listening == owner) return;
        listening = owner;
        bool notified = false;
        try
        {
            await owner.Run("watch", new() { ["credentials"] = credentials });
            notified = true;
        }
        catch (Exception) { /* HTTPS refresh remains available when WebSockets are blocked. */ }
        finally
        {
            if (listening == owner) listening = null;
            if (!closed && owner == vault && session.Provider == null && session.Peer != null &&
                (notified || !syncTimer.IsEnabled)) ScheduleSync(notified ? 50 : 15000);
        }
    }

    internal sealed record HistorySize(long Count, long Bytes, long Through);
    private async Task CleanUpCloudHistory(Vault owner)
    {
        if (owner != vault || closed || syncing || session.Provider != Official) return;
        var credentials = SyncKey();
        bool Valid() => owner == vault && !closed && !closing && !syncing && session.Provider == Official && credentials == SyncKey();
        var plan = await owner.Call<HistorySize>("officialHistoryPreview", new() { ["credentials"] = credentials });
        if (!Valid()) return;
        if (plan.Count == 0) { Message(Tr("No older versions")); return; }
        if (!await Confirm(Tr("Delete old versions?"), Label(Tr(
            "Delete the older versions ({0}, {1} bytes) from “{2}” in Sanukite Sync? Current files and local history will be kept. This cannot be undone.",
            plan.Count.ToString("N0"), plan.Bytes.ToString("N0"), owner.Name)), Tr("Delete"), final: true) || !Valid()) return;
        var result = await owner.Call<HistorySize>("officialHistoryCleanup", new()
        {
            ["credentials"] = credentials, ["count"] = plan.Count, ["bytes"] = plan.Bytes, ["through"] = plan.Through
        });
        if (owner == vault) Message(Tr("Deleted older versions: {0}", result.Count.ToString("N0")), InfoBarSeverity.Success);
    }

    private string SavedCredentials() => vault.GetCredentials() ?? throw new IOException(Tr("Check your credentials."));
    private string SyncKey() => session.Provider == Official
        ? JsonSerializer.Deserialize(SavedCredentials(), WireJson.Default.Managed)!.Credentials : SavedCredentials();

    private async Task<T> WithCredentials<T>(string operation)
    {
        var key = SyncKey();
        Task<T> Request() => vault.Call<T>(operation, new() { ["credentials"] = key });
        try { return await Request(); }
        catch (UnauthorizedAccessException) when (session.Provider != null)
        {
            if (session.Provider == Official) await RefreshManaged(vault, SavedCredentials());
            else vault.SetCredentials((await vault.Call<UpdatedKey>("refresh", new() { ["credentials"] = key })).Credentials);
            key = SyncKey();
            return await Request();
        }
    }

    // The words, a sign and the name of the button all tell the state. The colour only repeats it.
    private void ShowState()
    {
        string text = State.Text;
        bool trouble = blockedReason != null || waitingExternal != null || text == Tr("Cannot save") || text == ReviewLabel ||
            syncNeedsHelp && text == syncLabel;
        StateIcon.Glyph = trouble ? "\uE7BA" : text == Tr("Editing") ? "\uE70F" :
            text == Tr("Saved") || text == Tr("Synced") || text == Tr("Draft saved") ? "\uE73E" : "\uE72C";
        StateIcon.Foreground = Themed(trouble ? "WarningBrush" : "JadeBrush");
        AutomationProperties.SetName(SyncButton, text == "" ? Tr("Sync") : Tr("Sync: {0}", text));
    }

    private async Task Synchronize()
    {
        if (syncing) { syncAgain = true; return; }
        if (awaitingReview || session.Peer == null || session.OsFolder || closed || closing) return;
        if (composing || navigating || dialogOpen || dirty) { ScheduleSync(1500); return; }
        syncing = true;
        syncAgain = false;
        State.Text = Tr("Syncing…");
        try
        {
            var result = await WithCredentials<SyncResult>("sync");
            lastSyncError = null;
            SyncWorked();
            if (result.Review)
            {
                awaitingReview = true;
                syncLabel = ReviewLabel;
                return;
            }
            if (session.Provider == null && !closed) Guard(() => WatchChanges(vault, SyncKey()));
            if (result.Conflicts == 0) KeepMerges([]);
            syncLabel = result.Conflicts > 0 ? Tr("Conflicts: {0}", result.Conflicts) :
                result.Drafts > 0 ? Tr("Drafts: {0}", result.Drafts) :
                result.Pending > 0 ? Tr("Waiting to send: {0}", result.Pending) :
                result.Held > 0 ? Tr("Needs attention") : Tr("Synced");
            syncNeedsHelp = result.Conflicts > 0 || result.Drafts > 0 || result.Held > 0;
            if (result.Received > 0) { rescan = true; ScheduleCheck(); }
        }
        catch (Exception ex)
        {
            lastSyncError = ex.Message;
            retryHelps = ex is TemporaryException;
            syncNeedsHelp = !retryHelps;
            syncLabel = retryHelps ? Tr("Waiting to send") : ex is UnauthorizedAccessException ? Tr("Sign in again") : Tr("Needs attention");
            SyncFailed(ex);
        }
        finally
        {
            syncing = false;
            if (!closed && !dirty) State.Text = syncLabel;
            ToolTipService.SetToolTip(State, lastSyncError);
            bool failed = lastSyncError != null;
            if (!syncTimer.IsEnabled || syncAgain && !failed) ScheduleSync(NextSync(failed, syncAgain));
        }
    }
    // After a failure the connection gets some time, whatever waits.
    private static int NextSync(bool failed, bool again) => failed ? 30_000 : again ? 800 : 90_000;

    /// <summary>The marks say which side a line is from, and the colours repeat it.</summary>
    private StackPanel DifferenceRows(Comparison compare)
    {
        var lines = new StackPanel();
        foreach (var row in compare.Rows)
        {
            var text = new TextBlock
            {
                Text = row.Kind switch { "local" => "− ", "remote" => "+ ", "gap" => "⋯ ", _ => "   " } + LongLines.Brief(row.Text),
                TextWrapping = TextWrapping.Wrap, Padding = new Thickness(6, 1, 6, 1),
                Opacity = row.Kind == "gap" ? .7 : 1
            };
            lines.Children.Add(new Border
            {
                Child = text,
                Background = row.Kind switch
                {
                    "local" => Themed("RemovedLineBrush"),
                    "remote" => Themed("AddedLineBrush"),
                    _ => null
                }
            });
        }
        return lines;
    }
    private UIElement Differences(Comparison compare)
    {
        var view = LineView(DifferenceRows(compare));
        view.MaxHeight = 260;
        return compare.Rows.Length == 0 ? view : Column(Label(compare.Legend ?? ""), view);
    }
    // The lines take no focus of their own, so the area around them scrolls with the keys.
    private static ScrollViewer LineView(UIElement lines)
    {
        var view = new ScrollViewer { Content = lines, IsTabStop = true };
        AutomationProperties.SetName(view, Tr("Differences"));
        return view;
    }
    // What a proposal or an earlier version changes, with the number of lines above.
    private StackPanel ChangedLines(Comparison compare)
    {
        var lines = DifferenceRows(compare);
        lines.Children.Insert(0, Subheading(compare.Summary));
        return lines;
    }

    private async Task KeepAllConflicts(string title, Conflict[] entries)
    {
        if (!await Confirm(title, Label(Tr("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one.")), Tr("Keep both"))) return;
        var result = await vault.Call<KeptAll>("keepAllConflicts");
        if (current is { } shown && entries.Any(c => c.Path == shown.Path)) LoadNote(await vault.Read(shown.Path), Here);
        Guard(Refresh);
        ScheduleSync();
        if (result.Note != null) Message(result.Note);
    }

    // What was merged by hand stays until its note has no conflict any more. A newer version of the note
    // makes a new conflict of it, so the text goes by the path. It went by the conflict before.
    private void KeepMerges(Conflict[] entries)
    {
        foreach (var entry in entries)
            if (session.Merges.Remove(entry.Id, out var text)) session.Merges.TryAdd(entry.Path, text);
        foreach (string solved in session.Merges.Keys.Except(entries.Select(c => c.Path)).ToArray()) session.Merges.Remove(solved);
    }

    private async Task ResolveConflicts()
    {
        var entries = await vault.Call<Conflict[]>("conflicts");
        KeepMerges(entries);
        var all = Tr("Keep both for all ({0})", entries.Length);
        var paths = entries.Select(r => r.Path);
        var path = await Pick(Tr("Resolve conflicts"), (entries.Length > 1 ? paths.Append(all) : paths).ToArray(),
            choice => choice == all ? (all, "") : NoteRow(choice));
        if (path == null) return;
        if (path == all) { await KeepAllConflicts(all, entries); return; }
        var item = entries.First(c => c.Path == path);
        var left = Body(Tr("This device"), item.Local ?? Tr("(deleted)"));
        var right = Body(Tr("Sync destination"), item.Remote ?? Tr("(deleted)"));
        var labels = item.Choices.Select(value => value switch
        {
            "both" => Tr("Keep both"), "local" => Tr("Use this device's"), "remote" => Tr("Use the synced one"), _ => Tr("Merge by hand")
        }).ToArray();
        string first = item.Local ?? item.Remote ?? "";
        var kept = session.Merges.GetValueOrDefault(path);
        var choices = new ComboBox { ItemsSource = labels, SelectedIndex = kept == null ? 0 : Math.Max(0, Array.IndexOf(item.Choices, "manual")), Header = Tr("Keep") };
        var content = item.Compare is { } compare
            ? Column(Subheading(compare.Summary), Differences(compare),
                new Expander { Header = Tr("Full text"), Content = Column(left, right), HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch }, choices)
            : Column(left, right, choices);
        if (!await Confirm(NoteTitle(path), content, Tr("Next"))) return;
        string choice = item.Choices[choices.SelectedIndex];
        var manual = Body(Tr("Merged text"), kept ?? first, true);
        if (choice == "manual")
        {
            bool done = await Confirm(Tr("Merge by hand"), Column(right = Body(Tr("Sync destination"), item.Remote ?? Tr("(deleted)")), manual), Tr("Save"));
            // Escape and a failed answer throw nothing away. The next look at the conflict shows it again.
            string merged = manual.Text.ReplaceLineEndings("\n");
            if (kept != null || merged != first.ReplaceLineEndings("\n"))
            {
                session.Merges[path] = merged;
                if (!IsSmoke) prefs.Persist();
            }
            if (!done) return;
        }
        if (choice is "local" or "remote" && !await Confirm(Tr("Use this version?"), Label(Tr("This replaces the other version.")), Tr("Use this version"))) return;
        try { await vault.Run("resolveConflict", new() { ["id"] = item.Id, ["choice"] = choice, ["text"] = manual.Text.ReplaceLineEndings("\n") }); }
        catch (IOException error)
        {
            // A sync can have brought another version meanwhile. The button reads the list again.
            Message(error.Message, InfoBarSeverity.Error, choice == "manual" ? Tr("Merge by hand") : Tr("Resolve conflicts"), () => Navigate(ResolveConflicts));
            return;
        }
        if (session.Merges.Remove(path) && !IsSmoke) prefs.Persist();
        if (current?.Path == path)
        {
            if ((choice == "local" && item.Local == null) || (choice == "remote" && item.Remote == null))
            {
                var beside = await Neighbour(path);
                session.Tabs.Remove(path);
                LoadNote(beside);
            }
            else LoadNote(await vault.Read(path), Here);
        }
        Guard(Refresh);
        ScheduleSync();
    }
}
