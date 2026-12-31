//! Sanukite self-hosted sync protocol. All client calls block and belong on a worker.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::{Host, Url};

#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub use client::{Client, Watch};

pub const MAX_FILE: usize = 50 * 1024 * 1024;
pub const MAX_MESSAGE: usize = MAX_FILE + 64 * 1024;
pub const PAGE_SIZE: usize = 128;

/// All requests in a single background transfer share its remaining runtime.
#[derive(Clone, Default)]
pub struct TransferBudget {
    deadline: Option<std::time::Instant>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl TransferBudget {
    pub fn until(deadline: Option<std::time::Instant>) -> Self {
        Self {
            deadline,
            ..Default::default()
        }
    }
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release)
    }
    pub fn remaining(&self, limit: std::time::Duration) -> Option<std::time::Duration> {
        if self.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        let time = self.deadline.map_or(limit, |at| {
            limit.min(at.saturating_duration_since(std::time::Instant::now()))
        });
        (!time.is_zero()).then_some(time)
    }
}

/// The same name must be safe in each supported native filesystem.
pub fn safe_component(name: &str) -> bool {
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

pub fn note_path(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
}

pub const ATTACHMENT_TYPES: &[&str] = &[
    "png", "jpeg", "jpg", "gif", "webp", "heic", "avif", "svg", "bmp", "pdf", "mp3", "wav", "ogg",
    "m4a", "flac", "webm", "mp4", "mov", "mkv",
];

/// Only Markdown and the supported attachments are candidates for the sync log.
pub fn allowed(path: &str) -> bool {
    note_path(path)
        || path.rsplit_once('.').is_some_and(|(_, ext)| {
            ATTACHMENT_TYPES
                .iter()
                .any(|ty| ty.eq_ignore_ascii_case(ext))
        })
}

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("invalid Sanukite invite or credential")]
    Invalid,
    #[error("unrecognized response from Sanukite Server")]
    Protocol,
    #[error("device revoked or invitation invalid or expired")]
    Unauthorized,
    #[error("base has changed (now revision {0})")]
    Conflict(i64),
    #[error("server returned HTTP {0}")]
    Http(u16),
    #[error("could not reach Sanukite Server")]
    Connection,
    #[error("could not validate the certificate of Sanukite Server")]
    Certificate,
    #[error("attachment exceeds the self-hosted server limit of 50 MiB")]
    TooLarge,
}
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Whether the same request can succeed later without a decision of the user.
    pub fn temporary(&self) -> bool {
        match self {
            Self::Connection | Self::Conflict(_) => true,
            Self::Http(status) => matches!(status, 408 | 425 | 429 | 500..=599),
            Self::Invalid
            | Self::Protocol
            | Self::Unauthorized
            | Self::Certificate
            | Self::TooLarge => false,
        }
    }
}

/// Keep the whole invitation secret. The fragment is never part of an HTTP request.
/// An empty CA is reserved for public origins with a WebPKI certificate.
#[derive(Serialize, Deserialize)]
pub struct Invite {
    origin: String,
    vault: String,
    ca: String,
    fingerprint: String,
    token: String,
}

impl Invite {
    pub fn new(origin: &str, vault: &str, ca: &[u8], token: String) -> Result<Self> {
        let this = Self {
            origin: origin.to_owned(),
            vault: vault.to_owned(),
            ca: B64.encode(ca),
            fingerprint: B64.encode(Sha256::digest(ca)),
            token,
        };
        this.validate()?;
        Ok(this)
    }

    fn validate(&self) -> Result<()> {
        if !valid_secret(&self.token) || !valid_secret(&self.vault) || self.ca.len() > 4096 {
            return Err(Error::Invalid);
        }
        let der = B64.decode(&self.ca).map_err(|_| Error::Invalid)?;
        if B64.encode(Sha256::digest(&der)) != self.fingerprint {
            return Err(Error::Invalid);
        }
        let url = Url::parse(&self.origin).map_err(|_| Error::Invalid)?;
        if url.scheme() != "https"
            || url.origin().ascii_serialization() != self.origin
            || url.port() == Some(0)
        {
            return Err(Error::Invalid);
        }
        match url.host() {
            Some(Host::Ipv4(ip)) if (ip.is_private() || ip.is_loopback()) && !der.is_empty() => {
                Ok(())
            }
            Some(Host::Domain(_)) if der.is_empty() => Ok(()),
            _ => Err(Error::Invalid),
        }
    }

    pub fn encode(&self) -> String {
        format!(
            "sanukite://pair#v1|{}|{}|{}|{}|{}",
            self.origin, self.vault, self.ca, self.fingerprint, self.token
        )
    }

    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.len() > 8192 {
            return Err(Error::Invalid);
        }
        let fields: Vec<_> = input.split('|').collect();
        let ["sanukite://pair#v1", origin, vault, ca, fingerprint, token] = fields.as_slice()
        else {
            return Err(Error::Invalid);
        };
        let this = Self {
            origin: origin.to_string(),
            vault: vault.to_string(),
            ca: ca.to_string(),
            fingerprint: fingerprint.to_string(),
            token: token.to_string(),
        };
        this.validate()?;
        Ok(this)
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn vault_id(&self) -> &str {
        &self.vault
    }
}

pub fn valid_secret(value: &str) -> bool {
    value.len() == 43 && B64.decode(value).is_ok()
}

pub fn secret(bytes: [u8; 32]) -> String {
    B64.encode(bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub seq: i64,
    pub id: String,
    pub path: String,
    #[serde(with = "serde_bytes")]
    pub data: Option<Vec<u8>>,
}

/// The current version at one path. None denotes a deletion, not an empty file.
#[derive(Serialize, Deserialize)]
pub struct Head {
    pub seq: i64,
    pub path: String,
    pub size: Option<u64>,
}

/// MessagePack keeps uploaded attachments binary. No file names in URLs or logs.
#[derive(Serialize, Deserialize)]
pub struct Push<'a> {
    pub id: &'a str,
    pub path: &'a str,
    pub base: i64,
    #[serde(borrow, with = "serde_bytes")]
    pub data: Option<&'a [u8]>,
}

#[derive(Serialize, Deserialize)]
pub struct Pair {
    pub vault: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pin: String,
}

pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>> {
    rmp_serde::to_vec(message).map_err(|_| Error::Protocol)
}

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    rmp_serde::from_slice(bytes).map_err(|_| Error::Protocol)
}
