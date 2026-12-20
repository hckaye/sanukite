use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use directories::ProjectDirs;
use qrcode::{QrCode, render::unicode::Dense1x2};
use sanukite_server::{Exposure, Server, Store, addresses, backup, restore};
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

fn display(invite: &Invite, force: bool) -> Result<()> {
    let visible = io::stdout().is_terminal();
    if !visible && !force {
        eprintln!("招待の表示には端末で sanukite-server pair を実行してください。");
        return Ok(());
    }
    let value = invite.encode();
    if visible {
        println!("Sanukite でスキャンまたは貼り付け（1 回限り、10 分間有効）");
        let qr = QrCode::new(value.as_bytes())?;
        println!(
            "{}",
            qr.render::<Dense1x2>()
                .dark_color(Dense1x2::Light)
                .light_color(Dense1x2::Dark)
                .build()
        );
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
    match args.command {
        Some(Command::Pair { vault }) => {
            let invite = Store::open(&dir)?.issue(&vault)?;
            display(&invite, args.show_invite)?;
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
            let mut server = Server::bind(&dir, SocketAddrV4::new(ip, port), exposure).await?;
            println!(
                "Sanukite Server  {}\n保存場所  {}",
                server.origin,
                dir.display()
            );
            if let Some(invite) = server.first_invite.take() {
                display(&invite, args.show_invite)?;
            }
            tokio::select! {
                result = server.serve() => result?,
                result = tokio::signal::ctrl_c() => result?,
            }
        }
    }
    Ok(())
}
