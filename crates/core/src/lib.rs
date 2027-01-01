//! Shared API used by the native UIs and the command-line application.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    panic::catch_unwind,
};
mod apps;
mod cloud;
mod commands;
pub mod editing;
pub mod i18n;
use i18n::t;
mod fonts;
mod index;
mod isolate;
mod login;
pub mod markdown;
mod math;
pub mod order;
mod pdf;
mod sync;
mod vault;
pub use commands::evaluate;
/// Whether a plugin can be started in isolation here. The sandbox reports to the terminal.
pub fn check_isolation() -> Result<()> {
    isolate::check()
}
#[cfg(target_os = "linux")]
mod paste;
pub use isolate::sandbox_fault;
/// What an agent has to know to write an HTML app for a Vault.
pub fn app_guide() -> String {
    apps::guide()
}
mod agents;
pub use agents::ai_endpoint;
pub use vault::{Vault, state_home};
uniffi::setup_scaffolding!();

fn field<'a>(r: &'a Value, key: &str) -> Result<&'a str> {
    r[key]
        .as_str()
        .with_context(|| crate::tr!("Missing field: {0}", key))
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn execute(r: &Value) -> Result<Value> {
    i18n::with_language(r, || {
        dispatch(r).map_err(|error| i18n::localize(plain(error)))
    })
}

fn dispatch(r: &Value) -> Result<Value> {
    let op = field(r, "op")?;
    match op {
        "messages" => return i18n::messages(r),
        "properties" => {
            return Ok(serde_json::to_value(markdown::metadata::properties(
                field(r, "text")?,
            ))?);
        }
        "setProperty" => return markdown::metadata::edit(r),
        "compare" => {
            return Ok(sync::compare::change(
                field(r, "before")?,
                field(r, "after")?,
            ));
        }
        "agentOptions" => return agents::menu(r),
        "attachmentTypes" => return Ok(json!(sanukite_transport::ATTACHMENT_TYPES)),
        "inspectInvite" => {
            let invite = sanukite_transport::Invite::parse(field(r, "invite")?)?;
            return Ok(json!({"origin": invite.origin()}));
        }
        "cancelSearch" => return index::cancel(r),
        "cancelSync" => return sync::cancel(r),
        "appAsset" => return apps::asset(r),
        "appClose" => return apps::close(r),
        "officialKey" => return cloud::new_key(),
        "officialHistory" | "officialRevision" => {
            return cloud::Official::from_credentials(field(r, "credentials")?)?.history(op, r);
        }
        "officialAccount"
        | "officialPreflight"
        | "officialCheckout"
        | "officialSubscription"
        | "officialManage"
        | "officialDelete" => return cloud::Official::account(op, r),
        "oidcBegin" => return Ok(sanukite_providers::oidc_begin(&r["settings"])?),
        "oidcDeviceBegin" => return login::begin(&r["settings"]),
        "pasteMarkdown" => return Ok(json!({"text": paste::markdown(field(r, "html")?)})),
        "math" => return math::pictures(r),
        "qr" => return Ok(json!({"png": login::picture(field(r, "text")?)?})),
        "oidcDevicePoll" => return Ok(sanukite_providers::device_poll(field(r, "pending")?)?),
        "oidcComplete" => {
            return Ok(sanukite_providers::oidc_complete(
                field(r, "pending")?,
                field(r, "callback")?,
            )?);
        }
        "oidcRefresh" => return Ok(sanukite_providers::oidc_refresh(field(r, "refresh")?)?),
        _ => (),
    }
    if op == "edit" {
        // The lines around the caret, before and after a key or a command. Null leaves the key
        // to the client.
        let lines = serde_json::from_value(r["lines"].clone())?;
        let tab = r["tab"].as_u64().unwrap_or(4) as usize;
        if r["action"] == "insert" {
            let links = field(r, "text")?;
            return Ok(serde_json::to_value(editing::insert(&lines, links))?);
        }
        return Ok(serde_json::to_value(editing::edit(
            field(r, "action")?,
            &lines,
            tab,
        ))?);
    }
    if op == "parse" {
        return Ok(serde_json::to_value(markdown::layout_at(
            field(r, "text")?,
            r["path"].as_str(),
        ))?);
    }
    let v = Vault::open(r)?;
    if op.starts_with("agent") {
        return agents::dispatch(v, op, r);
    }
    match op {
        "command" | "proposals" | "appliedProposals" | "approve" | "reject" | "undo"
        | "install" | "grant" | "revoke" => v.proposals(op, r),
        "sync"
        | "watch"
        | "pair"
        | "status"
        | "syncDetails"
        | "deleteMissing"
        | "syncPreview"
        | "approveSync"
        | "disconnect"
        | "conflicts"
        | "resolveConflict"
        | "keepAllConflicts"
        | "providerPreset"
        | "oauthBegin"
        | "oauthComplete"
        | "refresh"
        | "officialConnect"
        | "officialHistoryPreview"
        | "officialHistoryCleanup" => v.sync_ops(op, r),
        "index" | "backlinks" | "linkedMentions" | "mentions" | "noteEmbeds" | "resolve"
        | "newLinkPath" | "missingLinks" | "search" | "searchPage" | "aliases"
        | "renamePreview" | "linkCandidates" | "tagCandidates" | "tags" | "graph" => {
            v.index_ops(op, r)
        }
        "exportPdf" => v.export_pdf(r),
        "sourceList" | "sourceRead" | "sourceSave" | "proposalTarget" | "appOpen" | "appStatus"
        | "appGrant" | "appRevoke" | "appPick" | "appMessage" => v.app_ops(op, r),
        _ => v.local_ops(op, r),
    }
}

