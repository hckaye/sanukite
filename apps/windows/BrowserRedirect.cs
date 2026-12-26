using System.Net;
using System.Net.Sockets;
using System.Text;

namespace Sanukite.Desktop;

// Used for one external-browser authorization only. Rust retains the PKCE
// verifier and independently validates the redirect, state and provider.
internal sealed class BrowserRedirect : IDisposable
{
    private readonly string registered;
    private readonly string state;
    private readonly Uri redirect;
    private readonly TcpListener? listener;
    internal bool Automatic => listener != null;

    internal BrowserRedirect(string registered, Uri authorization)
    {
        var args = Fields(authorization.Query.TrimStart('?'));
        if (args == null || args.GetValueOrDefault("redirect_uri") != registered ||
            string.IsNullOrEmpty(args.GetValueOrDefault("state")) ||
            !Uri.TryCreate(registered, UriKind.Absolute, out var uri) ||
            uri.UserInfo != "" || uri.Query != "" || uri.Fragment != "")
            throw new IOException(Tr("Check the registered redirect URI."));
        this.registered = registered;
        state = args["state"];
        redirect = uri;
        if (uri.Scheme != "http") return;

        // RFC 8252 section 7.3. Never resolve hostnames or bind wildcard interfaces.
        IPAddress address = uri.Host switch
        {
            "127.0.0.1" => IPAddress.Loopback,
            "[::1]" => IPAddress.IPv6Loopback,
            _ => throw new IOException(Tr("Use a loopback IP address."))
        };
        if (uri.Port == 0 || registered != uri.AbsoluteUri && registered + "/" != uri.AbsoluteUri)
            throw new IOException(Tr("Check the redirect port and path."));
        try
        {
            listener = new TcpListener(address, uri.Port) { ExclusiveAddressUse = true };
            listener.Start(4);
        }
        catch (SocketException)
        {
            listener?.Stop();
            // Never launch a browser if another process is holding this redirect.
            throw new IOException(Tr("Port unavailable. Close other sign-in windows or use a different redirect URI."));
        }
    }

    private static Dictionary<string,string>? Fields(string query)
    {
        var fields = new Dictionary<string,string>(StringComparer.Ordinal);
        foreach (string pair in query.Split('&'))
        {
            int equal = pair.IndexOf('=');
            if (equal <= 0 || !fields.TryAdd(WebUtility.UrlDecode(pair[..equal]), WebUtility.UrlDecode(pair[(equal+1)..])))
                return null;
        }
        return fields;
    }

    private bool Matches(string query)
    {
        if (query.Contains('#')) return false;
        var fields = Fields(query);
        return fields != null && fields.GetValueOrDefault("state") == state &&
            (fields.ContainsKey("code") != fields.ContainsKey("error")) &&
            !string.IsNullOrEmpty(fields.GetValueOrDefault("code") ?? fields.GetValueOrDefault("error"));
    }

    internal string ValidateManual(string callback)
    {
        if (Automatic || callback.Length > 16384 || !callback.StartsWith(registered + "?", StringComparison.Ordinal) ||
            !Matches(callback[(registered.Length+1)..]))
            throw new IOException(Tr("Paste the entire redirect URL."));
        return callback;
    }

    internal async Task<string> ReceiveAsync(CancellationToken cancel)
    {
        if (listener == null) throw new InvalidOperationException();
        while (true)
        {
            using var client = await listener.AcceptTcpClientAsync(cancel).ConfigureAwait(false);
            if (client.Client.RemoteEndPoint is not IPEndPoint peer || !IPAddress.IsLoopback(peer.Address)) continue;
            using var attempt = CancellationTokenSource.CreateLinkedTokenSource(cancel);
            attempt.CancelAfter(TimeSpan.FromSeconds(2));
            string? callback = null;
            try
            {
                using var stream = client.GetStream();
                callback = await ReadCallback(stream, attempt.Token).ConfigureAwait(false);
                // Never reflect a query string, account name or error details into the response.
                string status = callback != null ? "200 OK" : "400 Bad Request";
                string body = callback != null ? Tr("Sign-in received. You can close this tab.")
                    : Tr("Invalid request.");
                var reply = Encoding.UTF8.GetBytes($"HTTP/1.1 {status}\r\nConnection: close\r\n" +
                    "Content-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\n" +
                    "Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n" +
                    "Content-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\n" +
                    $"Content-Length: {Encoding.UTF8.GetByteCount(body)}\r\n\r\n{body}");
                await stream.WriteAsync(reply, attempt.Token).ConfigureAwait(false);
            }
            catch (Exception e) when (e is IOException or SocketException or OperationCanceledException)
            {
                // Ignore speculative browser connections and aborted requests.
            }
            cancel.ThrowIfCancellationRequested();
            if (callback != null) return callback;
        }
    }

    private async Task<string?> ReadCallback(NetworkStream stream, CancellationToken token)
    {
        byte[] request = new byte[16384];
        int count = 0;
        while (count < request.Length)
        {
            int read = await stream.ReadAsync(request.AsMemory(count), token).ConfigureAwait(false);
            if (read == 0) return null;
            count += read;
            int end = request.AsSpan(0, count).IndexOf("\r\n\r\n"u8);
            if (end < 0) continue;
            if (end + 4 != count) return null;
            for (int i = 0; i < end; i++)
                if (request[i] > 126 || request[i] < 32 && request[i] is not (9 or 10 or 13)) return null;
            string[] lines = Encoding.ASCII.GetString(request, 0, end).Split("\r\n");
            if (lines[0].Split(' ') is not ["GET", var target, "HTTP/1.1"] ||
                !target.StartsWith(redirect.AbsolutePath + "?", StringComparison.Ordinal) ||
                target.Any(char.IsControl)) return null;
            string? host = null;
            foreach (string line in lines.Skip(1))
            {
                int colon = line.IndexOf(':');
                if (colon < 1 || line.Contains('\r') || line.Contains('\n')) return null;
                string key = line[..colon];
                if (key.Trim() != key || key.Equals("Transfer-Encoding", StringComparison.OrdinalIgnoreCase) ||
                    key.Equals("Content-Length", StringComparison.OrdinalIgnoreCase)) return null;
                if (!key.Equals("Host", StringComparison.OrdinalIgnoreCase)) continue;
                if (host != null) return null;
                host = line[(colon+1)..].Trim();
            }
            string query = target[(redirect.AbsolutePath.Length+1)..];
            if (host != redirect.Authority || !Matches(query)) return null;
            return registered + "?" + query;
        }
        return null;
    }

    public void Dispose() => listener?.Stop();
}
