use anyhow::{Context, Result, bail, ensure};
use gtk::{
    Orientation::{Horizontal, Vertical},
    gdk, gio, glib,
    prelude::*,
};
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
mod commands;
mod connections;
mod editor;
mod managed;
mod oauth;
mod presentation;
mod review;
mod search;
mod sync_review;
mod webkit;
mod workspace;
use editor::*;
use presentation::*;
use workspace::*;

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.sanukite.Desktop")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(start);
    app.run_with_args(&["sanukite-desktop"])
}
