use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use directories::ProjectDirs;
use qrcode::{QrCode, render::unicode::Dense1x2};
use sanukite_server::{Exposure, Method, Policy, Server, Store, addresses, backup, restore};
use sanukite_transport::Invite;
use std::{
    io::{self, IsTerminal, Write},
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
};

#[derive(Parser)]
#[command(version, about = "Sanukite • self-hosted Markdown sync")]
struct Args {
    /// Private directory for settings, TLS identity and Vaults
    #[arg(long, global = true)]
    data: Option<PathBuf>,
    /// Allow writing the secret pairing string to redirected stdout
    #[arg(long, global = true)]
    show_invite: bool,
    /// LAN address, or 127.0.0.1 to use this computer only
    #[arg(long)]
    bind: Option<Ipv4Addr>,
    /// Listener port (default 47173, or last LAN port on restart)
    #[arg(long)]
    port: Option<u16>,
    /// Allow qr,pin,oidc in any combination, or closed for existing devices only.
    /// Initially qr. Retained across restarts.
    #[arg(long, value_name = "METHODS", value_parser = parse_methods)]
    auth: Option<Methods>,
    /// Operator's OIDC device flow settings and per-Vault subject allowlist
    #[arg(long, requires = "auth")]
    oidc_config: Option<PathBuf>,
    /// Public HTTPS origin. Without --cert and --key, requires a local TLS proxy
    #[arg(long)]
    public_url: Option<String>,
    #[arg(long,requires_all=["key","public_url","bind"])]
    cert: Option<PathBuf>,
    #[arg(long, requires = "cert")]
    key: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Issue a ten-minute single-use invitation (creates the named Vault if needed)
    Pair {
        #[arg(long, default_value = "main")]
        vault: String,
        /// Defaults to QR if allowed, or to the only enabled method.
        /// PIN is entered privately, never on the command line.
        #[arg(long, value_enum)]
        method: Option<Method>,
    },
    /// List device IDs and Vaults
    Devices,
    /// Invalidate a device credential
    Revoke { id: i64 },
    /// Save a consistent snapshot in a new private directory while stopped
    Backup { destination: PathBuf },
    /// Restore a snapshot to a new --data directory, discarding all credentials
    Restore { source: PathBuf },
}

#[derive(Clone)]
struct Methods(Vec<Method>);

fn parse_methods(value: &str) -> Result<Methods, String> {
    let mut methods = Vec::new();
    if value != "closed" {
        for name in value.split(',') {
            let method = Method::from_str(name, false)?;
            if !methods.contains(&method) {
                methods.push(method);
            }
        }
    }
    Ok(Methods(methods))
}

fn print_qr(value: &str) -> Result<()> {
    let qr = QrCode::new(value.as_bytes())?;
    println!(
        "{}",
        qr.render::<Dense1x2>()
            .dark_color(Dense1x2::Light)
            .light_color(Dense1x2::Dark)
            .build()
    );
    Ok(())
}
fn display(invite: &Invite, force: bool, method: Method, qr_allowed: bool) -> Result<()> {
    let visible = io::stdout().is_terminal();
    if !visible && !force {
        eprintln!("招待の表示には端末で sanukite-server pair を実行してください。");
        return Ok(());
    }
    let value = invite.encode();
    if visible {
        println!("Sanukite への招待（1 回限り、10 分間有効）");
        println!("接続先  {}", invite.origin());
        if qr_allowed && method != Method::Oidc {
            print_qr(&value)?;
        }
        match method {
            Method::Qr => (),
            Method::Pin => println!("招待をアプリで開き、別途設定した PIN を入力してください。"),
            Method::Oidc => {
                println!("認証が完了しました。招待を登録する端末だけに渡してください。")
            }
        }
    }
    println!("{value}");
    io::stdout().flush()?;
    Ok(())
}

fn select_address() -> Result<Ipv4Addr> {
    let candidates = addresses()?;
    match candidates.as_slice() {
        [] => {
            eprintln!("LAN が見つからないため、この端末だけで利用できます。");
            Ok(Ipv4Addr::LOCALHOST)
        }
        [addr] => Ok(*addr),
        many => {
            ensure!(
                io::stdin().is_terminal(),
                "multiple LAN interfaces, specify --bind from {many:?}"
            );
            for (i, addr) in many.iter().enumerate() {
                println!("{}  {addr}", i + 1);
            }
            print!("接続先を番号で選択 > ");
            io::stdout().flush()?;
            let mut line = String::new();
            io::stdin().read_line(&mut line)?;
            let index = line
                .trim()
                .parse::<usize>()?
                .checked_sub(1)
                .context("invalid address")?;
            many.get(index).copied().context("invalid address")
        }
    }
}

