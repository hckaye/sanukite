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
    pub vault_name: gtk::Label,
    pub count: gtk::Label,
    pub badge: gtk::Label,
    pub empty: gtk::Box,
    /// The files of the vault were read, so an empty list means that there are none.
    pub listed: Cell<bool>,
    pub empty_text: gtk::Label,
    pub rail: gtk::Box,
    pub query: gtk::SearchEntry,
    pub results: gtk::StringList,
    pub list: gtk::ListView,
    pub pager: search::Pager,
    pub tabs: gtk::Box,
    pub strip: gtk::ScrolledWindow,
    pub path_label: gtk::Label,
    /// The buttons that write Markdown, beside the name of the note.
    pub tools: gtk::Box,
    pub edit: sourceview5::View,
    pub buffer: RefCell<sourceview5::Buffer>,
    pub pasts: RefCell<Vec<undo::Past>>,
    pub find: find::FindBar,
    pub source_pane: gtk::ScrolledWindow,
    pub read_pane: gtk::ScrolledWindow,
    /// The page as it was, until the next one has its looks.
    pub veil: gtk::Picture,
    pub dressed: Rc<Cell<bool>>,
    pub reader: gtk::TextView,
    pub display: RefCell<Presentation>,
    pub snapshot: RefCell<Option<std::sync::Arc<glib::GString>>>,
    pub live_marks: RefCell<Option<(gtk::TextMark, gtk::TextMark)>>,
    pub external_check: RefCell<Option<glib::SourceId>>,
    /// The open note that is not at its path, and when that was seen first.
    pub gone: RefCell<Option<(String, std::time::Instant)>>,
    /// The tabs in the background whose file is missing, and since when.
    pub missed: RefCell<std::collections::HashMap<String, std::time::Instant>>,
    pub preview_ticket: Cell<u64>,
    pub widest_formula: Cell<i32>,
    pub shown_room: Cell<i32>,
    pub redraw_scheduled: Cell<bool>,
    pub summary: gtk::Box,
    pub outline: gtk::Box,
    pub outline_pane: gtk::ScrolledWindow,
    pub marking: Cell<bool>,
    pub laid_out: Cell<(i32, i32)>,
    /// A parse for the looks of what is typed is under way or about to be, and how long the last
    /// one took with what followed from it.
    pub styling: Cell<bool>,
    pub styled_in: Cell<Duration>,
    pub panels: panels::Panels,
    pub links: gtk::Box,
    pub back_title: gtk::Label,
    pub back_refs: gtk::Box,
    pub back_ticket: Cell<u64>,
    pub mentions: search::Mentions,
    pub stats: gtk::Label,
    pub count_ticket: Cell<u32>,
    pub export_status: gtk::Box,
    pub exporting: Cell<bool>,
    pub state: gtk::Button,
    pub notice: notice::Notice,
    pub suggestions: gtk::Box,
    pub candidates: gtk::Popover,
    pub completion: RefCell<Option<Completion>>,
    pub spelling: spelling::Spelling,
    /// Where the link or the tag begins whose suggestions Escape closed.
    pub declined: Cell<Option<i32>>,
    pub assistant: agents::Controls,
    pub prompt: gtk::TextView,
    pub messages: gtk::Box,
    pub send: gtk::Button,
    pub app_request: gtk::ToggleButton,
    pub chat: gtk::Box,
    pub config: RefCell<Session>,
    pub preferences: RefCell<settings::Preferences>,
    pub typography: gtk::CssProvider,
    pub colors: gtk::CssProvider,
    pub palette: Cell<look::Palette>,
    pub desktop: Cell<look::Desktop>,
    pub page: RefCell<Page>,
    pub previous: RefCell<Vec<ReturnPoint>>,
    pub forward: RefCell<Vec<ReturnPoint>>,
    pub closed: RefCell<Vec<ClosedTab>>,
    /// Notes that cannot be read and were named on the way past them.
    pub unread: RefCell<std::collections::BTreeSet<String>>,
    pub return_result: RefCell<Option<String>>,
    pub activate_query: Cell<bool>,
    pub filenames: RefCell<Vec<String>>,
    /// The notes and the attachments together, in the order of the list.
    pub entries: RefCell<Vec<String>>,
    pub directories: RefCell<std::collections::BTreeSet<String>>,
    pub bookmarks: RefCell<Vec<String>>,
    pub sources: RefCell<Vec<String>>,
    pub sheets: RefCell<Vec<Rc<apps::Sheet>>>,
    pub paths: RefCell<Vec<String>>,
    pub composing: Cell<bool>,
    pub committed: Cell<bool>,
    pub injecting: Cell<bool>,
    /// The next paste takes only the plain text of the clipboard.
    pub plain_paste: Cell<bool>,
    /// The press of the pointer that may open a link, until it is clear whether it does.
    pub pressed: RefCell<Option<presentation::Press>>,
    pub scrolling: crate::scroll::Holds,
    pub live: crate::live::Live,
    /// Cells of drawn tables in the reading view that wait for their pictures.
    pub frames: RefCell<Vec<presentation::Frame>>,
    /// Cells of drawn tables in the reading view with formulas: table, row and column.
    pub words: RefCell<Vec<(crate::canvas::Words, usize, usize, usize)>>,
    /// Pictures in the reading view, the largest size of each and where it is.
    /// The pictures of the open note as they were last read, so that they stay while it is written.
    pub known_photos: RefCell<std::collections::HashMap<String, presentation::Photo>>,
    /// The same for the notes inside of it, by their target, and whether they can have changed.
    pub known_notes: RefCell<std::collections::HashMap<String, (presentation::EmbeddedNote, bool)>>,
    pub photos: RefCell<Vec<(crate::canvas::Picture, (i32, i32), gtk::TextMark)>>,
    pub folding: crate::folds::Folds,
    /// The links of the open note that lead nowhere yet.
    pub missing: RefCell<std::collections::HashSet<String>>,
    /// The pictures and notes in a text that could not be shown, and why.
    pub lost: RefCell<std::collections::HashMap<String, String>>,
    /// Texts that someone began to merge by hand, by note.
    pub merges: RefCell<std::collections::HashMap<String, String>>,
    pub dirty: Cell<bool>,
    pub busy: Cell<bool>,
    /// Commands that were chosen while another one was under way, and when.
    pub chosen: RefCell<std::collections::VecDeque<(&'static str, std::time::Instant)>>,
    pub saving: Cell<bool>,
    pub syncing: Cell<bool>,
    pub subscription: Cell<u64>,
    pub waiting: Cell<bool>,
    pub generation: Cell<u64>,
    pub mode: Cell<Mode>,
    pub edit_mode: Cell<Mode>,
    pub mode_button: gtk::MenuButton,
    /// The buttons that a narrow note can do without. The palette and the keys have them too.
    pub spare: [gtk::Button; 2],
    pub close: Cell<bool>,
    /// How many windows with a question were opened.
    /// Counts the rows of the list that were to get the keyboard.
    pub row_turn: Cell<u32>,
    pub asked: Cell<u32>,
    pub changed_entry: Cell<bool>,
    pub tips: RefCell<Vec<(gtk::Widget, &'static str)>>,
    pub early_keys: RefCell<std::collections::HashMap<keys::Chord, &'static str>>,
    /// The program starts again after it has ended.
    pub restart: Cell<bool>,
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
    /// What a window that got narrow put away: the sidebar and the outline.
    pub folded: Cell<[Option<bool>; 2]>,
    pub status: RefCell<String>,
    pub sync_failure: RefCell<Option<String>>,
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
/// What a screen reader adds to the name of a control.
pub(crate) fn describe(widget: &impl IsA<gtk::Widget>, words: &str) {
    use glib::translate::ToGlibPtr;
    let value = words.to_value();
    unsafe {
        gtk_accessible_update_property_value(
            widget.as_ref().to_glib_none().0,
            1,
            &gtk::ffi::GTK_ACCESSIBLE_PROPERTY_DESCRIPTION,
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
pub(crate) fn speak_row(child: &impl IsA<gtk::Widget>, name: &str) {
    use glib::translate::ToGlibPtr;
    unsafe {
        let row = gtk::ffi::gtk_widget_get_parent(child.as_ref().to_glib_none().0);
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
        speak_as(&toggle, &tr!("View mode: {0}", mode.label()));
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
    // A click leaves the keyboard in the text.
    b.set_focus_on_click(false);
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

fn menu(sections: &[&[(&str, &str)]]) -> gio::Menu {
    let menu = gio::Menu::new();
    for section in sections {
        let items = gio::Menu::new();
        for (label, action) in *section {
            items.append(Some(label), Some(&format!("win.{action}")));
        }
        menu.append_section(None, &items);
    }
    menu
}
/// GTK writes "Shift+Ctrl+N" behind an item of a menu. Everywhere else it is Ctrl+Shift+N.
pub(crate) fn order_keys(popup: &impl IsA<gtk::Widget>) {
    fn visit(widget: &gtk::Widget) {
        if widget.css_name() == "accelerator"
            && let Some(label) = widget.downcast_ref::<gtk::Label>()
        {
            let text = label.text();
            let mut parts: Vec<_> = text.split('+').collect();
            let place = |part: &&str| {
                ["Ctrl", "Alt", "Shift"]
                    .iter()
                    .position(|name| name == part)
            };
            parts.sort_by_key(|part| place(part).unwrap_or(9));
            label.set_text(&parts.join("+"));
        }
        let mut child = widget.first_child();
        while let Some(inner) = child {
            visit(&inner);
            child = inner.next_sibling();
        }
    }
    popup.connect_map(|popup| visit(popup.upcast_ref()));
}
/// What can be done to the words and the lines of a note.
pub(crate) fn formatting() -> gio::Menu {
    menu(&[
        &[
            (t("Bold"), "bold"),
            (t("Italic"), "italic"),
            (t("Strikethrough"), "strike"),
            (t("Inline code"), "inline-code"),
        ],
        &[
            (t("Heading 1"), "heading1"),
            (t("Heading 2"), "heading2"),
            (t("Heading 3"), "heading3"),
            (t("Plain text"), "text"),
        ],
        &[
            (t("Bulleted list"), "bullets"),
            (t("Numbered list"), "numbers"),
            (t("Insert task"), "tasks"),
            (t("Quote"), "quote"),
        ],
        &[
            (t("Code block"), "codeblock"),
            (t("Table"), "table"),
            (t("Horizontal line"), "rule"),
            (t("Web link"), "weblink"),
        ],
    ])
}
/// An icon with a word beside it, for the few controls of the window that need one.
fn beside(shown: Icon, word: &str) -> gtk::Box {
    let line = gtk::Box::new(Horizontal, 6);
    line.append(&icon(shown));
    line.append(&caption(word));
    line
}

fn with_sidebar(sidebar: &gtk::Box, content: &gtk::Box, left: bool) -> gtk::Paned {
    let pane = gtk::Paned::builder()
        .orientation(Horizontal)
        .start_child(if left { sidebar } else { content })
        .end_child(if left { content } else { sidebar })
        .resize_start_child(!left)
        .resize_end_child(left)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .wide_handle(true)
        .build();
    named(
        pane,
        if left {
            t("Sidebar")
        } else {
            t("Outline and links")
        },
    )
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
    let (session, preferences, assistant) = Session::load();
    preferences.set_language();
    request_text_input();
    let provider = gtk::CssProvider::new();
    provider.load_from_data(include_str!("style.css"));
    let typography = gtk::CssProvider::new();
    let colors = gtk::CssProvider::new();
    colors.load_from_data(&look::LIGHT.css());
    for (source, order) in [(&colors, 0), (&provider, 0), (&typography, 1)] {
        gtk::style_context_add_provider_for_display(
            &gdk::Display::default().unwrap(),
            source,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + order,
        );
    }
    let win = gtk::ApplicationWindow::builder()
        .title("Sanukite")
        .application(app)
        .default_width(1220)
        .default_height(790)
        .build();
    let rail = gtk::Box::new(Vertical, 8);
    rail.add_css_class("rail");
    let vault_name = caption("");
    vault_name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let vault_line = gtk::Box::new(Horizontal, 4);
    vault_line.append(&vault_name);
    vault_line.append(&icon(Icon::Unfold));
    let vault_button = button("", t("Switch vault   Ctrl+Alt+O"));
    vault_button.set_child(Some(&vault_line));
    vault_button.set_hexpand(true);
    vault_button.add_css_class("vault");
    let create = icon_button(Icon::NewNote, t("New note   Ctrl+N"));
    create.add_css_class("create");
    let top = gtk::Box::new(Horizontal, 6);
    top.append(&vault_button);
    top.append(&create);
    rail.append(&top);
    let query = gtk::SearchEntry::builder()
        .placeholder_text(t("Search notes"))
        .search_delay(70)
        .build();
    speak_as(&query, t("Search notes"));
    rail.append(&query);
    let count = caption(t("Notes"));
    count.add_css_class("section");
    count.set_hexpand(true);
    let folder = icon_button(Icon::NewFolder, t("New folder   Ctrl+Shift+N"));
    let more = icon_menu(
        Icon::More,
        t("More actions for notes"),
        &menu(&[
            &[(t("New note"), "new"), (t("New folder"), "new-folder")],
            &[
                (t("Open today’s note"), "daily-note"),
                (t("Bookmarks"), "bookmarks"),
                (t("Tags"), "tags"),
                (t("Graph"), "graph"),
            ],
            &[
                (t("Collapse all"), "collapse"),
                (t("Expand all"), "expand"),
                (t("Refresh index"), "refresh"),
            ],
            &[
                (t("Name (A to Z)"), "sort::name"),
                (t("Name (Z to A)"), "sort::nameDescending"),
                (t("Latest change first"), "sort::changed"),
            ],
            &[(t("Show attachments"), "attachments")],
            &[(t("Export vault…"), "export-vault")],
        ]),
    );
    let section = gtk::Box::new(Horizontal, 2);
    section.append(&count);
    section.append(&folder);
    section.append(&more);
    rail.append(&section);
    let results = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(results.clone()));
    selection.set_autoselect(false);
    selection.set_can_unselect(true);
    let factory = gtk::SignalListItemFactory::new();
    let list = gtk::ListView::new(Some(selection), Some(factory.clone()));
    // From GTK 4.12 on, Tab leaves the list, and only the arrows move in it.
    if let Some(property) = list.find_property("tab-behavior")
        && let Some(kinds) = glib::EnumClass::with_type(property.value_type())
        && let Some(item) = kinds.to_value_by_nick("item")
    {
        list.set_property_from_value("tab-behavior", &item);
    }
    speak_as(&list, t("Vault notes"));
    // What stands in the place of the list when there is nothing to list.
    let empty = gtk::Box::new(Vertical, 6);
    empty.add_css_class("empty");
    empty.set_visible(false);
    let empty_text = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .margin_bottom(4)
        .build();
    empty.append(&empty_text);
    rail.append(&empty);
    let pager = search::Pager::new(&rail, &list);
    let palette = button("", t("Commands   Ctrl+P"));
    palette.set_child(Some(&beside(Icon::Commands, t("Commands"))));
    palette.set_hexpand(true);
    speak_as(&palette, t("Commands"));
    let changes = icon_button(Icon::Changes, t("Suggested changes"));
    let badge = gtk::Label::new(None);
    badge.add_css_class("badge");
    badge.set_valign(gtk::Align::Center);
    badge.set_visible(false);
    let waiting = gtk::Box::new(Horizontal, 4);
    waiting.append(&icon(Icon::Changes));
    waiting.append(&badge);
    changes.set_child(Some(&waiting));
    let preferences_button = icon_button(Icon::Settings, t("Settings   Ctrl+,"));
    let foot = gtk::Box::new(Horizontal, 2);
    for b in [&palette, &changes, &preferences_button] {
        foot.append(b)
    }
    rail.append(&foot);
    let main = gtk::Box::new(Vertical, 0);
    main.set_hexpand(true);
    let toolbar = gtk::Box::new(Horizontal, 3);
    toolbar.add_css_class("toolbar");
    let left = icon_button(Icon::Sidebar, t("Sidebar   Ctrl+Shift+B"));
    let back = icon_button(Icon::Back, t("Back   Alt+←"));
    let forward = icon_button(Icon::Forward, t("Forward   Alt+→"));
    let right = icon_button(Icon::Outline, t("Outline and links   Ctrl+Shift+O"));
    let focus = icon_button(Icon::Focus, t("Focus mode   F11"));
    let modes = gio::Menu::new();
    for variant in [Mode::Live, Mode::Source, Mode::Split, Mode::Read] {
        let target = format!("win.view::{}", variant.action());
        modes.append(Some(variant.label()), Some(&target));
    }
    let mode = gtk::MenuButton::builder()
        .label(Mode::Live.label())
        .menu_model(&modes)
        .tooltip_text(t("View mode   Ctrl+E"))
        .build();
    mode.add_css_class("flat");
    name_mode(&mode, Mode::Live);
    if let Some(popup) = mode.popover() {
        order_keys(&popup);
    }
    hide_tip_with_menu(&mode);
    let tabs = gtk::Box::new(Horizontal, 4);
    let strip = gtk::ScrolledWindow::builder()
        .child(&tabs)
        .hexpand(true)
        // A bar would lie over the names. The edges fade where there are more tabs.
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .build();
    strip.add_css_class("strip");
    toolbar.append(&left);
    toolbar.append(&back);
    toolbar.append(&forward);
    toolbar.append(&strip);
    toolbar.append(&mode);
    toolbar.append(&focus);
    toolbar.append(&right);
    let actions = icon_menu(
        Icon::More,
        t("More actions for this note"),
        &gio::Menu::new(),
    );
    toolbar.append(&actions);
    main.append(&toolbar);
    let notice = notice::Notice::new();
    main.append(&notice.area);
    let page = gtk::Box::new(Vertical, 0);
    page.add_css_class("page");
    page.set_hexpand(true);
    let row = gtk::Box::new(Horizontal, 4);
    row.add_css_class("breadcrumb");
    let path_label = caption("");
    path_label.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    let path_button = button("", t("Rename   F2"));
    path_button.set_child(Some(&path_label));
    path_button.add_css_class("path");
    path_button.set_halign(gtk::Align::Start);
    path_button.set_hexpand(true);
    row.append(&path_button);
    let link = icon_button(Icon::Link, t("Insert link   Ctrl+K"));
    let task = icon_button(Icon::Task, t("Insert task   Ctrl+Shift+9"));
    let attach = icon_button(Icon::Attach, t("Attach file…"));
    let formatting = formatting();
    let format = icon_menu(Icon::Format, t("Formatting"), &formatting);
    if let Some(popup) = format.popover() {
        order_keys(&popup);
    }
    let tools = gtk::Box::new(Horizontal, 4);
    tools.append(&format);
    for b in [&task, &link, &attach] {
        tools.append(b)
    }
    row.append(&tools);
    page.append(&row);
    let text = sourceview5::Buffer::new(None);
    let editor = canvas::Editor::new(&text);
    let edit: sourceview5::View = editor.clone().upcast();
    // The item of GTK names keys that open the properties here, so the menu has one of its own.
    edit.set_input_hints(gtk::InputHints::NO_EMOJI);
    let find = find::FindBar::new(&text);
    page.append(&find.area);
    edit.set_auto_indent(true);
    edit.set_insert_spaces_instead_of_tabs(true);
    edit.set_left_margin(36);
    edit.set_right_margin(32);
    edit.set_top_margin(16);
    edit.set_bottom_margin(80);
    edit.add_css_class("manuscript");
    speak_as(&edit, t("Markdown editor"));
    let page_view = reader::Reader::new();
    let reader: gtk::TextView = page_view.clone().upcast();
    reader.set_editable(false);
    reader.set_cursor_visible(false);
    reader.set_wrap_mode(gtk::WrapMode::WordChar);
    reader.set_top_margin(16);
    reader.set_bottom_margin(80);
    reader.add_css_class("manuscript");
    speak_as(&reader, t("Reading view"));
    reader.buffer().set_enable_undo(false);
    let source_pane = scroll(&edit);
    let read_pane = scroll(&reader);
    // The reader sizes its tables to the pane. They must not keep the pane from getting narrower.
    read_pane.set_hscrollbar_policy(gtk::PolicyType::External);
    for pane in [&source_pane, &read_pane] {
        pane.set_size_request(120, -1);
    }
    read_pane.set_visible(false);
    let document = gtk::Paned::builder()
        .orientation(Horizontal)
        .start_child(&source_pane)
        .end_child(&read_pane)
        .resize_start_child(true)
        .resize_end_child(true)
        .vexpand(true)
        .build();
    let veil = gtk::Picture::builder()
        .visible(false)
        .can_target(false)
        .can_shrink(true)
        .content_fit(gtk::ContentFit::ScaleDown)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let layers = gtk::Overlay::builder().child(&document).build();
    veil.add_css_class("veil");
    layers.add_overlay(&veil);
    page.append(&layers);
    // The candidates for a link stand below the caret and never take the keyboard from it.
    let suggestions = gtk::Box::new(Vertical, 0);
    let candidates = gtk::Popover::builder()
        .child(&suggestions)
        .autohide(false)
        .has_arrow(false)
        .position(gtk::PositionType::Bottom)
        .halign(gtk::Align::Start)
        .can_focus(false)
        .build();
    candidates.add_css_class("candidates");
    speak_as(&candidates, t("Link suggestions"));
    candidates.set_parent(&edit);
    // A text view does not lay out the popovers that are attached to it.
    let owner = candidates.clone();
    edit.connect_destroy(move |_| owner.unparent());
    let summary = gtk::Box::new(Vertical, 0);
    summary.add_css_class("inspector");
    let sections = gtk::Box::new(Vertical, 4);
    let outline = gtk::Box::new(Vertical, 2);
    let links = gtk::Box::new(Vertical, 2);
    let back_refs = gtk::Box::new(Vertical, 2);
    let back_title = caption(t("Backlinks"));
    // A long outline scrolls by itself and leaves the room below it to the links.
    let outline_title = caption(t("Outline"));
    outline_title.add_css_class("section");
    summary.append(&outline_title);
    let outline_pane = gtk::ScrolledWindow::builder()
        .child(&outline)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(300)
        .build();
    summary.append(&outline_pane);
    for (title, block) in [(&caption(t("Links")), &links), (&back_title, &back_refs)] {
        title.add_css_class("section");
        sections.append(title);
        sections.append(block);
    }
    let mentions = search::Mentions::new();
    sections.append(&mentions.expander);
    summary.append(&scroll(&sections));
    let panes = with_sidebar(&summary, &page, false);
    let panels = panels::Panels::new([with_sidebar(&rail, &main, true), panes]);
    panels.grounds[1].add_overlay(&notice.news);
    main.append(&panels.grounds[1]);
    let chat = gtk::Box::new(Vertical, 6);
    chat.add_css_class("chat");
    chat.set_visible(false);
    let assistant = agents::Controls::new(&chat, assistant);
    let messages = gtk::Box::new(Vertical, 6);
    let screen = gtk::ScrolledWindow::builder()
        .child(&messages)
        .height_request(160)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let upper = Cell::new(0.0);
    screen.vadjustment().connect_upper_notify(move |scroll| {
        if upper.replace(scroll.upper()) <= scroll.value() + scroll.page_size() + 4.0 {
            scroll.set_value(scroll.upper() - scroll.page_size());
        }
    });
    let composer = gtk::Box::new(Horizontal, 6);
    let prompt = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(10)
        .top_margin(8)
        .build();
    speak_as(&prompt, t("Message"));
    let hint = caption(t("Message"));
    hint.add_css_class("hint");
    hint.set_can_target(false);
    hint.set_halign(gtk::Align::Start);
    hint.set_valign(gtk::Align::Start);
    let field = gtk::Overlay::builder()
        .child(
            &gtk::ScrolledWindow::builder()
                .child(&prompt)
                .height_request(58)
                .css_classes(["composer"])
                .build(),
        )
        .hexpand(true)
        .build();
    field.add_overlay(&hint);
    // Text that an input method is still composing is not in the buffer yet.
    let (shown, buffer) = (hint.clone(), prompt.buffer());
    prompt.connect_preedit_changed(move |_, text| {
        shown.set_visible(text.is_empty() && buffer.char_count() == 0);
    });
    prompt
        .buffer()
        .connect_changed(move |text| hint.set_visible(text.char_count() == 0));
    composer.append(&field);
    let app_request = gtk::ToggleButton::with_label(t("Create app"));
    app_request.set_tooltip_text(Some(t("Compare files before saving.")));
    app_request.set_valign(gtk::Align::End);
    composer.append(&app_request);
    let send = button(t("Send"), t("Send   Ctrl+Enter"));
    send.add_css_class("suggested-action");
    send.set_valign(gtk::Align::End);
    composer.append(&send);
    chat.append(&screen);
    chat.append(&composer);
    main.append(&chat);
    let status_bar = gtk::Box::new(Horizontal, 8);
    status_bar.add_css_class("status");
    let ai = button("", t("AI panel   Ctrl+`"));
    ai.set_child(Some(&beside(Icon::Spark, "AI")));
    speak_as(&ai, t("AI panel"));
    let stats = caption("");
    stats.set_hexpand(true);
    let export_status = gtk::Box::new(Horizontal, 4);
    export_status.set_visible(false);
    let state = button(t("Starting"), t("Save and sync"));
    state.set_halign(gtk::Align::End);
    status_bar.append(&ai);
    status_bar.append(&stats);
    status_bar.append(&export_status);
    status_bar.append(&state);
    main.append(&status_bar);
    win.set_child(Some(&panels.grounds[0]));
    let ui = Ui(Rc::new(Desktop {
        win,
        vault_button,
        vault_name,
        count,
        badge,
        empty,
        listed: Default::default(),
        empty_text,
        rail,
        query,
        results,
        list,
        pager,
        tabs,
        strip,
        path_label,
        tools,
        edit,
        buffer: RefCell::new(text),
        pasts: Default::default(),
        find,
        source_pane,
        read_pane,
        veil,
        dressed: Default::default(),
        reader,
        display: Default::default(),
        snapshot: Default::default(),
        live_marks: Default::default(),
        external_check: Default::default(),
        gone: Default::default(),
        missed: Default::default(),
        preview_ticket: Default::default(),
        widest_formula: Default::default(),
        shown_room: Default::default(),
        redraw_scheduled: Default::default(),
        summary,
        outline,
        outline_pane,
        marking: Default::default(),
        laid_out: Default::default(),
        styling: Default::default(),
        styled_in: Default::default(),
        panels,
        links,
        back_title,
        back_refs,
        back_ticket: Default::default(),
        mentions,
        stats,
        count_ticket: Default::default(),
        export_status,
        exporting: Cell::new(false),
        state,
        notice,
        suggestions,
        candidates,
        completion: Default::default(),
        spelling: Default::default(),
        declined: Default::default(),
        assistant,
        prompt,
        messages,
        send,
        app_request,
        chat,
        config: RefCell::new(session),
        palette: Cell::new(look::LIGHT),
        desktop: Cell::new(preferences.desktop),
        colors,
        preferences: RefCell::new(preferences),
        typography,
        page: Default::default(),
        previous: Default::default(),
        forward: Default::default(),
        closed: Default::default(),
        unread: Default::default(),
        return_result: Default::default(),
        activate_query: Default::default(),
        filenames: Default::default(),
        entries: Default::default(),
        directories: Default::default(),
        bookmarks: Default::default(),
        sources: Default::default(),
        sheets: Default::default(),
        paths: Default::default(),
        composing: Default::default(),
        committed: Default::default(),
        injecting: Default::default(),
        plain_paste: Default::default(),
        pressed: Default::default(),
        scrolling: Default::default(),
        live: Default::default(),
        folding: Default::default(),
        missing: Default::default(),
        lost: Default::default(),
        frames: Default::default(),
        words: Default::default(),
        known_photos: Default::default(),
        known_notes: Default::default(),
        photos: Default::default(),
        merges: Default::default(),
        dirty: Default::default(),
        busy: Default::default(),
        chosen: Default::default(),
        saving: Default::default(),
        syncing: Default::default(),
        subscription: Default::default(),
        waiting: Default::default(),
        generation: Default::default(),
        mode: Cell::new(Mode::Live),
        edit_mode: Cell::new(Mode::Live),
        mode_button: mode,
        spare: [forward.clone(), focus.clone()],
        close: Default::default(),
        row_turn: Default::default(),
        asked: Default::default(),
        changed_entry: Default::default(),
        tips: Default::default(),
        early_keys: Default::default(),
        restart: Default::default(),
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
        folded: Default::default(),
        status: RefCell::new(t("Saved").into()),
        sync_failure: RefCell::default(),
    }));
    for (index, sidebar) in [&ui.rail, &ui.summary].into_iter().enumerate() {
        let pane = &ui.panels.splits[index];
        // The right divider is measured from the left edge of its own pane.
        let split = pane.downgrade();
        let view = ui.clone();
        sidebar.connect_map(move |_| {
            let Some(pane) = split.upgrade() else { return };
            if view.panels.lies_over(index) {
                return;
            }
            let width = view.preferences.borrow().side_width(index);
            // The other panel may come back in the same frame and change the room of this pane.
            let frames = Cell::new(3);
            pane.add_tick_callback(move |pane, _| {
                if pane.width() <= 0 {
                    return glib::ControlFlow::Continue;
                }
                pane.set_position(if index == 0 {
                    width
                } else {
                    (pane.width() - width).max(0)
                });
                frames.set(frames.get() - 1);
                if frames.get() > 0 {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        });
        let view = ui.clone();
        let side = sidebar.clone();
        let known = Cell::new(0);
        pane.connect_position_notify(move |pane| {
            // Only a drag changes the divider alone. A window that changes its size moves it too,
            // and squeezes a panel before it folds it away.
            let resized = known.replace(pane.width()) != pane.width();
            let over = view.panels.lies_over(index);
            if side.is_mapped() && pane.width() > 0 && !resized && !over {
                let width = if index == 0 {
                    pane.position()
                } else {
                    pane.width() - pane.position()
                };
                let mut preferences = view.preferences.borrow_mut();
                preferences.keep_side_width(index, width);
            }
        });
    }
    let view = ui.clone();
    editor.draw_with(move |to, above| match above {
        true => view.paint_chosen(view.edit.upcast_ref(), to),
        false => view.paint(view.edit.upcast_ref(), to),
    });
    let view = ui.clone();
    page_view.draw_with(move |to, above| match above {
        true => view.paint_chosen(&view.reader, to),
        false => view.paint(&view.reader, to),
    });
    ui.wire_explorer(&factory);
    ui.wire_editor();
    ui.wire_find();
    ui.wire_notice();
    ui.wire_panels();
    for list in [&ui.outline, &ui.links, &ui.back_refs] {
        Ui::one_stop(list);
    }
    ui.apply_preferences();
    if let Some(settings) = gtk::Settings::default() {
        // The system can make its text larger at any time.
        let view = ui.clone();
        let heard = settings.connect_gtk_xft_dpi_notify(move |_| {
            fit_icons();
            view.apply_preferences();
        });
        let heard = Cell::new(Some(heard));
        ui.win.connect_destroy(move |_| {
            if let Some(heard) = heard.take() {
                settings.disconnect(heard);
            }
        });
    }
    ui.wire_agent();
    ui.install_commands();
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
    ui.watch_proposals();
    ui.wire(&ui.vault_button, "vault");
    ui.wire(&preferences_button, "settings");
    ui.wire(&create, "new");
    ui.wire(&folder, "new-folder");
    ui.wire(&palette, "commands");
    ui.wire(&changes, "changes");
    ui.wire(&path_button, "rename");
    ui.wire(&left, "rail");
    ui.tip(&right, "details");
    let view = ui.clone();
    right.connect_clicked(move |_| view.show_panel(&view.summary, !view.summary.is_visible()));
    ui.wire(&focus, "focus");
    ui.wire(&back, "back");
    ui.wire(&forward, "forward");
    ui.wire(&link, "link");
    ui.wire(&attach, "attach");
    ui.wire(&task, "tasks");
    ui.wire(&ai, "agent");
    ui.wire(&ui.state, "sync");
    ui.tip(&ui.mode_button, "mode");
    for button in [&ui.mode_button, &more, &format, &actions] {
        ui.lend_to_menu(button);
    }
    // The words come with the usual keys.
    if !ui.preferences.borrow().keys.is_empty() {
        ui.tell_keys();
    }
    for (label, name) in [
        (t("New note"), "new"),
        (t("Open folder…"), "open-folder"),
        (t("Set up sync"), "sync"),
    ] {
        let start = button(label, label);
        start.set_has_tooltip(false);
        ui.wire(&start, name);
        ui.empty.append(&start);
    }
    let view = ui.clone();
    actions.set_create_popup_func(move |button| {
        button.set_menu_model(Some(&view.note_actions()));
        if let Some(popup) = button.popover() {
            order_keys(&popup);
        }
    });
    let view = ui.clone();
    ui.win.connect_realize(move |win| {
        let view = view.clone();
        if let Some(surface) = win.surface() {
            surface.connect_layout(move |_, width, height| view.fold(width, height));
        }
    });
    ui.edit.set_editable(false);
    ui.win.present();
    ui.spawn(|ui| async move { ui.startup().await });
    ui.spawn(|ui| async move { ui.follow_desktop().await });
}

impl Ui {
    pub fn spawn<F>(&self, run: impl FnOnce(Ui) -> F + 'static)
    where
        F: Future<Output = Result<()>> + 'static,
    {
        let ui = self.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = run(ui.clone()).await {
                ui.report(&e.to_string());
            }
        });
    }
    /// What the open note can have done to it. A note without a file has no place yet.
    fn note_actions(&self) -> gio::Menu {
        let find: &[_] = &[(t("Find in note"), "find"), (t("Replace"), "replace")];
        let insert: &[_] = &[
            (t("Properties"), "properties"),
            (t("Insert template…"), "template"),
        ];
        let page = self.page.borrow();
        if page.version.is_empty() {
            return menu(&[find, insert, &[(t("Drafts and history"), "recovery")]]);
        }
        menu(&[
            find,
            &[
                (t("Rename…"), "rename"),
                (t("Move to…"), "move"),
                (t("Duplicate"), "duplicate"),
                (self.bookmark_label(&page.path), "bookmark"),
            ],
            &[
                (t("Copy link"), "copy-link"),
                (t("Copy path"), "copy-path"),
                (t("Show in file manager"), "reveal"),
            ],
            insert,
            &[(t("Drafts and history"), "recovery")],
            &[(t("Delete…"), "delete")],
        ])
    }
    /// A narrow window keeps its room for the note. The panels come back with the room, as they
    /// were, and their buttons show them at any width.
    fn fold(&self, width: i32, height: i32) {
        let resized = self.laid_out.replace((width, height)) != (width, height);
        if resized {
            // The window is being laid out right now.
            let ui = self.clone();
            glib::idle_add_local_once(move || {
                ui.arrange_for_width();
                ui.size_outline();
            });
        }
        if self.focus_layout.get().is_some() {
            return;
        }
        let mut folded = self.folded.get();
        // Larger text can leave no room beside the note in a window that is wide otherwise. A
        // panel never comes back to lie over the text.
        let covers = self.lying_at(width);
        for (index, (panel, room)) in [(&self.rail, 780), (&self.summary, 1050)]
            .into_iter()
            .enumerate()
        {
            let change = match folded[index] {
                None if width < room || resized && covers[index] => {
                    folded[index] = Some(panel.is_visible());
                    false
                }
                Some(before) if width >= room && !covers[index] => {
                    folded[index] = None;
                    before
                }
                _ => continue,
            };
            let panel = panel.clone();
            glib::idle_add_local_once(move || panel.set_visible(change));
        }
        self.folded.set(folded);
    }
    /// The tip of this one names the keys of a command, whichever they are.
    pub fn tip(&self, widget: &impl IsA<gtk::Widget>, name: &'static str) {
        self.tips.borrow_mut().push((widget.clone().upcast(), name));
    }
    pub fn wire(&self, b: &gtk::Button, name: &'static str) {
        self.tip(b, name);
        let ui = self.clone();
        b.connect_clicked(move |_| ui.dispatch(name));
    }
    pub fn root(&self) -> PathBuf {
        self.config.borrow().root.clone()
    }
    pub async fn call(&self, operation: &str, args: Value) -> Result<Value> {
        Self::call_at(&self.root(), operation, args).await
    }
    pub(crate) async fn call_at(root: &Path, operation: &str, mut args: Value) -> Result<Value> {
        args["op"] = json!(operation);
        args["root"] = json!(root);
        gio::spawn_blocking(move || sanukite::execute(&args))
            .await
            .map_err(|_| anyhow::anyhow!(t("Core process stopped.")))?
    }
}
