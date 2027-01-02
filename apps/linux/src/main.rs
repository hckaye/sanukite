use anyhow::{Context, Result, bail, ensure};
use gtk::{
    Orientation::{Horizontal, Vertical},
    gdk, gio, glib,
    prelude::*,
};
use sanukite::{i18n::t, tr};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

mod agents;
mod apps;
mod attach;
mod camera;
mod canvas;
mod commands;
mod connections;
mod counts;
mod editor;
mod embed;
mod explorer;
mod find;
mod focus;
mod folds;
mod format;
mod graph;
mod help;
mod history;
mod icons;
mod keys;
mod live;
mod look;
mod managed;
mod measure;
mod menus;
mod notice;
mod oauth;
mod open;
mod outline;
mod panels;
mod paste;
mod presentation;
mod properties;
mod reader;
mod review;
mod scroll;
mod search;
mod settings;
mod spelling;
mod sync_review;
mod tabs;
mod undo;
mod vaults;
mod webkit;
mod workspace;
use editor::*;
use icons::*;
use presentation::*;
use scroll::{Aim, Spot};
use workspace::*;

const IBUS_MODE: &str = "IBUS_ENABLE_SYNC_MODE";

// IBus 1.5.29 handles the keys of GTK 4 in a mode where its client library drops the notice
// that hides a composition. An engine that sends this notice when it commits, as Mozc does,
// leaves the text on screen as a composition, and the library commits it a second time when
// the keyboard leaves the field. The two releases before 1.5.29 used the mode numbered 2 for
// GTK 4, in which the notice arrives, and the releases after it handle the notice. So this
// one release is moved to that mode, unless the person has chosen a mode. Ubuntu 24.04 has
// the same source under the name of its second release candidate. The variable is set
// before any other thread exists.
fn prefer_ibus_mode() -> bool {
    let module = std::env::var_os("GTK_IM_MODULE");
    if std::env::var_os(IBUS_MODE).is_some() || module.is_some_and(|m| m != "ibus") {
        return false;
    }
    let version = std::process::Command::new("ibus")
        .arg("version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let affected = version.is_ok_and(|out| {
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .any(|word| word == "1.5.29" || word == "1.5.29-rc2")
    });
    if affected {
        unsafe { std::env::set_var(IBUS_MODE, "2") }
    }
    affected
}

fn main() -> glib::ExitCode {
    let preferred = Cell::new(prefer_ibus_mode());
    let app = gtk::Application::builder()
        .application_id("org.sanukite.Desktop")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        if preferred.take() {
            // The module of the input method reads the variable once, when GTK makes the
            // first context. The programs that this one starts are left with their own mode.
            let _ = gtk::IMMulticontext::new().preedit_string();
            unsafe { std::env::remove_var(IBUS_MODE) }
        }
        start(app)
    });
    app.run_with_args(&["sanukite-desktop"])
}
