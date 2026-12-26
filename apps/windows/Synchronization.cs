using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private const string Official = "Sanukite Sync";
    internal sealed record Managed(string Credentials, string Endpoint, string Key, string Slot, string Refresh, string Token);
    internal sealed record Profile(string Account, long Expires, bool Active, long Used, string? Source, long Capacity, long? ReadUntil);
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
    private const string ReviewLabel = "要確認 · 同期を開始";
    private bool syncing, awaitingReview;
    private string? lastSyncError;
    private static readonly Dictionary<string,string> Providers = new()
    {
        ["Dropbox"] = "dropbox", ["GitHub"] = "github", ["OneDrive"] = "onedrive",
        ["Google Drive"] = "google", ["Box"] = "box"
    };

    private void ConfigureSync() => syncTimer.Tick += (_, _) => { syncTimer.Stop(); Guard(Synchronize); };
    private void ScheduleSync(int delay = 800)
    {
        if (ready && !closed && !IsSmoke && !awaitingReview && session.Peer != null) Schedule(syncTimer, delay);
    }
    private void SyncClick(object sender, RoutedEventArgs e) => Guard(SyncPanel);

    private async Task SyncPanel()
    {
        if (vault.IsOfflineFolder)
        {
            Message("オフラインメモは端末内にだけ保存します。同期するには通常の Vault を開いてください。");
            return;
        }
        if (blockedReason != null || waitingExternal != null) { await Drafts(); return; }
        if (syncing) { Message("同期中です。編集は続けられます。"); return; }
        if (session.Peer == null)
        {
            string[] choices = ["この端末のみ", "OS 同期フォルダー（iCloud Drive など）", "Sanukite Server に接続", ..Providers.Keys];
            if (OperatorFile != null) choices = [..choices, Official];
            var selected = await Pick("同期先を選択", choices);
            if (selected == null) return;
            if (selected == choices[1])
            {
                if (await Confirm("OS 同期フォルダー", Label("端末に取得済みのフォルダーを開きます。フォルダー内のファイルや設定を同期するのは OS または提供元です。"), "選択") &&
                    await PickFolder() is { } path)
                {
                    await Navigate(() => Switch(path));
                    if (session.Peer != null) throw new IOException("別の同期先に接続中です。");
                    session.OsFolder = true;
                    prefs.Persist();
                }
            }
            else if (selected == Official)
            {
                if (session.OsFolder) throw new IOException("OS の同期を解除してから接続してください。");
                syncing = true;
                try { await ManagedConnect(); }
                finally { syncing = false; }
                if (session.Peer != null) await ReviewConnection();
            }
            else if (Providers.TryGetValue(selected, out var provider))
            {
                if (session.OsFolder) throw new IOException("OS の同期を解除し、先に「この端末のみ」を選んでください。");
                await ConnectProvider(selected, provider);
            }
            else if (selected == choices[2])
            {
                if (session.OsFolder) throw new IOException("OS の同期を解除し、先に「この端末のみ」を選んでください。");
                var invite = new PasswordBox { Header = "招待文字列", PlaceholderText = "Server の招待を貼り付けてください" };
                var destination = Label("招待を貼り付けると接続先を表示します。");
                var pin = new PasswordBox { Header = "PIN（設定された招待のみ）", MaxLength = 12, IsEnabled = false };
                var warning = Label(vault.Root + "\n\nこの Vault の Markdown と添付を送受信します。サーバー管理者は内容を読めます。誤削除も他端末へ伝わります。");
                var owner = vault;
                // A code that the camera reads goes into the field like a pasted invitation.
                var scanner = new InviteScanner(DispatcherQueue, code => invite.Password = code);
                var choice = await Ask("Sanukite Server", Column(warning, invite, scanner.Area, destination, pin), "接続", init: dialog =>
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
                        destination.Text = code == "" ? "招待を貼り付けると接続先を表示します。" : "接続先を確認中…";
                        if (code == "") return;
                        try
                        {
                            var origin = await owner.InviteOrigin(code);
                            if (check != revision) return;
                            destination.Text = $"接続先  {origin}";
                            dialog.IsPrimaryButtonEnabled = pin.IsEnabled = true;
                        }
                        catch (Exception) { if (check == revision) destination.Text = "招待文字列を確認してください。"; }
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
                Message("アプリからの送受信は停止中です。OS の設定は変更していません。");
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
            var menu = await Pick(Official, ["保存状態と同期", "契約・容量・アカウント"]);
            if (menu == null) return;
            if (menu == "契約・容量・アカウント")
            {
                var data = JsonSerializer.Deserialize(managed, WireJson.Default.Managed)!;
                await Account(data.Endpoint, data.Token, true);
                return;
            }
        }
        var decision = await Ask("保存と同期", QueueView(status), status.Review ? "内容を確認" : "今すぐ同期",
            status.Conflicts > 0 ? "競合を確認" : "接続を解除", "閉じる");
        if (decision == ContentDialogResult.Primary)
        {
            if (status.Review) { await ReviewConnection(); return; }
            if (lastSyncError != null && session.Provider != null && vault.GetCredentials() is { } credentials &&
                await Confirm("認証の更新", Label("保存された認証情報を更新して再試行しますか？"), "更新"))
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
        if (status.Conflicts > 0) await Navigate(ResolveConflicts);
        else if (await Confirm("接続を解除", Label(DisconnectNotice(status)), "解除"))
        {
            syncTimer.Stop();
            if (syncing) throw new IOException("同期中です。終了後にもう一度お試しください。");
            await vault.Run("disconnect");
            vault.SetCredentials(null);
            session.Peer = null;
            session.Provider = null;
            awaitingReview = false;
            syncLabel = State.Text = "端末に保存済み";
            lastSyncError = null;
            prefs.Persist();
        }
    }

    private async Task ManagedConnect()
    {
        string file = OperatorFile ?? throw new IOException("運営者設定がありません。");
        using var config = JsonDocument.Parse(await File.ReadAllBytesAsync(file));
        string endpoint = config.RootElement.GetProperty("endpoint").GetString()!;
        var settings = JsonNode.Parse(config.RootElement.GetProperty("oidc").GetRawText());
        if (!Uri.TryCreate(endpoint, UriKind.Absolute, out var url) || url.Scheme != "https")
            throw new IOException("同期先の HTTPS URL を確認してください。");
        var slot = new ComboBox { ItemsSource = new[] { "1","2","3" }, SelectedIndex = 0, Header = "同期する Vault 番号" };
        var key = new PasswordBox { Header = "既存の復旧キー（初回のみ空欄）" };
        var qr = new CheckBox { Content = "別の端末で QR ログイン",
            Visibility = settings?["device_url"] == null ? Visibility.Collapsed : Visibility.Visible };
        if (!await Confirm(Official, Column(Label($"{endpoint}\n{vault.Root}\n\n契約済みアカウントを接続します。新しい端末では既存の復旧キーが必要です。"),slot,key,qr), "認証に進む")) return;
        string recovery = key.Password.Trim();
        if (recovery.Length == 0)
        {
            recovery = (await vault.Call<CloudKey>("officialKey")).Key;
            if (!await Confirm("新しい復旧キーを保存", Column(
                Label("既存の Vault には使用できません。すべての端末と復旧キーを失うと運営者でも復旧できません。"),
                Body("復旧キー", recovery)), "安全に保管しました")) return;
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
        session.Peer = $"{endpoint}  ·  Vault {number}";
        session.Provider = Official;
        prefs.Persist();
    }
    private Task<Token?> DeviceLogin(JsonNode settings)
    {
        var owner = vault;
        var preparing = Column(Label("ログイン用の QR を取得しています…"), new ProgressBar { IsIndeterminate = true });
        return WaitForLogin("QR ログイン", preparing, async (dialog, cancel) =>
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
                Label("別の端末で読み取り、URL とコードを確認して承認してください。"),
                Label(step.GetProperty("url").GetString()!),
                Label($"{step.GetProperty("user_code").GetString()}　有効期限 {expires:HH:mm:ss}"));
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
        if (data.Refresh.Length == 0) throw new IOException("同期先の再接続が必要です。");
        var token = Token.Read(await owner.Call<JsonElement>("oidcRefresh", new() { ["refresh"] = data.Refresh }));
        var binding = await owner.Call<Pairing>("officialConnect", new() { ["endpoint"] = data.Endpoint, ["token"] = token.Access, ["vault"] = data.Slot, ["key"] = data.Key });
        owner.SetCredentials(JsonSerializer.Serialize(data with { Credentials = binding.Credentials, Refresh = token.Refresh, Token = token.Access }, WireJson.Default.Managed));
    }
    private static async Task OpenStripe(string value)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var url) || url.Scheme != "https" ||
            url.Host is not ("checkout.stripe.com" or "billing.stripe.com") ||
            !await Windows.System.Launcher.LaunchUriAsync(url)) throw new IOException("決済画面を開けません。");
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
        const string manage = "Stripe で契約を管理", restore = "Stripe の購入を復元", delete = "アカウントを削除";
        const string month = "月払いで申し込む", year = "年払いで申し込む";
        string done = linked ? "閉じる" : "この Vault を接続";
        List<string> actions = [done];
        if (profile.Source == "stripe") actions.Add(manage);
        if (!profile.Active)
        {
            if (sales) { actions.Add(month); actions.Add(year); }
            actions.Add(restore);
        }
        actions.Add(delete);
        var options = new ComboBox { ItemsSource = actions, SelectedIndex = 0, Header = "アカウントの操作" };
        string expiry = profile.Expires > 0 ? DateTimeOffset.FromUnixTimeMilliseconds(profile.Expires).ToLocalTime().ToString("d") : "未契約";
        string details = $"{(profile.Active ? "契約中" : "契約なし")}  ·  {profile.Source}  ·  期限 {expiry}\n使用量  {profile.Used:N0} / {profile.Capacity:N0} バイト\n{profile.Account}";
        if (profile.ReadUntil is long until && until > 0) details += $"\n書き出し期限  {DateTimeOffset.FromUnixTimeMilliseconds(until).ToLocalTime():d}";
        if (!await Confirm(Official, Column(Label(details),options), "次へ")) return false;
        switch ((string)options.SelectedItem)
        {
            case manage:
                await OpenStripe((await vault.Call<PaymentUrl>("officialManage", new() { ["endpoint"] = endpoint, ["token"] = token })).Url);
                return false;
            case delete:
                if (!await Confirm("アカウントを削除", Label("公式同期のすべての Vault が削除対象になります。端末のコピーは残ります。ストアの定期購入は購入元でも解約してください。削除後は元に戻せません。"), "削除を申請")) return false;
                await vault.Run("officialDelete", new() { ["endpoint"] = endpoint, ["token"] = token, ["account"] = profile.Account });
                if (linked)
                {
                    syncTimer.Stop();
                    await vault.Run("disconnect");
                    vault.SetCredentials(null);
                    session.Peer = session.Provider = null;
                    awaitingReview = false;
                    prefs.Persist();
                    State.Text = syncLabel = "端末に保存済み";
                }
                Message("削除を申請しました。");
                return false;
            case month: case year: case restore:
                string option = (string)options.SelectedItem;
                var reference = new PasswordBox { Header = "Stripe の購入参照番号" };
                if (option != restore)
                {
                    if (!sales || !await Confirm(option, Label("ブラウザーで金額、更新周期、解約条件を確認してください。お支払い後にこの画面に戻ってください。"), "決済画面を開く")) return false;
                    var checkout = await vault.Call<PaymentUrl>("officialCheckout", new() { ["endpoint"] = endpoint, ["token"] = token, ["period"] = option == month ? "month" : "year" });
                    reference.Password = checkout.Reference ?? "";
                    await OpenStripe(checkout.Url);
                }
                if (!await Confirm("購入を確認", reference, "照合")) return false;
                profile = await vault.Call<Profile>("officialSubscription", new() { ["endpoint"] = endpoint, ["token"] = token, ["source"] = "stripe", ["reference"] = reference.Password.Trim() });
                if (!profile.Active) { Message("有効な契約を確認できませんでした。"); return false; }
                break;
        }
        return !linked;
    }

    private async Task<string?> BrowserLogin(string name, Authorization auth, string redirectUri, bool github = false)
    {
        if (!Uri.TryCreate(auth.Url, UriKind.Absolute, out var url) || url.Scheme != "https" || url.UserInfo != "")
            throw new IOException("認証 URL を確認してください。");
        using var callback = github ? null : new BrowserRedirect(redirectUri, url);
        if (!await Windows.System.Launcher.LaunchUriAsync(url))
            throw new IOException("ブラウザーを起動できません。");
        if (github)
        {
            var code = new TextBox { Text = auth.UserCode, IsReadOnly = true, Header = "デバイスコード" };
            return await Confirm(name, Column(Label("次のコードを GitHub に入力し、許可してから続けてください。"), code), "承認しました")
                ? "" : null;
        }
        if (!callback!.Automatic)
        {
            var manual = new PasswordBox { Header = "ブラウザー認証後の転送先 URL 全体" };
            var hint = Label("この転送先は自動受信に対応していません。認証後の URL を貼り付けてください。第三者と共有しないでください。");
            return await Confirm(name, Column(hint, manual), "接続") ? callback.ValidateManual(manual.Password.Trim()) : null;
        }

        var progress = new ProgressBar { IsIndeterminate = true };
        var message = Label("ブラウザーで認証を完了してください。応答を受け取ると自動で続行します。3 分で待機を終了します。");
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
        catch (OperationCanceledException) { throw new IOException("認証の待機時間を過ぎました。もう一度お試しください。"); }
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
        var clientId = new TextBox { Header = "アプリのクライアント ID" };
        var redirect = new TextBox { Header = "登録済みのリダイレクト URI", Text = "http://127.0.0.1:47838/callback" };
        var destination = new TextBox { Header = provider switch
        {
            "github" => "非公開リポジトリ（所有者/名前）",
            "dropbox" or "onedrive" => "アプリ内の同期フォルダー名",
            _ => "同期フォルダー ID"
        }};
        var broker = new TextBox { Header = "トークン交換先の HTTPS オリジン（必要な場合）" };
        if (registered)
        {
            clientId.Text = preset.GetProperty("client_id").GetString()!;
            redirect.Text = preset.GetProperty("redirect_uri").GetString()!;
            broker.Text = preset.GetProperty("broker").GetString()!;
        }
        if (provider is "onedrive" or "dropbox") destination.Text = owner.Name;
        var create = new CheckBox { Content = "同期フォルダーを新規作成する", Visibility = Visible(provider is "onedrive" or "dropbox") };
        if (provider == "github") redirect.Visibility = Visibility.Collapsed;
        if (provider is not ("box" or "google")) broker.Visibility = Visibility.Collapsed;
        var notice = Label((registered ? "" : "試験機能です。登録済みのアプリ情報が必要です。\n") +
            owner.Root + "\n本文と添付を送受信します。" +
            (provider == "github" ? "変更や削除の履歴は Git に残ります。" : "接続先の管理者が内容を読める場合があります。"));
        var details = Column(clientId, redirect);
        UIElement registration = registered
            ? new Expander { Header = "アプリの登録情報を確認・変更", Content = details, HorizontalAlignment = HorizontalAlignment.Stretch }
            : details;
        var form = Column(notice, destination, create, broker, registration);
        if (!await Confirm(name, new ScrollViewer { MaxHeight = 430, Content = form }, "ブラウザーで認証")) return;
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

    private string SavedCredentials() => vault.GetCredentials() ?? throw new IOException("このユーザーの認証情報を確認してください。");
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

    private async Task Synchronize()
    {
        if (syncing || awaitingReview || session.Peer == null || closed || closing) return;
        if (composing || navigating || dialogOpen || dirty) { ScheduleSync(1500); return; }
        syncing = true;
        State.Text = "同期中";
        try
        {
            var result = await WithCredentials<SyncResult>("sync");
            lastSyncError = null;
            if (result.Review)
            {
                awaitingReview = true;
                syncLabel = ReviewLabel;
                return;
            }
            if (session.Provider == null && !closed) Guard(() => WatchChanges(vault, SyncKey()));
            syncLabel = result.Conflicts > 0 ? $"要確認   {result.Conflicts}" :
                result.Drafts > 0 ? $"下書きを確認   {result.Drafts}" :
                result.Pending > 0 ? $"送信待ち   {result.Pending}" : "同期済み";
            if (result.Received > 0) { rescan = true; ScheduleCheck(); }
        }
        catch (Exception ex)
        {
            lastSyncError = ex.Message;
            syncLabel = "送信待ち · 再試行";
        }
        finally
        {
            syncing = false;
            if (!closed && !dirty) State.Text = syncLabel;
            if (!syncTimer.IsEnabled) ScheduleSync(lastSyncError == null ? 90000 : 30000);
        }
    }

    private async Task ResolveConflicts()
    {
        var entries = await vault.Call<Conflict[]>("conflicts");
        var path = await Pick("競合を確認", entries.Select(r => r.Path).ToArray());
        if (path == null) return;
        var item = entries.First(c => c.Path == path);
        var left = Body("この端末", item.Local ?? "（削除）");
        var right = Body("同期先", item.Remote ?? "（削除）");
        var labels = item.Choices.Select(value => value switch
        {
            "both" => "両方を保持", "local" => "この端末の版", "remote" => "同期先の版", _ => "手動で統合"
        }).ToArray();
        var choices = new ComboBox { ItemsSource = labels, SelectedIndex = 0, Header = "残す版" };
        if (!await Confirm(path, Column(left, right, choices), "次へ")) return;
        string choice = item.Choices[choices.SelectedIndex];
        var manual = Body("統合した内容", item.Local ?? item.Remote ?? "", true);
        if (choice == "manual" && !await Confirm("手動で統合", Column(right = Body("同期先", item.Remote ?? "（削除）"), manual), "保存")) return;
        if (choice is "local" or "remote" && !await Confirm("選択した版を採用", Label("もう一方の内容を置き換えます。"), "採用")) return;
        await vault.Run("resolveConflict", new() { ["id"] = item.Id, ["choice"] = choice, ["text"] = manual.Text.ReplaceLineEndings("\n") });
        if (current?.Path == path)
        {
            if ((choice == "local" && item.Local == null) || (choice == "remote" && item.Remote == null))
            {
                session.Tabs.Remove(path);
                LoadNote(Blank());
            }
            else LoadNote(await vault.Read(path), Here);
        }
        Guard(Refresh);
        ScheduleSync();
    }
}