fn pair(dir: &std::path::Path, vault: &str, requested: Option<Method>, show: bool) -> Result<()> {
    let mut store = Store::open(dir)?;
    let policy = store.policy()?;
    ensure!(
        !policy.methods.is_empty(),
        "Server は新規端末の登録を停止しています"
    );
    let method = match (requested, policy.methods.as_slice()) {
        (Some(method), _) => method,
        (None, [only]) => *only,
        (None, allowed) if allowed.contains(&Method::Qr) => Method::Qr,
        _ => anyhow::bail!("--method pin または --method oidc を指定してください"),
    };
    ensure!(
        policy.methods.contains(&method),
        "Server で許可されていない登録方法です"
    );
    let invite = match method {
        Method::Qr => store.issue(vault),
        Method::Pin => {
            let pin = zeroize::Zeroizing::new(rpassword::prompt_password(
                "この招待の PIN（半角数字 6～12 桁）: ",
            )?);
            let repeat = zeroize::Zeroizing::new(rpassword::prompt_password("確認のため再入力: ")?);
            ensure!(pin == repeat, "PIN が一致しません");
            store.issue_pin(vault, &pin)
        }
        Method::Oidc => {
            ensure!(
                io::stdout().is_terminal(),
                "OIDC requires an interactive terminal"
            );
            store.issue_oidc(vault, |url, qr, code| {
                println!(
                    "{url} を開き、このコードと一致することを確認して承認してください。\n{code}"
                );
                if policy.methods.contains(&Method::Qr) {
                    print_qr(qr)?;
                }
                Ok(())
            })
        }
    }?;
    display(&invite, show, method, policy.methods.contains(&Method::Qr))
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let dir = args
        .data
        .or_else(|| {
            ProjectDirs::from("org", "Sanukite", "Server")
                .map(|dirs| dirs.data_local_dir().to_owned())
        })
        .context("provide --data")?;
    ensure!(
        args.command.is_none() || args.auth.is_none(),
        "--auth は Server 起動時に指定してください"
    );
    match args.command {
        Some(Command::Pair { vault, method }) => {
            tokio::task::spawn_blocking(move || pair(&dir, &vault, method, args.show_invite))
                .await??;
        }
        Some(Command::Devices) => {
            // A reader such as grep -q may close the pipe before the last line.
            let mut out = io::stdout().lock();
            for (id, vault, name) in Store::open(&dir)?.devices()? {
                if writeln!(out, "{id}\t{vault}\t{name}").is_err() {
                    break;
                }
            }
        }
        Some(Command::Revoke { id }) => Store::open(&dir)?.revoke(id)?,
        Some(Command::Backup { destination }) => backup(&dir, &destination)?,
        Some(Command::Restore { source }) => restore(&source, &dir)?,
        None => {
            let previous = if args.public_url.is_none() && args.bind.is_none() {
                Store::previous_lan(&dir)?
            } else {
                None
            };
            let port = args
                .port
                .or_else(|| previous.map(|addr| addr.port()))
                .unwrap_or(47173);
            let (ip, exposure) = match (args.public_url, args.cert, args.key) {
                (Some(origin), Some(certificate), Some(key)) => (
                    args.bind.context("missing --bind")?,
                    Exposure::Public {
                        origin,
                        certificate,
                        key,
                    },
                ),
                (Some(origin), None, None) => (
                    args.bind.unwrap_or(Ipv4Addr::LOCALHOST),
                    Exposure::Proxy { origin },
                ),
                _ => (
                    match args.bind.or_else(|| previous.map(|addr| *addr.ip())) {
                        Some(ip) => ip,
                        None => select_address()?,
                    },
                    Exposure::Lan,
                ),
            };
            let oidc = args
                .oidc_config
                .map(|path| -> Result<_> { Ok(serde_json::from_slice(&std::fs::read(path)?)?) })
                .transpose()?;
            let policy = args.auth.map(|Methods(methods)| Policy { methods, oidc });
            let mut server =
                Server::bind_with_policy(&dir, SocketAddrV4::new(ip, port), exposure, policy)
                    .await?;
            println!(
                "Sanukite Server  {}\n保存場所  {}",
                server.origin,
                dir.display()
            );
            if let Some(invite) = server.first_invite.take() {
                display(&invite, args.show_invite, Method::Qr, true)?;
            }
            let methods = Store::open(&dir)?.policy()?.methods;
            if methods.is_empty() {
                println!("新規登録を停止中です。登録済みの端末だけが同期できます。");
            } else {
                for method in &methods {
                    let name = method.to_possible_value().context("unknown method")?;
                    println!(
                        "端末を追加  sanukite-server pair --method {}",
                        name.get_name()
                    );
                }
                if server.first_start
                    && methods == [Method::Pin]
                    && io::stdin().is_terminal()
                    && io::stdout().is_terminal()
                {
                    println!("最初の端末を登録します。");
                    let result = tokio::task::spawn_blocking(move || {
                        pair(&dir, "main", Some(Method::Pin), false)
                    })
                    .await?;
                    if let Err(error) = result {
                        eprintln!(
                            "招待を発行できませんでした。{error}。別の端末で sanukite-server pair を実行してください。"
                        );
                    }
                }
            }
            tokio::select! {
                result = server.serve() => result?,
                result = tokio::signal::ctrl_c() => result?,
            }
        }
    }
    Ok(())
}
