use super::*;
use crate::commands::message;
use futures_util::future::{Either, select};
use redirect::{MAX_REQUEST, Redirect};
use url::Url;

mod redirect;

fn launch(login: &Url) -> Result<()> {
    gio::AppInfo::launch_default_for_uri(login.as_str(), gio::AppLaunchContext::NONE)
        .map_err(|_| anyhow::anyhow!(t("Could not open the default browser.")))
}

impl Ui {
    pub async fn browser_login(
        &self,
        auth: &Value,
        registered: &str,
        github: bool,
    ) -> Result<Option<String>> {
        let login = Url::parse(
            auth["url"]
                .as_str()
                .context(t("Invalid authorization URL."))?,
        )?;
        ensure!(
            login.scheme() == "https" && login.username().is_empty() && login.password().is_none(),
            t("Invalid authorization URL.")
        );
        if github {
            let code = auth["user_code"]
                .as_str()
                .context(t("Missing device code."))?;
            ensure!(
                login.as_str() == "https://github.com/login/device" && !code.is_empty(),
                t("Invalid GitHub authorization URL.")
            );
            launch(&login)?;
            let prompt = tr!(
                "Enter this code on GitHub to authorize access.\n\n{0}\n\nDo not share it with anyone.",
                code
            );
            return Ok(self
                .confirm("GitHub", &prompt, t("Authorized"))
                .await
                .then(String::new));
        }

        let redirect = Redirect::new(registered, &login)?;
        let Some(endpoint) = redirect.endpoint else {
            launch(&login)?;
            let form = gtk::Box::new(Vertical, 8);
            form.append(&message(t(
                "Paste the complete URL after signing in. Do not share it with anyone.",
            )));
            let input = gtk::PasswordEntry::builder()
                .placeholder_text(t("Redirect URL"))
                .build();
            speak_as(&input, t("Redirect URL"));
            form.append(&input);
            if self
                .ask(t("Complete sign-in"), &form, t("Connect"), "")
                .await
                != gtk::ResponseType::Accept
            {
                return Ok(None);
            }
            return redirect.manual(input.text().trim()).map(Some);
        };

        // Bind before launching the browser. If another process already owns
        // the registered port, never send the user to the authorization page.
        let family = if endpoint.is_ipv4() {
            gio::SocketFamily::Ipv4
        } else {
            gio::SocketFamily::Ipv6
        };
        let address =
            gio::InetSocketAddress::new(&gio::InetAddress::new_loopback(family), endpoint.port());
        let listener = gio::SocketListener::new();
        listener.set_backlog(4);
        listener.add_address(
            &address, gio::SocketType::Stream, gio::SocketProtocol::Tcp, None::<&glib::Object>,
        ).context(t("Cannot open the sign-in port. Close other sign-in windows or choose a different redirect URI."))?;
        launch(&login)?;

        let dialog = gtk::Dialog::builder()
            .title(t("Sign in with browser"))
            .transient_for(&self.win)
            .modal(true)
            .default_width(430)
            .build();
        let body = dialog.content_area();
        let row = gtk::Box::new(Horizontal, 16);
        row.set_margin_start(20);
        row.set_margin_end(20);
        row.set_margin_top(20);
        row.set_margin_bottom(20);
        row.append(&gtk::Spinner::builder().spinning(true).build());
        row.append(&message(t("Waiting for browser sign-in (3 minutes)…")));
        body.append(&row);
        dialog.add_button(t("Cancel"), gtk::ResponseType::Cancel);
        let wait =
            glib::future_with_timeout(Duration::from_secs(180), receive(&listener, &redirect));
        // Dropping a pending GIO future also cancels its accept/read operation.
        let result = match select(dialog.run_future(), Box::pin(wait)).await {
            Either::Left(_) => Ok(None),
            Either::Right((Ok(result), _)) => result.map(Some),
            Either::Right((Err(_), _)) => Err(anyhow::anyhow!(t("Sign-in timed out. Try again."))),
        };
        listener.close();
        dialog.close();
        result
    }
}

async fn receive(listener: &gio::SocketListener, redirect: &Redirect<'_>) -> Result<String> {
    loop {
        let (connection, _) = listener
            .accept_future()
            .await
            .context(t("No response from sign-in."))?;
        // Ignore incomplete speculative browser connections and unrelated requests.
        if let Ok(Some(callback)) = glib::future_with_timeout(
            Duration::from_secs(2),
            handle_request(&connection, redirect),
        )
        .await
        {
            return Ok(callback);
        }
    }
}

async fn handle_request(
    connection: &gio::SocketConnection,
    redirect: &Redirect<'_>,
) -> Option<String> {
    let peer = connection
        .remote_address()
        .ok()?
        .downcast::<gio::InetSocketAddress>()
        .ok()?;
    if !peer.address().is_loopback() {
        return None;
    }
    let mut raw = Vec::with_capacity(1024);
    let input = connection.input_stream();
    while raw.len() < MAX_REQUEST {
        let bytes = input
            .read_bytes_future(MAX_REQUEST - raw.len(), glib::Priority::DEFAULT)
            .await
            .ok()?;
        if bytes.is_empty() {
            return None;
        }
        let start = raw.len().saturating_sub(3);
        raw.extend_from_slice(&bytes);
        if raw[start..].windows(4).any(|v| v == b"\r\n\r\n") {
            break;
        }
    }
    let callback = redirect.request(&raw);
    let (status, body) = if callback.is_some() {
        (
            "200 OK",
            t("Signed in. Close this tab to return to Sanukite."),
        )
    } else {
        ("400 Bad Request", t("Request rejected."))
    };
    // Do not reflect URL parameters into the response or log any credentials.
    let reply = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = connection
        .output_stream()
        .write_all_future(reply.into_bytes(), glib::Priority::DEFAULT)
        .await;
    callback
}

#[test]
fn local_listener_rejects_stale_response_then_accepts_the_current_one() {
    use std::io::{Read, Write};
    let listener = gio::SocketListener::new();
    let address =
        gio::InetSocketAddress::new(&gio::InetAddress::new_loopback(gio::SocketFamily::Ipv4), 0);
    let bound = listener
        .add_address(
            &address,
            gio::SocketType::Stream,
            gio::SocketProtocol::Tcp,
            None::<&glib::Object>,
        )
        .unwrap()
        .downcast::<gio::InetSocketAddress>()
        .unwrap();
    let port = bound.port();
    let registered = format!("http://127.0.0.1:{port}/done");
    let login = Url::parse_with_params(
        "https://example.invalid/auth",
        [("state", "current"), ("redirect_uri", registered.as_str())],
    )
    .unwrap();
    let redirect = Redirect::new(&registered, &login).unwrap();
    let browser = std::thread::spawn(move || {
        for (state, status) in [("expired", 400), ("current", 200)] {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(stream, "GET /done?code=test-marker&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with(&format!("HTTP/1.1 {status} ")));
            assert!(!reply.contains("test-marker"));
        }
    });
    let result = glib::MainContext::new().block_on(async {
        glib::future_with_timeout(Duration::from_secs(10), receive(&listener, &redirect)).await
    });
    listener.close();
    browser.join().unwrap();
    assert_eq!(
        result.unwrap().unwrap(),
        format!("{registered}?code=test-marker&state=current")
    );
}
