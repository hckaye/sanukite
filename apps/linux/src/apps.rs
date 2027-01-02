// HTML apps of the Vault and their source files. Each one opens in a window of its own beside
// the notes: the page is drawn by WebKitGTK, the source is edited in a native editor, and the
// two switch in place. Scripts run only for a version the person granted in a native dialog,
// and only after this process has seen that the web view reaches nothing outside the page.
use super::*;
use base64::Engine;
use commands::message;
use gtk::glib::{gobject_ffi, translate::*};
use std::{
    ffi::{CStr, CString},
    net::{TcpListener, UdpSocket},
    ptr::{null, null_mut},
    rc::Weak,
};
use webkit::{Library, Raw, library};

const SCHEME: &str = "sanukite-app";
const SOURCE_TYPES: [&str; 6] = ["html", "htm", "css", "js", "mjs", "json"];
const MAX_MESSAGE: usize = 3_000_000;
const MISSING: &str = "HTML preview requires WebKitGTK 6.0 (libwebkitgtk-6.0.so.4).";
const LEAKY: &str = "Scripts disabled. WebKitGTK could not block network access.";

pub(crate) fn is_source(path: &str) -> bool {
    SOURCE_TYPES.contains(&kind_of(path).as_str())
}
fn is_entry(path: &str) -> bool {
    matches!(kind_of(path).as_str(), "html" | "htm")
}

#[derive(Deserialize, Clone)]
struct AppFile {
    path: String,
    size: u64,
}
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    session: String,
    entry: String,
    start: String,
    files: Vec<AppFile>,
    missing: Vec<String>,
    blocked: Vec<String>,
    scripts: bool,
    granted: bool,
    can_grant: bool,
    shim: String,
}
#[derive(Deserialize)]
struct Asset {
    #[serde(rename = "type")]
    kind: String,
    base64: String,
    policy: String,
    features: String,
}
#[derive(Default)]
struct Reply {
    kind: String,
    body: Vec<u8>,
    policy: String,
    features: String,
}
// A page of this process that tries to leave it, served under the policy of a granted app.
struct Probe {
    host: String,
    policy: String,
    features: String,
    result: Option<String>,
}
const PROBE_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><script>
(async () => {
  const query = new URLSearchParams(location.search), out = '127.0.0.1:' + query.get('tcp');
  const within = attempt => Promise.race([
    attempt.then(() => 'reached', () => 'blocked'),
    new Promise(done => setTimeout(() => done('silent'), 1200))
  ]);
  const tried = await Promise.all([
    within(fetch('http://' + out + '/fetch')),
    within(new Promise((ok, no) => { const i = new Image(); i.onload = ok; i.onerror = no; i.src = 'http://' + out + '/image'; })),
    within(new Promise((ok, no) => { const w = new WebSocket('ws://' + out + '/socket'); w.onopen = ok; w.onerror = no; }))
  ]);
  let rtc = 'absent';
  if (typeof RTCPeerConnection !== 'undefined') {
    rtc = 'present';
    try {
      const peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:' + query.get('udp') }] });
      peer.createDataChannel('probe');
      await peer.setLocalDescription(await peer.createOffer());
    } catch (_) {}
  }
  window.webkit.messageHandlers.sanukite.postMessage({ probe: tried.join(','), rtc });
})();
</script>"#;

struct Shared {
    context: glib::Object,
    session: glib::Object,
}
thread_local! {
    static SHARED: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
    // The request handler of the scheme finds the window of a request through its web view.
    static VIEWS: RefCell<Vec<(usize, Weak<Sheet>)>> = const { RefCell::new(Vec::new()) };
    static ISOLATED: Cell<Option<bool>> = const { Cell::new(None) };
}

fn text(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}
unsafe fn owned(value: *const std::ffi::c_char) -> String {
    if value.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned()
    }
}
fn raw(object: &impl IsA<glib::Object>) -> Raw {
    let object: &glib::Object = object.as_ref();
    object.as_ptr().cast()
}

// One web context and one ephemeral network session for every page of this process. A page can
// only load what the request handler answers from the snapshot. Whatever else the engine
// tries goes to a proxy address where nothing listens: port 9 (discard) refuses connections
// on a normal installation.
// Why bubblewrap cannot start the web processes of WebKitGTK, if it cannot. Asked once: an
// AppArmor profile is attached when the program starts.
fn sandbox_fault() -> Option<&'static str> {
    static FAULT: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *FAULT.get_or_init(sanukite::sandbox_fault)
}

fn shared(lib: &'static Library) -> Rc<Shared> {
    SHARED.with_borrow_mut(|slot| {
        slot.get_or_insert_with(|| unsafe {
            guard_frames();
            let context: glib::Object =
                from_glib_full((lib.webkit_web_context_new)().cast::<gobject_ffi::GObject>());
            let scheme = text(SCHEME);
            (lib.webkit_web_context_register_uri_scheme)(
                raw(&context),
                scheme.as_ptr(),
                serve,
                null_mut(),
                null_mut(),
            );
            (lib.webkit_security_manager_register_uri_scheme_as_secure)(
                (lib.webkit_web_context_get_security_manager)(raw(&context)),
                scheme.as_ptr(),
            );
            let session: glib::Object = from_glib_full(
                (lib.webkit_network_session_new_ephemeral)().cast::<gobject_ffi::GObject>(),
            );
            let proxy =
                (lib.webkit_network_proxy_settings_new)(c"http://127.0.0.1:9".as_ptr(), null());
            (lib.webkit_network_session_set_proxy_settings)(
                raw(&session),
                webkit::PROXY_CUSTOM,
                proxy,
            );
            (lib.webkit_network_proxy_settings_free)(proxy);
            session.connect_local("download-started", false, move |values| {
                if let Some(download) = values
                    .get(1)
                    .and_then(|value| value.get::<glib::Object>().ok())
                {
                    (lib.webkit_download_cancel)(raw(&download));
                }
                None
            });
            Rc::new(Shared { context, session })
        })
        .clone()
    })
}

// WebKitGTK changes the GL context of this thread without telling GDK. GDK then believes its
// own context is still current, GTK draws the next frame without it, and the GL renderer of
// GTK 4.8 aborts on a texture it could not create. On Debian 12 with Mesa llvmpipe this ended
// the client at 8 of 28 first displays of a page. From the first web view on, GDK forgets its
// context before every frame of every window, and so makes it current again.
fn guard_frames() {
    fn guard(window: &gtk::Window) {
        let hook = |window: &gtk::Window| {
            if let Some(clock) = window.frame_clock() {
                clock.connect_before_paint(|_| gtk::gdk::GLContext::clear_current());
            }
        };
        if window.is_realized() {
            hook(window);
        }
        // A window that is realized again has a new frame clock.
        window.connect_realize(hook);
    }
    let windows = gtk::Window::toplevels();
    for index in 0..windows.n_items() {
        if let Some(window) = windows.item(index).and_downcast::<gtk::Window>() {
            guard(&window);
        }
    }
    windows.connect_items_changed(|windows, position, _, added| {
        for index in position..position + added {
            if let Some(window) = windows.item(index).and_downcast::<gtk::Window>() {
                guard(&window);
            }
        }
    });
}

