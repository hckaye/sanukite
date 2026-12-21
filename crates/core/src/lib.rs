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
mod index;
mod isolate;
mod login;
pub mod markdown;
mod sync;
mod vault;
pub use commands::evaluate;
/// Whether a plugin can be started in isolation here. The sandbox reports to the terminal.
pub fn check_isolation() -> Result<()> {
    isolate::check()
}
#[cfg(target_os = "linux")]
pub use isolate::sandbox_fault;
/// What an agent has to know to write an HTML app for a Vault.
pub fn app_guide() -> String {
    apps::guide()
}
#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod agents;
pub use vault::{Vault, state_home};
uniffi::setup_scaffolding!();

fn field<'a>(r: &'a Value, key: &str) -> Result<&'a str> {
    r[key]
        .as_str()
        .with_context(|| format!("入力がありません。{key}"))
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn execute(r: &Value) -> Result<Value> {
    let op = field(r, "op")?;
    match op {
        "attachmentTypes" => return Ok(json!(sanukite_transport::ATTACHMENT_TYPES)),
        "inspectInvite" => {
            let invite = sanukite_transport::Invite::parse(field(r, "invite")?)?;
            return Ok(json!({"origin": invite.origin()}));
        }
        "cancelSearch" => return index::cancel(r),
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
    if op == "parse" {
        return Ok(serde_json::to_value(markdown::parse_at(
            field(r, "text")?,
            r["path"].as_str(),
        ))?);
    }
    let v = Vault::open(r)?;
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if op.starts_with("agent") {
        return agents::dispatch(v, op, r);
    }
    match op {
        "command" | "proposals" | "appliedProposals" | "approve" | "reject" | "undo"
        | "install" | "grant" | "revoke" => v.proposals(op, r),
        "sync" | "watch" | "pair" | "status" | "syncDetails" | "syncPreview" | "approveSync"
        | "disconnect" | "conflicts" | "resolveConflict" | "providerPreset" | "oauthBegin"
        | "oauthComplete" | "refresh" | "officialConnect" => v.sync_ops(op, r),
        "index" | "backlinks" | "resolve" | "search" | "searchPage" | "aliases"
        | "renamePreview" | "linkCandidates" => v.index_ops(op, r),
        "sourceList" | "sourceRead" | "sourceSave" | "proposalTarget" | "appOpen" | "appStatus"
        | "appGrant" | "appRevoke" | "appPick" | "appMessage" => v.app_ops(op, r),
        _ => v.local_ops(op, r),
    }
}

#[uniffi::export]
pub fn call(request: String) -> String {
    match catch_unwind(|| -> Result<Value> { execute(&serde_json::from_str(&request)?) }) {
        Ok(Ok(data)) => json!({"ok":true,"data":data}),
        Ok(Err(error)) => {
            let mut reply = json!({"ok":false,"error":error.to_string()});
            if matches!(
                error.downcast_ref::<sanukite_transport::Error>(),
                Some(sanukite_transport::Error::Unauthorized)
            ) || matches!(
                error.downcast_ref::<sanukite_providers::Error>(),
                Some(sanukite_providers::Error::Unauthorized)
            ) {
                reply["code"] = json!("unauthorized");
            }
            reply
        }
        Err(_) => json!({"ok":false,"error":"処理が中断されました。下書きを確認してください"}),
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
