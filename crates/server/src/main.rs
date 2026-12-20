use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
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
    /// Allowed new registrations, e.g. qr,pin,oidc. Initially qr. Retained across restarts.
    #[arg(long, value_delimiter = ',', value_enum)]
    auth: Option<Vec<Method>>,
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
        /// Registration method. PIN is entered privately, never on the command line.
        #[arg(long, value_enum, default_value = "qr")]
        method: Method,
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
fn display(invite: &Invite, force: bool, method: Method) -> Result<()> {
    let visible = io::stdout().is_terminal();
    if !visible && !force {
        eprintln!("招待の表示には端末で sanukite-server pair を実行してください。");
        return Ok(());
    }
    let value = invite.encode();
    if visible {
        println!("Sanukite への招待（1 回限り、10 分間有効）");
        match method {
            Method::Qr => print_qr(&value)?,
            Method::Pin => println!("招待を貼り付け、設定した PIN を入力してください。"),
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

fn pair(dir: &std::path::Path, vault: &str, method: Method) -> Result<Invite> {
    let mut store = Store::open(dir)?;
    let policy = store.policy()?;
    ensure!(
        policy.methods.contains(&method),
        "Server で許可されていない登録方法です"
    );
    match method {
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
    }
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
            let invite = tokio::task::spawn_blocking(move || pair(&dir, &vault, method)).await??;
            display(&invite, args.show_invite, method)?;
        }
        Some(Command::Devices) => {
            for (id, vault, name) in Store::open(&dir)?.devices()? {
                println!("{id}\t{vault}\t{name}");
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
            let policy = args.auth.map(|methods| Policy { methods, oidc });
            let mut server =
                Server::bind_with_policy(&dir, SocketAddrV4::new(ip, port), exposure, policy)
                    .await?;
            println!(
                "Sanukite Server  {}\n保存場所  {}",
                server.origin,
                dir.display()
            );
            if let Some(invite) = server.first_invite.take() {
                display(&invite, args.show_invite, Method::Qr)?;
            }
            let methods = Store::open(&dir)?.policy()?.methods;
            println!("新規端末の登録方法  {methods:?}   sanukite-server pair --method <方式>");
            tokio::select! {
                result = server.serve() => result?,
                result = tokio::signal::ctrl_c() => result?,
            }
        }
    }
    Ok(())
}