// Called by WebKit on the main thread for every request to the scheme.
unsafe extern "C" fn serve(request: Raw, _data: Raw) {
    let Some(lib) = library() else { return };
    // The request stays alive until the core has answered.
    let request: glib::Object = unsafe { from_glib_none(request.cast::<gobject_ffi::GObject>()) };
    let (uri, method, view) = unsafe {
        (
            owned((lib.webkit_uri_scheme_request_get_uri)(raw(&request))),
            owned((lib.webkit_uri_scheme_request_get_http_method)(raw(
                &request,
            ))),
            (lib.webkit_uri_scheme_request_get_web_view)(raw(&request)) as usize,
        )
    };
    let sheet = VIEWS.with_borrow(|views| {
        views
            .iter()
            .find(|(known, _)| *known == view)
            .and_then(|(_, sheet)| sheet.upgrade())
    });
    glib::spawn_future_local(async move {
        let reply = match sheet {
            Some(sheet) => sheet.asset(&uri, &method).await,
            None => None,
        };
        respond(lib, &request, reply);
    });
}
// Every request gets an answer here. Anything the core refuses is an empty 404.
fn respond(lib: &Library, request: &glib::Object, reply: Option<Reply>) {
    let (status, reason, reply) = match reply {
        Some(reply) => (200, c"OK", reply),
        None => (404, c"Not Found", Reply::default()),
    };
    let length = reply.body.len() as i64;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(reply.body));
    let kind = text(if reply.kind.is_empty() {
        "text/plain"
    } else {
        &reply.kind
    });
    unsafe {
        let response = (lib.webkit_uri_scheme_response_new)(raw(&stream), length);
        (lib.webkit_uri_scheme_response_set_status)(response, status, reason.as_ptr());
        (lib.webkit_uri_scheme_response_set_content_type)(response, kind.as_ptr());
        let headers = (lib.soup_message_headers_new)(webkit::HEADERS_RESPONSE);
        for (name, value) in [
            // WebKit checks a style sheet or a script under nosniff against this header, not
            // against the content type of the response: without it both are dropped.
            (c"Content-Type", kind.to_str().unwrap_or_default()),
            (c"Content-Security-Policy", reply.policy.as_str()),
            (c"Permissions-Policy", reply.features.as_str()),
            (c"X-Content-Type-Options", "nosniff"),
            (c"Referrer-Policy", "no-referrer"),
            (c"Cache-Control", "no-store"),
        ] {
            if !value.is_empty() {
                (lib.soup_message_headers_append)(headers, name.as_ptr(), text(value).as_ptr());
            }
        }
        // The response takes the headers.
        (lib.webkit_uri_scheme_response_set_http_headers)(response, headers);
        (lib.webkit_uri_scheme_request_finish_with_response)(raw(request), response);
        gobject_ffi::g_object_unref(response.cast());
    }
}

pub(crate) struct Sheet {
    ui: Ui,
    root: PathBuf,
    win: gtk::Window,
    // The page this window displays. A CSS, JavaScript or JSON file opens without one.
    entry: Option<String>,
    // The file in the source editor.
    file: RefCell<Page>,
    buffer: sourceview5::Buffer,
    editor: sourceview5::View,
    stack: gtk::Stack,
    surface: gtk::Box,
    files: gtk::ComboBoxText,
    hint: gtk::Label,
    banner: gtk::Label,
    run: gtk::Button,
    stop: gtk::Button,
    note: gtk::Button,
    revoke: gtk::Button,
    history: gtk::Button,
    toggle: gtk::Button,
    save: gtk::Button,
    app: RefCell<Option<AppInfo>>,
    view: RefCell<Option<gtk::Widget>>,
    host: RefCell<String>,
    /// How often the person closed the list that the page asked for, one after the other.
    refused: Cell<u8>,
    probe: RefCell<Option<Probe>>,
    failure: RefCell<Option<String>>,
    waiting: RefCell<Vec<String>>,
    ticket: Cell<u64>,
    filling: Cell<bool>,
    dirty: Cell<bool>,
    starting: Cell<bool>,
    running: Cell<bool>,
    leaky: Cell<bool>,
    checking: Cell<bool>,
    saving: Cell<bool>,
    closed: Cell<bool>,
}

impl Sheet {
    fn new(ui: &Ui, page: Page) -> Rc<Self> {
        let name = Path::new(&page.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let win = gtk::Window::builder()
            .title(format!("{name}  ·  Sanukite"))
            .default_width(980)
            .default_height(700)
            .build();
        let layout = gtk::Box::new(Vertical, 0);
        let bar = gtk::Box::new(Horizontal, 4);
        bar.add_css_class("toolbar");
        let files = choice(t("File to edit"));
        let hint = caption("");
        hint.set_hexpand(true);
        let run = button(t("Run this version…"), t("Run JavaScript   Ctrl+R"));
        let stop = button(t("Stop"), t("Stop scripts and reload"));
        let note = button(t("Choose a note"), t("Share a note with this app"));
        let revoke = button(
            t("Revoke permission"),
            t("Revoke permission to run this version"),
        );
        let history = button(t("History"), t("Show older versions"));
        let toggle = button(t("Source"), t("Toggle source view   Ctrl+E"));
        let save = button(t("Save"), t("Save source   Ctrl+S"));
        bar.append(&files);
        bar.append(&hint);
        for b in [&run, &stop, &note, &revoke, &history, &save, &toggle] {
            bar.append(b);
        }
        layout.append(&bar);
        let banner = caption("");
        // A reason why the page cannot be displayed is longer than one line of a narrow window.
        banner.set_wrap(true);
        banner.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        banner.set_lines(3);
        banner.set_visible(false);
        banner.add_css_class("banner");
        layout.append(&banner);
        let surface = gtk::Box::new(Vertical, 0);
        let buffer = sourceview5::Buffer::new(None);
        buffer.set_style_scheme(ui.text().style_scheme().as_ref());
        buffer.set_implicit_trailing_newline(false);
        let editor = named(sourceview5::View::with_buffer(&buffer), t("Source"));
        editor.set_monospace(true);
        editor.add_css_class("source-document");
        editor.set_show_line_numbers(true);
        editor.set_auto_indent(true);
        editor.set_left_margin(8);
        editor.set_top_margin(8);
        editor.set_bottom_margin(60);
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.add_named(&surface, Some("display"));
        stack.add_named(
            &gtk::ScrolledWindow::builder().child(&editor).build(),
            Some("source"),
        );
        layout.append(&stack);
        win.set_child(Some(&layout));
        let sheet = Rc::new(Self {
            ui: ui.clone(),
            root: ui.root(),
            win,
            entry: is_entry(&page.path).then(|| page.path.clone()),
            file: Default::default(),
            buffer,
            editor,
            stack,
            surface,
            files,
            hint,
            banner,
            run,
            stop,
            note,
            revoke,
            history,
            toggle,
            save,
            app: Default::default(),
            view: Default::default(),
            host: Default::default(),
            refused: Default::default(),
            probe: Default::default(),
            failure: Default::default(),
            waiting: Default::default(),
            ticket: Default::default(),
            filling: Default::default(),
            dirty: Default::default(),
            starting: Default::default(),
            running: Default::default(),
            leaky: Default::default(),
            checking: Default::default(),
            saving: Default::default(),
            closed: Default::default(),
        });
        sheet.fill(page);
        sheet.wire();
        sheet
    }

    fn wire(self: &Rc<Self>) {
        let on = |button: &gtk::Button, action: fn(Rc<Sheet>) -> std::pin::Pin<Box<dyn Future<Output = Result<()>>>>| {
            let sheet = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(sheet) = sheet.upgrade() {
                    sheet.act(action);
                }
            });
        };
        on(&self.run, |s| Box::pin(async move { s.grant().await }));
        on(&self.stop, |s| Box::pin(async move { s.show(false).await }));
        on(&self.note, |s| Box::pin(async move { s.send_note().await }));
        on(&self.revoke, |s| {
            Box::pin(async move { s.withdraw().await })
        });
        on(&self.history, |s| {
            Box::pin(async move { s.restore().await })
        });
        on(&self.toggle, |s| Box::pin(async move { s.switch().await }));
        on(&self.save, |s| Box::pin(async move { s.store().await }));

