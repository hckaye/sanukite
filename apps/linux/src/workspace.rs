use super::*;

#[derive(Clone)]
pub(crate) struct Ui(Rc<Desktop>);
impl std::ops::Deref for Ui {
    type Target = Desktop;
    fn deref(&self) -> &Desktop {
        &self.0
    }
}

pub(crate) struct Desktop {
    pub win: gtk::ApplicationWindow,
    pub vault_button: gtk::Button,
    pub rail: gtk::Box,
    pub query: gtk::SearchEntry,
    pub results: gtk::StringList,
    pub list: gtk::ListView,
    pub pager: search::Pager,
    pub tabs: gtk::Box,
    pub path_label: gtk::Label,
    pub edit: sourceview5::View,
    pub text: sourceview5::Buffer,
    pub source_pane: gtk::ScrolledWindow,
    pub read_pane: gtk::ScrolledWindow,
    pub reader: gtk::TextView,
    pub display: RefCell<Presentation>,
    pub snapshot: RefCell<Option<std::sync::Arc<glib::GString>>>,
    pub live_marks: RefCell<Option<(gtk::TextMark, gtk::TextMark)>>,
    pub external_check: RefCell<Option<glib::SourceId>>,
    pub preview_ticket: Cell<u64>,
    pub redraw_scheduled: Cell<bool>,
    pub summary: gtk::Box,
    pub outline: gtk::Box,
    pub links: gtk::Box,
    pub back_refs: gtk::Box,
    pub stats: gtk::Label,
    pub state: gtk::Button,
    pub banner: gtk::Label,
    pub suggestions: gtk::Box,
    pub completion: RefCell<Option<Completion>>,
    pub agent: gtk::ComboBoxText,
    pub prompt: gtk::TextView,
    pub messages: gtk::Box,
    pub send: gtk::Button,
    pub app_request: gtk::ToggleButton,
    pub chat: gtk::Box,
    pub config: RefCell<Session>,
    pub page: RefCell<Page>,
    pub previous: RefCell<Vec<ReturnPoint>>,
    pub return_result: RefCell<Option<String>>,
    pub activate_query: Cell<bool>,
    pub filenames: RefCell<Vec<String>>,
    pub sources: RefCell<Vec<String>>,
    pub sheets: RefCell<Vec<Rc<apps::Sheet>>>,
    pub paths: RefCell<Vec<String>>,
    pub composing: Cell<bool>,
    pub committed: Cell<bool>,
    pub injecting: Cell<bool>,
    pub dirty: Cell<bool>,
    pub busy: Cell<bool>,
    pub saving: Cell<bool>,
    pub syncing: Cell<bool>,
    pub subscription: Cell<u64>,
    pub waiting: Cell<bool>,
    pub generation: Cell<u64>,
    pub mode: Cell<Mode>,
    pub edit_mode: Cell<Mode>,
    pub mode_button: gtk::MenuButton,
    pub close: Cell<bool>,
    pub debounce: RefCell<Option<glib::SourceId>>,
    pub monitor: RefCell<Option<gio::FileMonitor>>,
    pub folders: RefCell<std::collections::HashMap<PathBuf, gio::FileMonitor>>,
    pub arrivals: RefCell<Vec<PathBuf>>,
    pub listing: RefCell<Option<glib::SourceId>>,
    pub search_id: RefCell<Option<String>>,
    pub job: RefCell<Option<String>>,
    pub conversation: RefCell<Option<String>>,
    pub sending: Cell<bool>,
    pub focus_layout: Cell<Option<(bool, bool, bool)>>,
    pub status: RefCell<String>,
}