/// What the system says about a file, in words that tell what to do. Anything that an operation
/// already explained keeps its own words. `execute` does this by itself; a client that calls a
/// `Vault` directly does it with the error that it shows.
pub fn plain(error: anyhow::Error) -> anyhow::Error {
    use std::io::ErrorKind as Kind;
    let kind = match error.downcast_ref::<std::io::Error>() {
        // A finished file could not take its place.
        None if error.is::<tempfile::PersistError>() => error
            .downcast_ref::<tempfile::PersistError>()
            .map(|file| file.error.kind()),
        Some(system) if system.to_string() == error.to_string() => Some(system.kind()),
        _ => match error.downcast_ref::<rusqlite::Error>() {
            Some(rusqlite::Error::SqliteFailure(system, _)) => match system.code {
                rusqlite::ErrorCode::DiskFull => Some(Kind::StorageFull),
                rusqlite::ErrorCode::ReadOnly => Some(Kind::ReadOnlyFilesystem),
                _ => None,
            },
            _ => None,
        },
    };
    let words = match kind {
        Some(Kind::PermissionDenied) => t("You have no permission to change or open this file."),
        Some(Kind::ReadOnlyFilesystem) => t("This place can only be read."),
        Some(Kind::InvalidFilename) => t("This name is too long."),
        Some(Kind::StorageFull | Kind::QuotaExceeded) => t("There is no space left."),
        _ => return error,
    };
    error.context(words)
}

fn failure(error: &anyhow::Error) -> Option<&'static str> {
    use sanukite_providers::Error as Provider;
    use sanukite_transport::Error as Server;
    if error.is::<sync::Busy>() {
        return Some("temporary");
    }
    let (unauthorized, temporary) = if let Some(error) = error.downcast_ref::<Server>() {
        (matches!(error, Server::Unauthorized), error.temporary())
    } else if let Some(error) = error.downcast_ref::<Provider>() {
        (matches!(error, Provider::Unauthorized), error.temporary())
    } else {
        return None;
    };
    unauthorized
        .then_some("unauthorized")
        .or(temporary.then_some("temporary"))
}
/// Whether a later attempt can succeed by itself, as after a lost connection. Anything else
/// needs the user, so a client must not call it a retry.
pub fn temporary(error: &anyhow::Error) -> bool {
    failure(error) == Some("temporary")
}

#[uniffi::export]
pub fn call(request: String) -> String {
    match catch_unwind(|| -> Result<Value> { execute(&serde_json::from_str(&request)?) }) {
        Ok(Ok(data)) => json!({"ok":true,"data":data}),
        Ok(Err(error)) => {
            let mut reply = json!({"ok":false,"error":error.to_string()});
            if let Some(code) = failure(&error) {
                reply["code"] = json!(code);
            }
            reply
        }
        Err(_) => json!({"ok":false,"error":crate::t("Operation interrupted. Check your drafts.")}),
    }
    .to_string()
}