        let sheet = Rc::downgrade(self);
        self.buffer.connect_changed(move |buffer| {
            let Some(sheet) = sheet.upgrade() else { return };
            if sheet.filling.get() {
                return;
            }
            let now = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
            sheet.dirty.set(now.as_str() != sheet.file.borrow().text);
            sheet.update();
        });
        let sheet = Rc::downgrade(self);
        self.files.connect_changed(move |files| {
            let (Some(sheet), Some(path)) = (sheet.upgrade(), files.active_id()) else {
                return;
            };
            if !sheet.filling.get() && sheet.file.borrow().path != path.as_str() {
                sheet.act(move |s| async move { s.edit(path.to_string()).await });
            }
        });
        let keys = gtk::ShortcutController::new();
        // Before the editor or the page sees the key.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (accelerator, action) in [
            ("<Control>s", 0),
            ("<Control>e", 1),
            ("<Control>r", 2),
            ("<Control>w", 3),
        ] {
            let sheet = Rc::downgrade(self);
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(accelerator),
                Some(gtk::CallbackAction::new(move |_, _| {
                    if let Some(sheet) = sheet.upgrade() {
                        match action {
                            0 => sheet.act(|s| async move { s.store().await }),
                            1 => sheet.act(|s| async move { s.switch().await }),
                            // Only while the button is offered.
                            2 if sheet.run.is_visible() => {
                                sheet.act(|s| async move { s.grant().await })
                            }
                            2 => {}
                            _ => sheet.win.close(),
                        }
                    }
                    glib::Propagation::Stop
                })),
            ));
        }
        self.win.add_controller(keys);
        let sheet = Rc::downgrade(self);
        self.win.connect_close_request(move |_| {
            let Some(sheet) = sheet.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !sheet.closed.get() {
                sheet.act(|s| async move {
                    if s.settle().await? {
                        s.close().await;
                    }
                    Ok(())
                });
            }
            glib::Propagation::Stop
        });
        let sheet = Rc::downgrade(self);
        self.win.connect_is_active_notify(move |win| {
            if let Some(sheet) = sheet.upgrade()
                && win.is_active()
            {
                sheet.watch();
            }
        });
        // A running page stops soon after its code changes, whoever changed it.
        let sheet = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(2), move || {
            let Some(sheet) = sheet.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if sheet.closed.get() {
                return glib::ControlFlow::Break;
            }
            if sheet.running.get() {
                sheet.watch();
            }
            glib::ControlFlow::Continue
        });
    }

    fn act<F>(self: &Rc<Self>, run: impl FnOnce(Rc<Sheet>) -> F + 'static)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        let sheet = self.clone();
        glib::spawn_future_local(async move {
            if sheet.closed.get() {
                return;
            }
            if let Err(error) = run(sheet.clone()).await {
                sheet.say(&error.to_string());
            }
        });
    }
    fn say(&self, message: &str) {
        self.banner.set_text(message);
        self.banner.set_tooltip_text(Some(message));
        self.banner.set_visible(!message.is_empty());
    }
    fn shows(&self, path: &str) -> bool {
        self.entry.as_deref() == Some(path) || self.file.borrow().path == path
    }
    fn source_shown(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("source")
    }
    fn contents(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
    }
    async fn call(&self, operation: &str, args: Value) -> Result<Value> {
        ensure!(self.ui.root() == self.root, t("Vault changed."));
        self.ui.call(operation, args).await
    }

    fn fill(&self, page: Page) {
        self.filling.set(true);
        let language =
            sourceview5::LanguageManager::default().guess_language(Some(&page.path), None);
        self.buffer.set_language(language.as_ref());
        self.buffer.set_enable_undo(false);
        self.buffer.set_text(&page.text);
        self.buffer.set_enable_undo(true);
        self.buffer.place_cursor(&self.buffer.start_iter());
        self.dirty.set(false);
        *self.file.borrow_mut() = page;
        self.filling.set(false);
        self.update();
    }
    fn list_files(&self, app: &AppInfo) {
        self.filling.set(true);
        self.files.remove_all();
        // The core names the files of a page from the folder of the page.
        let folder = app
            .entry
            .rfind('/')
            .map(|end| &app.entry[..=end])
            .unwrap_or_default();
        for file in app.files.iter().filter(|file| is_source(&file.path)) {
            self.files
                .append(Some(&format!("{folder}{}", file.path)), &file.path);
        }
        self.files.set_active_id(Some(&self.file.borrow().path));
        self.filling.set(false);
    }

    fn update(&self) {
        let source = self.entry.is_none() || self.source_shown();
        let app = self.app.borrow();
        let ready = !source && !self.starting.get() && self.view.borrow().is_some();
        let can_run = app.as_ref().is_some_and(|app| app.scripts && app.can_grant);
        let granted = app.as_ref().is_some_and(|app| app.granted);
        self.files.set_visible(
            source
                && app
                    .as_ref()
                    .is_some_and(|app| app.files.iter().filter(|f| is_source(&f.path)).count() > 1),
        );
        self.run
            .set_visible(ready && can_run && !self.running.get() && !self.leaky.get());
        self.run.set_label(if granted {
            t("Resume")
        } else {
            t("Run this version…")
        });
        self.stop.set_visible(ready && self.running.get());
        self.note.set_visible(ready && self.running.get());
        self.revoke
            .set_visible(ready && granted && !self.running.get());
        self.history.set_visible(source);
        self.save.set_visible(source);
        self.save.set_sensitive(self.dirty.get());
        self.toggle.set_visible(self.entry.is_some());
        self.toggle
            .set_label(if source { t("Preview") } else { t("Source") });
        let path = self.file.borrow().path.clone();
        let hint = if source {
            if self.dirty.get() {
                tr!("{0} · Unsaved", path)
            } else {
                path
            }
        } else if let Some(failure) = self.failure.borrow().as_ref() {
            failure.clone()
        } else if self.starting.get() || app.is_none() {
            t("Loading…").into()
        } else {
            let app = app.as_ref().unwrap();
            let skipped = app.missing.len() + app.blocked.len();
            let extra = if skipped > 0 {
                tr!(" · Skipped references: {0}", skipped)
            } else {
                String::new()
            };
            let state = if self.running.get() {
                t("Running")
            } else if self.leaky.get() {
                t(LEAKY)
            } else if !app.scripts {
                ""
            } else if !app.can_grant {
                t("Scripts disabled")
            } else {
                t("Scripts paused")
            };
            if state.is_empty() {
                extra.trim_start_matches([' ', '·']).into()
            } else {
                format!("{state}{extra}")
            }
        };
        self.hint.set_text(&hint);
        self.hint.set_tooltip_text(Some(&hint));
    }
    fn show_source(&self) {
        self.stack.set_visible_child_name("source");
        self.update();
        self.editor.grab_focus();
    }
    // The page cannot be displayed on this machine: its source stays, with the reason above it.
    fn unavailable(&self, reason: &str) {
        self.failure.replace(Some(reason.into()));
        self.show_source();
        self.say(reason);
    }

    // Reads the files of the page again and displays them. Only a version that is already
    // granted starts with its scripts.
    async fn start(self: &Rc<Self>, notice: Option<&str>) -> Result<()> {
        let Some(entry) = self.entry.clone() else {
            return Ok(());
        };
        let ticket = self.ticket.get() + 1;
        self.ticket.set(ticket);
        self.stop_view();
        self.starting.set(true);
        self.failure.take();
        self.update();
        if let Some(old) = self.app.take() {
            let _ = self.call("appClose", json!({"session":old.session})).await;
        }
        let opened = self.call("appOpen", json!({"path":entry})).await;
        if ticket != self.ticket.get() || self.closed.get() {
            return Ok(());
        }
        self.starting.set(false);
        let app: AppInfo = match opened.and_then(|value| Ok(serde_json::from_value(value)?)) {
            Ok(app) => app,
            Err(error) => {
                self.failure.replace(Some(error.to_string()));
                self.show_source();
                return Ok(());
            }
        };
        self.list_files(&app);
        let run = app.granted;
        self.app.replace(Some(app));
        self.show(run).await?;
        if let Some(notice) = notice {
            self.say(notice);
        }
        Ok(())
    }

    fn stop_view(&self) {
        self.running.set(false);
        self.waiting.borrow_mut().clear();
        self.probe.take();
        let Some(view) = self.view.take() else { return };
        let address = raw(&view) as usize;
        VIEWS.with_borrow_mut(|views| {
            views.retain(|(known, sheet)| *known != address && sheet.strong_count() > 0)
        });
        if let Some(lib) = library() {
            unsafe { (lib.webkit_web_view_terminate_web_process)(raw(&view)) };
        }
        self.surface.remove(&view);
    }

    fn address(&self, path: &str, query: Option<&str>) -> Result<url::Url> {
        let mut address = url::Url::parse(&format!("{SCHEME}://{}/", self.host.borrow()))?;
        address
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!(t("Could not create the page URL.")))?
            .clear()
            .extend(path.split('/'));
        address.set_query(query);
        Ok(address)
    }

    // A new web view for every display: nothing of a stopped page stays in memory.
    async fn show(self: &Rc<Self>, run: bool) -> Result<()> {
        let ticket = self.ticket.get() + 1;
        self.ticket.set(ticket);
        self.stop_view();
        self.say("");
        let Some(app) = self.app.borrow().clone() else {
            return Ok(());
        };
        let Some(lib) = library() else {
            self.unavailable(t(MISSING));
            return Ok(());
        };
        // WebKitGTK ends the whole program when bubblewrap cannot start a web process.
        if let Some(fault) = sandbox_fault() {
            self.unavailable(&tr!("HTML preview failed. {0}", fault));
            return Ok(());
        }
        let mut run = run && app.scripts && app.can_grant && app.granted;
        let policy = |fixed: bool| {
            let request = json!({"session":app.session,"path":app.start,"static":fixed});
            async move {
                let asset: Asset = serde_json::from_value(self.call("appAsset", request).await?)?;
                anyhow::Ok((asset.policy, asset.features))
            }
        };
        let mut rules = policy(!run).await?;
        if ticket != self.ticket.get() || self.closed.get() {
            return Ok(());
        }
        self.host.replace(random_host());
        self.stack.set_visible_child_name("display");
        if run && !self.isolated(lib, &rules, ticket).await {
            if ticket != self.ticket.get() || self.closed.get() {
                return Ok(());
            }
            self.leaky.set(true);
            run = false;
            rules = policy(true).await?;
        }
        if ticket != self.ticket.get() || self.closed.get() {
            return Ok(());
        }
        let view = self.web_view(lib, &rules.0, run, &app.shim)?;
        self.running.set(run);
        self.view.replace(Some(view.clone()));
        self.update();
        let start = text(self.address(&app.start, None)?.as_str());
        unsafe { (lib.webkit_web_view_load_uri)(raw(&view), start.as_ptr()) };
        Ok(())
    }

    // The engine updates with the system. Whatever a version does with the settings of
    // web_view(), scripts start only after a page under the same settings has tried to reach
    // two sockets of this process and has reported that it could not.
    async fn isolated(
        self: &Rc<Self>,
        lib: &'static Library,
        rules: &(String, String),
        ticket: u64,
    ) -> bool {
        if let Some(known) = ISOLATED.get() {
            return known;
        }
        let (Ok(listener), Ok(datagrams)) = (
            TcpListener::bind("127.0.0.1:0"),
            UdpSocket::bind("127.0.0.1:0"),
        ) else {
            return false;
        };
        let (Ok(tcp), Ok(udp)) = (listener.local_addr(), datagrams.local_addr()) else {
            return false;
        };
        if listener.set_nonblocking(true).is_err() || datagrams.set_nonblocking(true).is_err() {
            return false;
        }
        self.probe.replace(Some(Probe {
            host: self.host.borrow().clone(),
            policy: rules.0.clone(),
            features: rules.1.clone(),
            result: None,
        }));
        let Ok(view) = self.web_view(lib, &rules.0, true, "") else {
            self.probe.take();
            return false;
        };
        let query = format!("tcp={}&udp={}", tcp.port(), udp.port());
        if let Ok(address) = self.address("probe", Some(&query)) {
            let address = text(address.as_str());
            unsafe { (lib.webkit_web_view_load_uri)(raw(&view), address.as_ptr()) };
        }
        let mut report = None;
        for _ in 0..125 {
            glib::timeout_future(Duration::from_millis(40)).await;
            if ticket != self.ticket.get() || self.closed.get() {
                break;
            }
            report = self
                .probe
                .borrow_mut()
                .as_mut()
                .and_then(|probe| probe.result.take());
            if report.is_some() {
                break;
            }
        }
        // A request sent before the report would be here by now.
        if report.is_some() {
            glib::timeout_future(Duration::from_millis(200)).await;
        }
        let silent = matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
            && matches!(datagrams.recv_from(&mut [0; 16]), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock);
        let address = raw(&view) as usize;
        VIEWS.with_borrow_mut(|views| views.retain(|(known, _)| *known != address));
        unsafe { (lib.webkit_web_view_terminate_web_process)(raw(&view)) };
        self.surface.remove(&view);
        if ticket != self.ticket.get() || self.closed.get() {
            // A later display took over, with a probe of its own.
            return false;
        }
        self.probe.take();
        let Some(report) = report.and_then(|report| serde_json::from_str::<Value>(&report).ok())
        else {
            // Interrupted or unanswered: nothing is known yet.
            return false;
        };
        let attempts = report["probe"].as_str().unwrap_or_default();
        let known = silent
            && attempts.split(',').count() == 3
            && attempts
                .split(',')
                .all(|one| matches!(one, "blocked" | "silent"))
            && report["rtc"] == "absent";
        ISOLATED.set(Some(known));
        known
    }

    fn web_view(
        self: &Rc<Self>,
        lib: &'static Library,
        policy: &str,
        run: bool,
        shim: &str,
    ) -> Result<gtk::Widget> {
        let shared = shared(lib);
        let settings: glib::Object =
            unsafe { from_glib_full((lib.webkit_settings_new)().cast::<gobject_ffi::GObject>()) };
        for (name, value) in [
            ("enable-javascript", run),
            ("enable-javascript-markup", run),
            ("enable-webrtc", false),
            ("enable-media-stream", false),
            ("enable-dns-prefetching", false),
            ("enable-hyperlink-auditing", false),
            ("enable-developer-extras", false),
            ("enable-page-cache", false),
            ("enable-fullscreen", false),
            ("enable-back-forward-navigation-gestures", false),
            ("enable-write-console-messages-to-stdout", false),
            ("javascript-can-open-windows-automatically", false),
            ("javascript-can-access-clipboard", false),
            ("allow-modal-dialogs", false),
        ] {
            // WebKitGTK ignores a property it has deprecated and warns about each attempt to
            // set it. From 2.50 that covers DNS prefetching, which is off, and the pings of
            // links, which the policy of the page and the proxy stop.
            if settings
                .find_property(name)
                .is_some_and(|property| !property.flags().contains(glib::ParamFlags::DEPRECATED))
            {
                settings.set_property(name, value);
            }
        }
        let manager: glib::Object = unsafe {
            from_glib_full((lib.webkit_user_content_manager_new)().cast::<gobject_ffi::GObject>())
        };
        let view =
            glib::Object::builder_with_type(unsafe { from_glib((lib.webkit_web_view_get_type)()) })
                .property("web-context", shared.context.to_value())
                .property("network-session", shared.session.to_value())
                .property("user-content-manager", manager.to_value())
                .property("settings", settings.to_value())
                // The policy of the page as part of the view, beside the header of every response.
                .property("default-content-security-policy", policy)
                .build()
                .downcast::<gtk::Widget>()
                .map_err(|_| anyhow::anyhow!(t("Could not create a WebKitGTK view.")))?;
        let address = raw(&view) as usize;
        if run {
            let registered = unsafe {
                (lib.webkit_user_content_manager_register_script_message_handler)(
                    raw(&manager),
                    c"sanukite".as_ptr(),
                    null(),
                )
            };
            ensure!(registered != 0, t("Could not connect to the page."));
            if !shim.is_empty() {
                let source = text(shim);
                unsafe {
                    let script = (lib.webkit_user_script_new)(
                        source.as_ptr(),
                        webkit::TOP_FRAME,
                        webkit::DOCUMENT_START,
                        null(),
                        null(),
                    );
                    (lib.webkit_user_content_manager_add_script)(raw(&manager), script);
                    (lib.webkit_user_script_unref)(script);
                }
            }
            let sheet = Rc::downgrade(self);
            manager.connect_local("script-message-received::sanukite", false, move |values| {
                let value = values.get(1)?.get::<glib::Object>().ok()?;
                let message = unsafe {
                    let json = (lib.jsc_value_to_json)(raw(&value), 0);
                    let message = owned(json);
                    glib::ffi::g_free(json.cast());
                    message
                };
                if let Some(sheet) = sheet.upgrade() {
                    sheet.receive(message, address);
                }
                None
            });
        }
        // Navigation stays inside this display. A new window, a download and a frame of another
        // site never start.
        let origin = format!("{SCHEME}://{}/", self.host.borrow());
        view.connect_local("decide-policy", false, move |values| {
            // A signal with a result must always return one.
            let (Some(decision), Some(kind)) = (
                values
                    .get(1)
                    .and_then(|value| value.get::<glib::Object>().ok()),
                values.get(2),
            ) else {
                return Some(true.to_value());
            };
            let kind = unsafe { gobject_ffi::g_value_get_enum(kind.to_glib_none().0) };
            let target = unsafe {
                let request = match kind {
                    webkit::POLICY_NAVIGATION => (lib.webkit_navigation_action_get_request)((lib
                        .webkit_navigation_policy_decision_get_navigation_action)(
                        raw(&decision),
                    )),
                    webkit::POLICY_RESPONSE => {
                        (lib.webkit_response_policy_decision_get_request)(raw(&decision))
                    }
                    _ => null_mut(),
                };
                if request.is_null() {
                    String::new()
                } else {
                    owned((lib.webkit_uri_request_get_uri)(request))
                }
            };
            unsafe {
                if target.starts_with(&origin) {
                    (lib.webkit_policy_decision_use)(raw(&decision));
                } else {
                    (lib.webkit_policy_decision_ignore)(raw(&decision));
                }
            }
            Some(true.to_value())
        });
        view.connect_local("permission-request", false, move |values| {
            if let Some(request) = values
                .get(1)
                .and_then(|value| value.get::<glib::Object>().ok())
            {
                unsafe { (lib.webkit_permission_request_deny)(raw(&request)) };
            }
            Some(true.to_value())
        });
        view.connect_local("run-file-chooser", false, move |values| {
            if let Some(request) = values
                .get(1)
                .and_then(|value| value.get::<glib::Object>().ok())
            {
                unsafe { (lib.webkit_file_chooser_request_cancel)(raw(&request)) };
            }
            Some(true.to_value())
        });
        // Handled here means that WebKit shows nothing of its own.
        for signal in [
            "context-menu",
            "script-dialog",
            "show-notification",
            "enter-fullscreen",
            "print",
            "load-failed",
        ] {
            view.connect_local(signal, false, |_| Some(true.to_value()));
        }
        let sheet = Rc::downgrade(self);
        view.connect_local("web-process-terminated", false, move |_| {
            if let Some(sheet) = sheet.upgrade()
                && sheet
                    .view
                    .borrow()
                    .as_ref()
                    .is_some_and(|view| raw(view) as usize == address)
            {
                sheet.act(|s| async move {
                    s.show(false).await?;
                    s.say(t(
                        "The page stopped responding and reloaded without scripts.",
                    ));
                    Ok(())
                });
            }
            None
        });
        view.set_hexpand(true);
        view.set_vexpand(true);
        VIEWS.with_borrow_mut(|views| views.push((address, Rc::downgrade(self))));
        self.surface.append(&view);
        // The process of the page offers its text to a screen reader, and GTK 4.14 joins that to
        // the window only if it has prepared the page view for a screen reader by then. It does
        // so when this property changes.
        let focusable = view.is_focusable();
        view.set_focusable(!focusable);
        view.set_focusable(focusable);
        Ok(view)
    }

    // Answers a request of a web view of this window from the snapshot of the core.
    async fn asset(self: &Rc<Self>, uri: &str, method: &str) -> Option<Reply> {
        let address = url::Url::parse(uri).ok()?;
        if method != "GET" || address.scheme() != SCHEME {
            return None;
        }
        let host = address.host_str()?.to_owned();
        if let Some(probe) = self.probe.borrow().as_ref() {
            return (host == probe.host && address.path() == "/probe").then(|| Reply {
                kind: "text/html; charset=utf-8".into(),
                body: PROBE_PAGE.into(),
                policy: probe.policy.clone(),
                features: probe.features.clone(),
            });
        }
        if host != *self.host.borrow() {
            return None;
        }
        let session = self.app.borrow().as_ref()?.session.clone();
        let request = json!({"session":session,"path":address.path(),"static":!self.running.get()});
        let asset: Asset =
            serde_json::from_value(self.call("appAsset", request).await.ok()?).ok()?;
        Some(Reply {
            body: base64::engine::general_purpose::STANDARD
                .decode(asset.base64)
                .ok()?,
            kind: asset.kind,
            policy: asset.policy,
            features: asset.features,
        })
    }

    // A message of the page. Only the three calls of the note bridge are answered.
    fn receive(self: &Rc<Self>, message: String, view: usize) {
        if message.len() > MAX_MESSAGE {
            return;
        }
        if let Some(probe) = self.probe.borrow_mut().as_mut() {
            probe.result = Some(message);
            return;
        }
        if !self.running.get()
            || !self
                .view
                .borrow()
                .as_ref()
                .is_some_and(|known| raw(known) as usize == view)
        {
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(&message) else {
            return;
        };
        let seq = message["seq"].clone();
        if !seq.is_number() {
            return;
        }
        self.act(move |sheet| async move {
            let reply = match sheet.answer(&message).await {
                Ok(data) => json!({"seq":seq,"ok":true,"data":data}),
                Err(error) => json!({"seq":seq,"ok":false,"error":error.to_string()}),
            };
            sheet.post(&reply);
            Ok(())
        });
    }
    async fn answer(self: &Rc<Self>, message: &Value) -> Result<Value> {
        let session = self
            .app
            .borrow()
            .as_ref()
            .map(|app| app.session.clone())
            .context(t("Reopen the app."))?;
        if message["call"] == "pickNote" {
            // A page that asks again and again must not keep the person in the list.
            ensure!(self.refused.get() < 2, t("No note selected."));
            let note = self.choose_note().await?;
            self.refused
                .set(if note.is_some() { 0 } else { self.refused.get() + 1 });
            return note.context(t("No note selected."));
        }
        let mut result = self
            .call("appMessage", json!({"session":session,"message":message}))
            .await?;
        let proposal = result["proposal"].take();
        if proposal.is_object() {
            self.proposed(proposal);
        }
        Ok(result["reply"].take())
    }
    fn post(&self, message: &Value) {
        let (Some(view), Some(lib)) = (self.view.borrow().clone(), library()) else {
            return;
        };
        if !self.running.get() {
            return;
        }
        let script = text(&format!("window.__sanukiteReceive({message})"));
        unsafe {
            (lib.webkit_web_view_evaluate_javascript)(
                raw(&view),
                script.as_ptr(),
                -1,
                null(),
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
    }
    // The note a page may read is chosen here, in a native list, and nowhere else.
    async fn choose_note(self: &Rc<Self>) -> Result<Option<Value>> {
        let Some(app) = self.app.borrow().clone() else {
            return Ok(None);
        };
        let notes = self.ui.filenames.borrow().clone();
        let title = tr!("Share a note with “{0}”", app.entry);
        let Some(index) = self.ui.pick_in(&self.win, &title, notes.clone()).await else {
            return Ok(None);
        };
        if !self.running.get()
            || self.app.borrow().as_ref().map(|now| &now.session) != Some(&app.session)
        {
            return Ok(None);
        }
        Ok(Some(
            self.call(
                "appPick",
                json!({"session":app.session,"path":notes[index]}),
            )
            .await?,
        ))
    }
    async fn send_note(self: &Rc<Self>) -> Result<()> {
        self.refused.set(0);
        if let Some(note) = self.choose_note().await? {
            self.post(&json!({"event":"note","id":note["id"],"name":note["name"]}));
        }
        Ok(())
    }
    // A page asked for a change. Nothing is written before the review every proposal goes through.
    fn proposed(self: &Rc<Self>, proposal: Value) {
        if let Some(id) = proposal["id"].as_str() {
            self.waiting.borrow_mut().push(id.to_owned());
        }
        let ui = self.ui.clone();
        if ui.busy.get() || ui.composing.get() {
            self.say(t("New changes pending review."));
            return;
        }
        ui.win.present();
        ui.lock_editor(false, move |ui| async move {
            ui.review_changes(false, Some(proposal)).await
        });
    }
    // Tells the page what became of its proposals after a review.
    async fn notify(self: &Rc<Self>) -> Result<()> {
        if self.waiting.borrow().is_empty() || !self.running.get() {
            return Ok(());
        }
        let pending = self.call("proposals", json!({})).await?;
        let applied = self.call("appliedProposals", json!({})).await?;
        let listed = |list: &Value, id: &str| {
            list.as_array()
                .into_iter()
                .flatten()
                .find(|item| item["id"] == id)
                .cloned()
        };
        let waiting = self.waiting.borrow().clone();
        for id in waiting {
            if listed(&pending, &id).is_some() || !self.running.get() {
                continue;
            }
            self.waiting.borrow_mut().retain(|known| known != &id);
            match listed(&applied, &id) {
                Some(done) => {
                    let saved = self
                        .ui
                        .read(done["path"].as_str().unwrap_or_default())
                        .await?;
                    self.post(&json!({"event":"saved","proposalId":id,"version":saved.version}));
                }
                None => self.post(&json!({"event":"rejected","proposalId":id})),
            }
        }
        Ok(())
    }

    // Only this dialog records that this device may run this version.
    async fn grant(self: &Rc<Self>) -> Result<()> {
        let Some(app) = self.app.borrow().clone() else {
            return Ok(());
        };
        if !app.scripts || !app.can_grant || self.running.get() || self.starting.get() {
            return Ok(());
        }
        if !app.granted {
            let mut summary = tr!(
                "This app can read only the notes you select. Changes require your approval. Network access, other files and device features are blocked. Any change to the app requires new approval.\n\nFiles ({0})\n",
                app.files.len()
            );
            for file in &app.files {
                summary.push_str(&format!("{}    {} B\n", file.path, file.size));
            }
            for (title, list) in [
                (t("Missing references"), &app.missing),
                (t("Blocked references outside the app folder"), &app.blocked),
            ] {
                if !list.is_empty() {
                    summary.push_str(&format!(
                        "\n{title}\n{}\n",
                        list.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
                    ));
                }
            }
            let agreed = self
                .ui
                .agree_in(
                    &self.win,
                    &tr!("Run “{0}”", app.entry),
                    &summary,
                    t("Run this version"),
                )
                .await;
            let same = self.app.borrow().as_ref().map(|now| &now.session) == Some(&app.session);
            if !agreed || !same {
                return Ok(());
            }
            let granted = self
                .call("appGrant", json!({"session":app.session}))
                .await?;
            if let Some(now) = self.app.borrow_mut().as_mut() {
                now.granted = granted["granted"] == true;
            }
        }
        self.show(true).await
    }
    async fn withdraw(self: &Rc<Self>) -> Result<()> {
        let Some(entry) = self.entry.clone() else {
            return Ok(());
        };
        self.call("appRevoke", json!({"path":entry})).await?;
        self.start(Some(t("Permission revoked."))).await
    }

    async fn switch(self: &Rc<Self>) -> Result<()> {
        if self.entry.is_none() {
            return Ok(());
        }
        if self.source_shown() {
            self.stack.set_visible_child_name("display");
            self.update();
        } else {
            self.show_source();
        }
        Ok(())
    }
    // False when the person keeps editing.
    async fn settle(self: &Rc<Self>) -> Result<bool> {
        if !self.dirty.get() {
            return Ok(true);
        }
        self.win.present();
        let path = self.file.borrow().path.clone();
        let body = message(&tr!("Save changes to “{0}”?", path));
        match self
            .ui
            .ask_in(
                &self.win,
                t("Unsaved changes"),
                &body,
                t("Save"),
                t("Discard"),
            )
            .await
        {
            gtk::ResponseType::Accept => {
                self.store().await?;
                Ok(!self.dirty.get())
            }
            gtk::ResponseType::No => {
                let page = self.file.borrow().clone();
                self.fill(page);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
    async fn edit(self: &Rc<Self>, path: String) -> Result<()> {
        if !self.settle().await? {
            self.filling.set(true);
            self.files.set_active_id(Some(&self.file.borrow().path));
            self.filling.set(false);
            return Ok(());
        }
        let page = serde_json::from_value(self.call("sourceRead", json!({"path":path})).await?)?;
        self.fill(page);
        Ok(())
    }
    // The source goes to the file as typed. A saved page is read again and shown without scripts
    // until this version is granted.
    async fn store(self: &Rc<Self>) -> Result<()> {
        // A repeated command would send the version that the save in flight replaces.
        if !self.dirty.get() || self.saving.replace(true) {
            return Ok(());
        }
        let (path, version) = {
            let file = self.file.borrow();
            (file.path.clone(), file.version.clone())
        };
        let text = self.contents();
        let reply = self
            .call(
                "sourceSave",
                json!({"path":path,"text":text,"version":version}),
            )
            .await;
        self.saving.set(false);
        let saved: Page = serde_json::from_value(reply?)?;
        let unchanged = self.contents() == saved.text;
        *self.file.borrow_mut() = saved;
        self.dirty.set(!unchanged);
        self.say("");
        self.update();
        if self.entry.is_some() {
            let shown = self.source_shown();
            self.start(None).await?;
            if shown {
                self.show_source();
            }
        }
        Ok(())
    }
    async fn restore(self: &Rc<Self>) -> Result<()> {
        let path = self.file.borrow().path.clone();
        let mut before = None;
        let text = loop {
            let (page, more) = self.ui.earlier(&path, before.as_ref()).await?;
            let mut titles: Vec<String> = page
                .iter()
                .map(|(_, d)| {
                    let text = d["text"].as_str().unwrap_or_default().replace('\n', " ");
                    match commands::until(d) {
                        Some(time) => format!("{time}   {text:.60}"),
                        None => format!("{text:.60}"),
                    }
                })
                .collect();
            if more {
                titles.push(t("Show older versions").into());
            }
            let Some(index) = self
                .ui
                .pick_in(&self.win, t("Previous version"), titles)
                .await
            else {
                return Ok(());
            };
            if let Some((_, chosen)) = page.get(index) {
                break chosen["text"].as_str().unwrap_or_default().to_owned();
            }
            before = page.last().map(|(_, d)| d["id"].clone());
        };
        let body = commands::viewer(t("Previous version"), &text, false);
        if self
            .ui
            .ask_in(&self.win, &path, &body, t("Restore in editor"), "")
            .await
            == gtk::ResponseType::Accept
            && self.file.borrow().path == path
        {
            // The earlier text returns as an unsaved edit.
            self.buffer.set_text(&text);
            self.show_source();
        }
        Ok(())
    }

    // Files change under an open window through sync, an AI or another editor.
    fn watch(self: &Rc<Self>) {
        if self.checking.replace(true) {
            return;
        }
        self.act(|sheet| async move {
            let result = sheet.check().await;
            sheet.checking.set(false);
            result
        });
    }
    async fn check(self: &Rc<Self>) -> Result<()> {
        if self.starting.get() || self.probe.borrow().is_some() {
            return Ok(());
        }
        let session = self.app.borrow().as_ref().map(|app| app.session.clone());
        if let Some(session) = session {
            let current = match self.call("appStatus", json!({"session":session})).await {
                Ok(state) => state["current"] == true,
                Err(_) => false,
            };
            let same = self.app.borrow().as_ref().map(|app| &app.session) == Some(&session);
            if !current && same && !self.starting.get() {
                let shown = self.source_shown();
                self.start(Some(t("Files changed. Reloading without scripts.")))
                    .await?;
                if shown {
                    self.show_source();
                }
            }
        }
        let (path, version) = {
            let file = self.file.borrow();
            (file.path.clone(), file.version.clone())
        };
        let latest: Page =
            serde_json::from_value(self.call("sourceRead", json!({"path":path})).await?)?;
        if self.file.borrow().path != path
            || self.file.borrow().version != version
            || latest.version == version
        {
            return Ok(());
        }
        if self.dirty.get() {
            self.say(t(
                "This file changed externally. Saving will create a conflict.",
            ));
        } else {
            self.fill(latest);
        }
        Ok(())
    }

    async fn close(self: &Rc<Self>) {
        self.closed.set(true);
        self.ticket.set(self.ticket.get() + 1);
        self.stop_view();
        if let Some(app) = self.app.take() {
            let _ = self
                .ui
                .call("appClose", json!({"session":app.session}))
                .await;
        }
        self.ui
            .sheets
            .borrow_mut()
            .retain(|sheet| !Rc::ptr_eq(sheet, self));
        self.win.destroy();
    }
}

fn random_host() -> String {
    let mut bytes = [0u8; 12];
    if let Ok(mut source) = std::fs::File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut source, &mut bytes);
    }
    // A display never shares its origin with an earlier one, even without the random source.
    let unique = glib::monotonic_time() as u64;
    for (byte, extra) in bytes.iter_mut().zip(unique.to_le_bytes()) {
        *byte ^= extra;
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Ui {
    pub fn open_sheet(&self, path: String) {
        self.spawn(move |ui| async move {
            let open = ui
                .sheets
                .borrow()
                .iter()
                .find(|sheet| sheet.shows(&path))
                .cloned();
            if let Some(sheet) = open {
                sheet.win.present();
                return Ok(());
            }
            let page: Page =
                serde_json::from_value(ui.call("sourceRead", json!({"path":path})).await?)?;
            let sheet = Sheet::new(&ui, page);
            ui.sheets.borrow_mut().push(sheet.clone());
            sheet.win.present();
            if sheet.entry.is_some() {
                sheet.start(None).await
            } else {
                sheet.show_source();
                Ok(())
            }
        });
    }
    pub async fn choose_sheet(&self) -> Result<()> {
        let all: Vec<String> = serde_json::from_value(self.call("sourceList", json!({})).await?)?;
        if all.is_empty() {
            self.inform(t("No HTML apps or source files."));
            return Ok(());
        }
        if let Some(index) = self.pick(t("HTML apps and source"), all.clone()).await {
            self.open_sheet(all[index].clone());
        }
        Ok(())
    }
    // A link of a note to an HTML, CSS, JavaScript or JSON file of the Vault.
    pub async fn follow_source(&self, target: &str) -> Result<bool> {
        let name = target
            .split('|')
            .next()
            .unwrap_or_default()
            .split('#')
            .next()
            .unwrap_or_default()
            .trim()
            .trim_start_matches('/');
        if !is_source(name) {
            return Ok(false);
        }
        // The core reports a Markdown link as "./" and the exact path from the Vault root.
        let exact = name.strip_prefix("./");
        let name = exact.unwrap_or(name);
        let all: Vec<String> = serde_json::from_value(self.call("sourceList", json!({})).await?)?;
        let folder = {
            let page = self.page.borrow();
            page.path
                .rfind('/')
                .map(|end| page.path[..=end].to_owned())
                .unwrap_or_default()
        };
        let beside = format!("{folder}{name}");
        let suffix = format!("/{name}");
        let found: Vec<String> = if all.iter().any(|path| path == name) {
            vec![name.to_owned()]
        } else if exact.is_some() {
            Vec::new()
        } else if all.contains(&beside) {
            vec![beside]
        } else {
            all.into_iter()
                .filter(|path| path.ends_with(&suffix))
                .collect()
        };
        let choice = match found.len() {
            0 => return Ok(false),
            1 => Some(0),
            _ => self.pick(t("Link target"), explorer::titles(&found)).await,
        };
        if let Some(index) = choice {
            self.open_sheet(found[index].clone());
        }
        Ok(true)
    }
    // Before the Vault changes or the application quits. False while a source has unsaved edits.
    pub async fn close_sheets(&self) -> bool {
        self.close_folder_sheets("").await
    }
    pub async fn save_sources_for_export(&self) -> Result<bool> {
        let sheets = self.sheets.borrow().clone();
        for sheet in sheets {
            if sheet.dirty.get() {
                let path = sheet.file.borrow().path.clone();
                if !self
                    .confirm(
                        t("Unsaved changes"),
                        &tr!("Save changes to “{0}”?", path),
                        t("Save"),
                    )
                    .await
                {
                    return Ok(false);
                }
                sheet.store().await?;
            }
        }
        ensure!(
            !self
                .sheets
                .borrow()
                .iter()
                .any(|s| s.dirty.get() || s.saving.get()),
            t("A source file has unsaved changes.")
        );
        Ok(true)
    }
    pub fn update_source_theme(&self) {
        for sheet in self.sheets.borrow().iter() {
            sheet
                .buffer
                .set_style_scheme(self.text().style_scheme().as_ref());
        }
    }
    pub async fn close_folder_sheets(&self, folder: &str) -> bool {
        let open: Vec<_> = self
            .sheets
            .borrow()
            .iter()
            .filter(|sheet| {
                folder.is_empty()
                    || Path::new(&sheet.file.borrow().path).starts_with(folder)
                    || sheet
                        .entry
                        .as_ref()
                        .is_some_and(|path| Path::new(path).starts_with(folder))
            })
            .cloned()
            .collect();
        for sheet in &open {
            if sheet.dirty.get() {
                sheet.win.present();
                sheet.say(t("An app has unsaved changes. Save or discard them first."));
                return false;
            }
        }
        for sheet in open {
            sheet.close().await;
        }
        true
    }
    // A source file with edits that are not saved yet, in any window.
    pub fn editing_source(&self, path: &str) -> bool {
        self.sheets
            .borrow()
            .iter()
            .any(|sheet| sheet.dirty.get() && sheet.file.borrow().path == path)
    }
    // After a review wrote source files: every open page compares its code again.
    pub fn check_sheets(&self) {
        let open = self.sheets.borrow().clone();
        for sheet in open {
            sheet.watch();
        }
    }
    pub async fn notify_sheets(&self) {
        let open = self.sheets.borrow().clone();
        for sheet in open {
            if let Err(error) = sheet.notify().await {
                sheet.say(&error.to_string());
            }
        }
    }
}