unsafe extern "C" {
    // In GTK since 4.0. The bindings have them from 4.10 on, where other libraries may implement
    // the interface behind them. Every widget has that interface.
    fn gtk_accessible_update_property_value(
        widget: *mut gtk::ffi::GtkWidget,
        count: std::ffi::c_int,
        properties: *const gtk::ffi::GtkAccessibleProperty,
        values: *const glib::gobject_ffi::GValue,
    );
    fn gtk_accessible_reset_relation(
        widget: *mut gtk::ffi::GtkWidget,
        relation: gtk::ffi::GtkAccessibleRelation,
    );
}
/// # Safety
/// `widget` must be a widget that lives until this returns.
unsafe fn speak_raw(widget: *mut gtk::ffi::GtkWidget, name: &str) {
    use glib::translate::ToGlibPtr;
    let value = name.to_value();
    unsafe {
        // The text that a button shows would go before the name.
        gtk_accessible_reset_relation(widget, gtk::ffi::GTK_ACCESSIBLE_RELATION_LABELLED_BY);
        gtk_accessible_update_property_value(
            widget,
            1,
            &gtk::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
            value.to_glib_none().0,
        )
    }
}
// What a screen reader calls a control that shows no text of its own, or only a symbol.
pub(crate) fn speak_as(widget: &impl IsA<gtk::Widget>, name: &str) {
    use glib::translate::ToGlibPtr;
    unsafe { speak_raw(widget.as_ref().to_glib_none().0, name) }
}
// speak_as for the row around a label. GTK binds the first item of a row before anything owns
// the row. A reference to it from the bindings would become the only one, and end it.
fn speak_row(label: &gtk::Label, name: &str) {
    use glib::translate::ToGlibPtr;
    unsafe {
        let row =
            gtk::ffi::gtk_widget_get_parent(label.upcast_ref::<gtk::Widget>().to_glib_none().0);
        if !row.is_null() {
            speak_raw(row, name)
        }
    }
}
pub(crate) fn named<W: IsA<gtk::Widget>>(widget: W, name: &str) -> W {
    speak_as(&widget, name);
    widget
}
// The button shows the mode alone, and its name says what it changes. The keyboard is on the
// toggle button inside a menu button, so that one is named.
pub(crate) fn name_mode(button: &gtk::MenuButton, mode: Mode) {
    if let Some(toggle) = button.first_child() {
        speak_as(&toggle, &format!("表示モード: {}", mode.label()));
    }
}
// A choice among texts. The keyboard is on a button inside it, which draws the chosen text as a
// picture, so its name says that text too.
pub(crate) fn choice(name: &'static str) -> gtk::ComboBoxText {
    let choice = named(gtk::ComboBoxText::new(), name);
    choice.connect_changed(move |choice| {
        let text = choice.active_text().unwrap_or_default();
        let mut inner = choice.first_child();
        while let Some(widget) = inner {
            if widget.is::<gtk::ToggleButton>() {
                speak_as(&widget, &format!("{name}: {text}"));
                break;
            }
            inner = widget.first_child();
        }
    });
    choice
}
pub(crate) fn button(label: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.set_tooltip_text(Some(tip));
    if !label.contains(char::is_alphanumeric) {
        // The tip is the name of the command, then its key after a gap.
        speak_as(&b, tip.split("   ").next().unwrap_or(tip));
    }
    b.add_css_class("flat");
    b
}
pub(crate) fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build()
}
pub(crate) fn clear(area: &gtk::Box) {
    while let Some(c) = area.first_child() {
        area.remove(&c)
    }
}
pub(crate) fn caption(s: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(s));
    l.set_xalign(0.0);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l
}

// On Wayland, GTK asks the compositor for the text input of the program when one of its input
// contexts first has something to tell, and the note brought that about while the window
// was laid out for its first frame. sway tells a text input that its window has the
// keyboard at the moment the window gets it, which is the arrival of that frame. A request
// sent here, before the window exists, reaches sway before any frame of the window.
// A reset makes GTK ask without making this context the one that has the keyboard.
fn request_text_input() {
    let wayland = gdk::Display::default().is_some_and(|display| display.backend().is_wayland());
    if !wayland {
        return;
    }
    let context = gtk::IMMulticontext::new();
    if context.context_id() != "wayland" {
        return;
    }
    let holder = gtk::Label::new(None);
    context.set_client_widget(Some(&holder));
    context.reset();
    context.set_client_widget(gtk::Widget::NONE);
}