/// # Safety
/// request must be null or a readable NUL-terminated UTF-8 string valid during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sanukite_call(request: *const c_char) -> *mut c_char {
    let text = if request.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(request) }.to_str().ok()
    };
    CString::new(call(text.unwrap_or_default().to_owned()))
        .unwrap_or_default()
        .into_raw()
}

/// # Safety
/// response must be null or a live pointer returned by sanukite_call. Free exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sanukite_free(response: *mut c_char) {
    if !response.is_null() {
        drop(unsafe { CString::from_raw(response) });
    }
}

/// The text of the first QR code in a picture, or null when it shows none. A point of the
/// picture is four bytes: blue, green, red and one more. The first row begins start bytes into
/// the pixels, and each further row begins stride bytes after the row before it.
///
/// # Safety
/// pixels must point to length readable bytes that stay valid during this call. Free the
/// result with sanukite_free exactly once.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sanukite_read_code(
    pixels: *const u8,
    length: usize,
    start: usize,
    stride: usize,
    width: usize,
    height: usize,
) -> *mut c_char {
    // One past the last byte that the search reads.
    let end = width
        .checked_mul(4)
        .filter(|&row| row > 0 && height > 0 && stride >= row)
        .and_then(|row| stride.checked_mul(height - 1)?.checked_add(row))
        .and_then(|rows| rows.checked_add(start));
    if pixels.is_null() || end.is_none_or(|end| end > length) {
        return std::ptr::null_mut();
    }
    let pixels = unsafe { std::slice::from_raw_parts(pixels, length) };
    let text = catch_unwind(|| {
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            let at = start + y * stride + x * 4;
            let (blue, green, red) = (pixels[at], pixels[at + 1], pixels[at + 2]);
            ((blue as u16 + 2 * green as u16 + red as u16) / 4) as u8
        });
        image
            .detect_grids()
            .into_iter()
            .find_map(|grid| grid.decode().ok())
            .map(|(_, text)| text)
    });
    match text.ok().flatten().and_then(|text| CString::new(text).ok()) {
        Some(text) => text.into_raw(),
        None => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sanukite_providers::Error as Provider;
    use sanukite_transport::Error as Server;

    #[test]
    fn a_full_or_locked_place_is_told_in_plain_words() {
        use std::io::{Error, ErrorKind};
        let said = |error: anyhow::Error| super::plain(error).to_string();
        let full = said(Error::from(ErrorKind::StorageFull).into());
        assert_eq!(full, crate::t("There is no space left."));
        let locked = said(Error::from(ErrorKind::PermissionDenied).into());
        assert_eq!(
            locked,
            crate::t("You have no permission to change or open this file.")
        );
        // A file that is written but cannot take the place of the old one.
        let file = tempfile::NamedTempFile::new().unwrap();
        let error = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(said(tempfile::PersistError { error, file }.into()), locked);
        let told = anyhow::Error::from(Error::from(ErrorKind::PermissionDenied)).context("x");
        assert_eq!(said(told), "x");
    }

    #[test]
    fn only_what_passes_by_itself_is_called_temporary() {
        let code = |error: anyhow::Error| failure(&i18n::localize(error));
        for error in [
            Server::Connection,
            Server::Conflict(3),
            Server::Http(429),
            Server::Http(502),
        ] {
            assert_eq!(code(error.into()), Some("temporary"));
        }
        for error in [Provider::Network, Provider::Retry(5), Provider::Http(500)] {
            assert_eq!(code(error.into()), Some("temporary"));
        }
        assert_eq!(code(sync::Busy.into()), Some("temporary"));
        assert_eq!(code(Server::Unauthorized.into()), Some("unauthorized"));
        assert_eq!(code(Provider::Unauthorized.into()), Some("unauthorized"));
        for error in [
            Server::Certificate,
            Server::Http(404),
            Server::TooLarge,
            Server::Protocol,
        ] {
            assert_eq!(code(error.into()), None);
        }
        assert_eq!(code(Provider::Manual.into()), None);
        assert_eq!(code(anyhow::anyhow!("The disk is full.")), None);
    }
}
