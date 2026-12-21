use crate::{Store, api, cert, store::lock_directory};
use anyhow::{Context, Result, ensure};
use axum_server::{
    accept::Accept,
    tls_rustls::{RustlsAcceptor, RustlsConfig},
};
use if_addrs::{IfAddr, IfOperStatus, get_if_addrs};
use sanukite_transport::{Invite, secret};
use std::{
    fs::File,
    future::{Ready, ready},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddrV4, TcpListener},
    path::{Path, PathBuf},
};
use tokio::net::TcpStream;

fn interfaces() -> Result<Vec<(Ipv4Addr, Ipv4Addr)>> {
    let mut out: Vec<_> = get_if_addrs()?
        .into_iter()
        .filter_map(|i| {
            if !matches!(i.oper_status, IfOperStatus::Up | IfOperStatus::Unknown) {
                return None;
            }
            match i.addr {
                IfAddr::V4(v) if v.ip.is_private() && !v.netmask.is_unspecified() => {
                    Some((v.ip, v.netmask))
                }
                _ => None,
            }
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn addresses() -> Result<Vec<Ipv4Addr>> {
    Ok(interfaces()?.into_iter().map(|(ip, _)| ip).collect())
}

/// Applied to the peer address before the TLS handshake. Ignore forwarded IP headers.
#[derive(Clone, Copy)]
enum Gate {
    Local,
    Lan(Ipv4Addr, Ipv4Addr),
    Public,
}

impl Gate {
    fn permits(self, ip: IpAddr) -> bool {
        let IpAddr::V4(ip) = ip else {
            return false;
        };
        match self {
            Self::Local => ip.is_loopback(),
            Self::Lan(local, mask) => ip.is_private() && (ip & mask) == (local & mask),
            Self::Public => true,
        }
    }
}

impl<S> Accept<TcpStream, S> for Gate {
    type Stream = TcpStream;
    type Service = S;
    type Future = Ready<io::Result<(TcpStream, S)>>;
    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        ready(stream.peer_addr().and_then(|peer| {
            if !self.permits(peer.ip()) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            stream.set_nodelay(true)?;
            Ok((stream, service))
        }))
    }
}

pub enum Exposure {
    Lan,
    /// A reverse proxy terminates TLS on the same machine.
    Proxy {
        origin: String,
    },
    /// The public certificate and private key are supplied by the operator.
    Public {
        origin: String,
        certificate: PathBuf,
        key: PathBuf,
    },
}

pub struct Server {
    guard: File,
    listener: TcpListener,
    tls: Option<RustlsConfig>,
    gate: Gate,
    store: Store,
    pub origin: String,
    pub first_start: bool,
    pub first_invite: Option<Invite>,
}

impl Server {
    pub async fn bind(dir: &Path, addr: SocketAddrV4, exposure: Exposure) -> Result<Self> {
        Self::bind_with_policy(dir, addr, exposure, None).await
    }
    pub async fn bind_with_policy(
        dir: &Path,
        addr: SocketAddrV4,
        exposure: Exposure,
        policy: Option<crate::Policy>,
    ) -> Result<Self> {
        if let Some(p) = &policy {
            p.validate()?;
        }
        let ip = *addr.ip();
        let gate = match &exposure {
            Exposure::Lan if ip.is_loopback() => Gate::Local,
            Exposure::Lan => {
                let (_, mask) = interfaces()?
                    .into_iter()
                    .find(|(i, _)| *i == ip)
                    .context("choose an active private IPv4 interface or loopback")?;
                Gate::Lan(ip, mask)
            }
            Exposure::Proxy { .. } => {
                ensure!(ip.is_loopback(), "proxy mode requires loopback");
                Gate::Local
            }
            Exposure::Public { .. } => Gate::Public,
        };
        let guard = lock_directory(dir)?;
        let listener = TcpListener::bind(addr)?;
        let mut store = Store::init(dir)?;
        let first = store.endpoint()?.is_none();
        let (origin, tls, public) = match exposure {
            Exposure::Lan => {
                let port = listener.local_addr()?.port();
                let origin = if port == 443 {
                    format!("https://{ip}")
                } else {
                    format!("https://{ip}:{port}")
                };
                (
                    origin,
                    Some(cert::local(ip, &store.ca_key()?).await?),
                    false,
                )
            }
            Exposure::Proxy { origin } => (origin, None, true),
            Exposure::Public {
                origin,
                certificate,
                key,
            } => (
                origin,
                Some(RustlsConfig::from_pem_file(certificate, key).await?),
                true,
            ),
        };
        if public {
            // Validate the public URL before storing it or issuing an invitation.
            Invite::new(&origin, &secret([0; 32]), &[], secret([0; 32]))
                .context("expected https://hostname[:port] with no path or trailing slash")?;
        }
        if let Some(policy) = policy {
            let tx = store
                .0
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            policy.apply(&tx)?;
            tx.commit()?;
        }
        store.publish(&origin, public)?;
        let first_invite = if first && store.policy()?.methods.contains(&crate::Method::Qr) {
            Some(store.issue("main")?)
        } else {
            None
        };
        Ok(Self {
            guard,
            listener,
            tls,
            gate,
            store,
            origin,
            first_start: first,
            first_invite,
        })
    }

    pub async fn serve(self) -> Result<()> {
        let _lock = self.guard;
        let server = axum_server::from_tcp(self.listener)?;
        let app = api::routes(self.store).into_make_service();
        if let Some(tls) = self.tls {
            server
                .acceptor(RustlsAcceptor::new(tls).acceptor(self.gate))
                .serve(app)
                .await?;
        } else {
            server.acceptor(self.gate).serve(app).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Gate;
    #[test]
    fn private_address_alone_does_not_grant_lan_access() {
        let gate = Gate::Lan([192, 168, 1, 2].into(), [255, 255, 255, 0].into());
        assert!(gate.permits([192, 168, 1, 27].into()));
        assert!(!gate.permits([192, 168, 2, 27].into()));
        assert!(!gate.permits([198, 51, 100, 27].into()));
        assert!(!Gate::Local.permits([192, 168, 1, 27].into()));
    }
}