pub(crate) fn start(app: &gtk::Application) {
    request_text_input();
    let provider = gtk::CssProvider::new();
    provider.load_from_data(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().unwrap(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let win = gtk::ApplicationWindow::builder()
        .title("Sanukite")
        .application(app)
        .default_width(1220)
        .default_height(790)
        .build();
    let layout = gtk::Box::new(Horizontal, 0);
    let rail = gtk::Box::new(Vertical, 10);
    rail.add_css_class("rail");
    rail.set_size_request(230, -1);
    let brand = caption("◩   Sanukite");
    brand.add_css_class("brand");
    rail.append(&brand);
    let vault_button = button("Vault  ▾", "フォルダーを開く");
    vault_button.set_hexpand(true);
    let create = button("＋", "新規ノート   Ctrl+N");
    create.add_css_class("create");
    let top = gtk::Box::new(Horizontal, 4);
    top.append(&vault_button);
    top.append(&create);
    rail.append(&top);
    let query = gtk::SearchEntry::builder()
        .placeholder_text("ノートを検索    Ctrl+O")
        .search_delay(70)
        .build();
    speak_as(&query, "ノートを検索");
    rail.append(&query);
    let label = caption("ノート");
    label.add_css_class("section");
    rail.append(&label);
    let results = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(results.clone()));
    selection.set_autoselect(false);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = caption("");
        label.set_lines(2);
        label.set_max_width_chars(24);
        label.set_margin_top(7);
        label.set_margin_bottom(7);
        item.downcast_ref::<gtk::ListItem>()
            .unwrap()
            .set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let label = item.child().and_downcast::<gtk::Label>().unwrap();
        let value = item
            .item()
            .and_downcast::<gtk::StringObject>()
            .unwrap()
            .string();
        label.set_text(&value);
        label.set_tooltip_text(Some(&value));
        // The keyboard is on the row around the label.
        speak_row(&label, &value);
    });
    let list = gtk::ListView::new(Some(selection), Some(factory));
    list.set_single_click_activate(true);
    speak_as(&list, "Vault のノート");
    let pager = search::Pager::new(&rail, &list);
    let palette = button("コマンド    Ctrl+P", "コマンド検索");
    let changes = button("提案と変更", "AI とプラグインの差分を確認");
    let drafts = button("下書き・履歴", "下書きと以前の版を復元");
    for b in [&palette, &changes, &drafts] {
        rail.append(b)
    }
    layout.append(&rail);
    let main = gtk::Box::new(Vertical, 0);
    main.set_hexpand(true);
    let toolbar = gtk::Box::new(Horizontal, 3);
    toolbar.add_css_class("toolbar");
    let left = button("☰", "サイドバー");
    let back = button("←", "戻る   Alt+←");
    let right = button("☷", "アウトラインとリンク");
    // DejaVu Sans has this square. It has no U+26F6, the square with four corners that stood
    // here, and a system with no other font for that character drew a box with its number.
    let focus = button("▣", "集中モード   F11");
    let modes = gio::Menu::new();
    for variant in [Mode::Source, Mode::Live, Mode::Split, Mode::Read] {
        modes.append(
            Some(variant.label()),
            Some(&format!("win.{}", variant.action())),
        );
    }
    let mode = gtk::MenuButton::builder()
        .label(Mode::Live.label())
        .menu_model(&modes)
        .tooltip_text("編集・ライブ・分割・閲覧   Ctrl+E")
        .build();
    mode.add_css_class("flat");
    name_mode(&mode, Mode::Live);
    let tabs = gtk::Box::new(Horizontal, 4);
    let strip = gtk::ScrolledWindow::builder()
        .child(&tabs)
        .hexpand(true)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .build();
    toolbar.append(&left);
    toolbar.append(&back);
    toolbar.append(&strip);
    toolbar.append(&mode);
    toolbar.append(&focus);
    toolbar.append(&right);
    main.append(&toolbar);
    let banner = caption("");
    banner.set_visible(false);
    banner.add_css_class("banner");
    main.append(&banner);
    let panes = gtk::Box::new(Horizontal, 0);
    let page = gtk::Box::new(Vertical, 5);
    page.set_hexpand(true);
    let row = gtk::Box::new(Horizontal, 4);
    row.add_css_class("breadcrumb");
    let path_label = caption("");
    path_label.set_hexpand(true);
    row.append(&path_label);
    let link = button("リンク", "リンクを挿入   Ctrl+K");
    let task = button("☐", "タスクを挿入   ·   状態の切り替えは Ctrl+Enter");
    let attach = button("添付", "添付を追加");
    for b in [&task, &link, &attach] {
        row.append(b)
    }
    page.append(&row);
    let text = sourceview5::Buffer::new(None);
    let edit = sourceview5::View::with_buffer(&text);
    edit.set_wrap_mode(gtk::WrapMode::WordChar);
    edit.set_show_line_numbers(false);
    edit.set_auto_indent(true);
    edit.set_insert_spaces_instead_of_tabs(true);
    edit.set_tab_width(4);
    edit.set_left_margin(36);
    edit.set_right_margin(32);
    edit.set_top_margin(16);
    edit.set_bottom_margin(80);
    edit.set_pixels_below_lines(5);
    edit.set_highlight_current_line(true);
    edit.add_css_class("manuscript");
    speak_as(&edit, "Markdown 本文");
    let reader = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(32)
        .right_margin(28)
        .top_margin(16)
        .bottom_margin(80)
        .pixels_below_lines(6)
        .build();
    reader.add_css_class("manuscript");
    speak_as(&reader, "閲覧");
    reader.buffer().set_enable_undo(false);
    let source_pane = scroll(&edit);
    let read_pane = scroll(&reader);
    read_pane.set_visible(false);
    let document = gtk::Paned::builder()
        .orientation(Horizontal)
        .start_child(&source_pane)
        .end_child(&read_pane)
        .resize_start_child(true)
        .resize_end_child(true)
        .vexpand(true)
        .build();
    page.append(&document);
    let suggestions = gtk::Box::new(Vertical, 3);
    page.append(&suggestions);
    panes.append(&page);
    let summary = gtk::Box::new(Vertical, 0);
    summary.add_css_class("inspector");
    summary.set_width_request(210);
    let sections = gtk::Box::new(Vertical, 4);
    let outline = gtk::Box::new(Vertical, 2);
    let links = gtk::Box::new(Vertical, 2);
    let back_refs = gtk::Box::new(Vertical, 2);
    for (title, block) in [
        ("アウトライン", &outline),
        ("リンク", &links),
        ("バックリンク", &back_refs),
    ] {
        let l = caption(title);
        l.add_css_class("section");
        sections.append(&l);
        sections.append(block);
    }
    summary.append(&scroll(&sections));
    panes.append(&summary);
    main.append(&panes);
    let chat = gtk::Box::new(Vertical, 6);
    chat.add_css_class("chat");
    chat.set_visible(false);
    let header = gtk::Box::new(Horizontal, 6);
    let agent = choice("AI エージェント");
    for item in ["Codex", "Claude Code", "Gemini CLI"] {
        agent.append_text(item);
    }
    agent.set_active(Some(0));
    let stop = button("停止", "送信中の依頼を停止");
    let reset = button("新規", "新しい会話");
    let review = button("提案を確認", "変更を確認");
    header.append(&agent);
    header.append(&stop);
    header.append(&reset);
    header.append(&review);
    let messages = gtk::Box::new(Vertical, 6);
    let screen = gtk::ScrolledWindow::builder()
        .child(&messages)
        .height_request(160)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let composer = gtk::Box::new(Horizontal, 6);
    let prompt = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(10)
        .top_margin(8)
        .build();
    speak_as(&prompt, "依頼内容");
    composer.append(
        &gtk::ScrolledWindow::builder()
            .child(&prompt)
            .height_request(58)
            .hexpand(true)
            .build(),
    );
    let app_request = gtk::ToggleButton::with_label("アプリ作成");
    app_request.set_tooltip_text(Some(
        "HTML アプリの作成を依頼します。回答に含まれるファイルは、差分を確認して承認するまで保存しません。",
    ));
    app_request.set_valign(gtk::Align::End);
    composer.append(&app_request);
    let send = button("送信", "AI に送信");
    send.add_css_class("suggested-action");
    composer.append(&send);
    chat.append(&header);
    chat.append(&screen);
    chat.append(&composer);
    main.append(&chat);
    let status_bar = gtk::Box::new(Horizontal, 8);
    status_bar.add_css_class("status");
    let ai = button("✧  AI", "AI エージェント");
    speak_as(&ai, "AI エージェント");
    let stats = caption("");
    stats.set_hexpand(true);
    let state = button("起動中", "保存と同期");
    status_bar.append(&ai);
    status_bar.append(&stats);
    status_bar.append(&state);
    main.append(&status_bar);
    layout.append(&main);
    win.set_child(Some(&layout));
    let ui = Ui(Rc::new(Desktop {
        win,
        vault_button,
        rail,
        query,
        results,
        list,
        pager,
        tabs,
        path_label,
        edit,
        text,
        source_pane,
        read_pane,
        reader,
        display: Default::default(),
        snapshot: Default::default(),
        live_marks: Default::default(),
        external_check: Default::default(),
        preview_ticket: Default::default(),
        redraw_scheduled: Default::default(),
        summary,
        outline,
        links,
        back_refs,
        stats,
        state,
        banner,
        suggestions,
        completion: Default::default(),
        agent,
        prompt,
        messages,
        send,
        app_request,
        chat,
        config: RefCell::new(Session::load()),
        page: Default::default(),
        previous: Default::default(),
        return_result: Default::default(),
        activate_query: Default::default(),
        filenames: Default::default(),
        sources: Default::default(),
        sheets: Default::default(),
        paths: Default::default(),
        composing: Default::default(),
        committed: Default::default(),
        injecting: Default::default(),
        dirty: Default::default(),
        busy: Default::default(),
        saving: Default::default(),
        syncing: Default::default(),
        subscription: Default::default(),
        waiting: Default::default(),
        generation: Default::default(),
        mode: Cell::new(Mode::Live),
        edit_mode: Cell::new(Mode::Live),
        mode_button: mode,
        close: Default::default(),
        debounce: Default::default(),
        monitor: Default::default(),
        folders: Default::default(),
        arrivals: Default::default(),
        listing: Default::default(),
        search_id: Default::default(),
        job: Default::default(),
        conversation: Default::default(),
        sending: Default::default(),
        focus_layout: Default::default(),
        status: RefCell::new("端末に保存済み".into()),
    }));
    ui.wire_editor();
    ui.wire_agent();
    ui.install_commands(app);
    let view = ui.clone();
    let mut last = std::time::Instant::now();
    glib::timeout_add_local(Duration::from_secs(10), move || {
        if view.close.get() {
            return glib::ControlFlow::Break;
        }
        let peer = view.config.borrow().peer.clone();
        let interval = if peer.as_deref() == Some("Sanukite Server") {
            15
        } else {
            90
        };
        if peer.is_some()
            && !view.waiting.get()
            && !view.busy.get()
            && view.win.is_active()
            && last.elapsed().as_secs() >= interval
        {
            last = std::time::Instant::now();
            view.spawn(|ui| async move { ui.synchronize().await });
        }
        glib::ControlFlow::Continue
    });
    ui.wire(&ui.vault_button, "vault");
    ui.wire(&create, "new");
    ui.wire(&palette, "commands");
    ui.wire(&changes, "changes");
    ui.wire(&drafts, "recovery");
    ui.wire(&left, "rail");
    ui.wire(&right, "details");
    ui.wire(&focus, "focus");
    ui.wire(&back, "back");
    ui.wire(&link, "link");
    ui.wire(&attach, "attach");
    ui.wire(&task, "task");
    ui.wire(&ai, "agent");
    ui.wire(&stop, "stop");
    ui.wire(&reset, "reset");
    ui.wire(&review, "changes");
    ui.wire(&ui.state, "sync");
    ui.edit.set_editable(false);
    ui.win.present();
    ui.spawn(|ui| async move { ui.startup().await });
}

impl Ui {
    pub fn spawn<F>(&self, run: impl FnOnce(Ui) -> F + 'static)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        let ui = self.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = run(ui.clone()).await {
                ui.report(&format!("{e:#}"));
            }
        });
    }
    pub fn report(&self, message: &str) {
        self.banner.set_text(message);
        self.banner.set_tooltip_text(Some(message));
        self.banner.set_visible(!message.is_empty());
    }
    pub fn wire(&self, b: &gtk::Button, name: &'static str) {
        let ui = self.clone();
        b.connect_clicked(move |_| ui.dispatch(name));
    }
    pub fn root(&self) -> PathBuf {
        self.config.borrow().root.clone()
    }
    pub async fn call(&self, operation: &str, mut args: Value) -> Result<Value> {
        args["op"] = json!(operation);
        args["root"] = json!(self.root());
        gio::spawn_blocking(move || sanukite::execute(&args))
            .await
            .map_err(|_| anyhow::anyhow!("コアが停止しました"))?
    }
}
