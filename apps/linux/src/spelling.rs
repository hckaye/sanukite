//! The spell check of the editor. Enchant finds the dictionaries that are on this computer. It is
//! opened when the first words are looked up, and without it nothing else changes. Only the words
//! in sight are looked up, once the writing rests.
use super::*;
use glib::translate::FromGlibPtrFull;
use gtk::pango;
use libc::dlsym;
use std::{
    collections::HashSet,
    ffi::{CStr, CString, c_char, c_int, c_void},
    sync::{Arc, Mutex, OnceLock},
};

type Raw = *mut c_void;
type Text = *const c_char;
type Tell = unsafe extern "C" fn(tag: Text, name: Text, about: Text, file: Text, found: Raw);

// The signatures follow enchant.h of Enchant 2.
webkit::signatures! {
    fn enchant_broker_init() -> Raw;
    fn enchant_broker_free(Raw);
    fn enchant_broker_list_dicts(Raw, Tell, Raw);
    fn enchant_broker_request_dict(Raw, Text) -> Raw;
    fn enchant_broker_free_dict(Raw, Raw);
    fn enchant_dict_check(Raw, Text, isize) -> c_int;
    fn enchant_dict_suggest(Raw, Text, isize, *mut usize) -> *mut *mut c_char;
    fn enchant_dict_free_string_list(Raw, *mut *mut c_char);
    fn enchant_dict_add(Raw, Text, isize);
    fn enchant_get_user_config_dir() -> *mut c_char;
}

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    if let Some(library) = LIBRARY.get() {
        return Some(library);
    }
    // One that is missing can be installed while the program runs.
    let handle = unsafe { libc::dlopen(c"libenchant-2.so.2".as_ptr(), libc::RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    let library = unsafe { Library::load(handle) }?;
    Some(LIBRARY.get_or_init(|| library))
}

/// How long the page rests before its words are looked up. Typing waits for its own pause first.
const PAUSE: Duration = Duration::from_millis(100);
/// A menu opens without suggestions that take longer.
const PATIENCE: Duration = Duration::from_millis(1500);
const SUGGESTIONS: usize = 5;
/// The most marks at once. More are on a page in a language that has no dictionary here.
const MARKS: usize = 800;
/// How many of them are made at a time. Each can have its line laid out again.
const PIECE: usize = 80;
const TAG: &str = "misspelled";

/// Writing that has no spaces or that no dictionary of this kind is for.
fn apart(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

fn accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

/// Whether a word can have this character. Those with a digit or a line are names, not words.
fn joins(c: char) -> bool {
    (c.is_alphanumeric() || c == '_' || accent(c)) && !apart(c)
}

#[derive(Debug, PartialEq)]
struct Word {
    start: usize,
    end: usize,
    text: String,
}

/// An address, the path of a file or the name of a character, and no words.
fn address(part: &[char]) -> bool {
    let text: String = part.iter().collect();
    let begin = text.trim_start_matches(['(', '"', '\'', '[', '<']);
    let between = |sign: char| {
        let mut all = part.windows(3);
        all.any(|w| w[1] == sign && w[0].is_alphanumeric() && w[2].is_alphanumeric())
    };
    text.contains("://")
        || ["/", "~/", "./", "../"]
            .iter()
            .any(|s| begin.starts_with(s))
        || between('.')
        || between('@')
        || text.split('&').skip(1).any(|rest| {
            let name = rest.split(';').next().unwrap_or_default();
            name.len() < rest.len() && !name.is_empty() && name.chars().all(char::is_alphanumeric)
        })
}

/// Takes out the tags of HTML and the kinds of callouts.
fn cover_tags(text: &[char], out: &mut [bool]) {
    let mut at = 0;
    while at + 2 < text.len() {
        let end = match (text[at], text[at + 1]) {
            ('<', c) if c.is_ascii_alphabetic() || c == '/' => '>',
            ('[', '!') if text[at + 2].is_alphabetic() => ']',
            _ => {
                at += 1;
                continue;
            }
        };
        let rest = text[at + 1..].iter().take(2000);
        let length = rest.take_while(|c| **c != end && **c != '<').count();
        let last = at + 1 + length;
        if text.get(last) == Some(&end) {
            out[at..=last].fill(true);
            at = last;
        }
        at += 1;
    }
}

/// The words of a text that a dictionary can know, by their places in characters. Nothing is
/// taken from the places that are out.
fn words(text: &str, out: &[(usize, usize)]) -> Vec<Word> {
    let text: Vec<char> = text.chars().collect();
    let mut covered = vec![false; text.len()];
    for &(from, to) in out {
        let to = to.min(text.len());
        covered[from.min(to)..to].fill(true);
    }
    cover_tags(&text, &mut covered);
    let mut found = vec![];
    let ends = |at: usize| covered[at] || text[at].is_whitespace() || apart(text[at]);
    let mut at = 0;
    while at < text.len() {
        if ends(at) {
            at += 1;
            continue;
        }
        let end = (at..text.len()).find(|n| ends(*n)).unwrap_or(text.len());
        if !address(&text[at..end]) {
            words_of(&text, at, end, &mut found);
        }
        at = end;
    }
    found
}

fn words_of(text: &[char], from: usize, to: usize, found: &mut Vec<Word>) {
    let inner = |n: usize| {
        matches!(text[n], '\'' | '’')
            && n > from
            && n + 1 < to
            && (text[n - 1].is_alphabetic() || accent(text[n - 1]))
            && text[n + 1].is_alphabetic()
    };
    let mut at = from;
    while at < to {
        if !joins(text[at]) {
            at += 1;
            continue;
        }
        let (mut start, mut end) = (at, at);
        while end < to && (joins(text[end]) || inner(end)) {
            end += 1;
        }
        at = end;
        // Signs of emphasis can stand inside a word, and its parts are no words.
        let sign = |c: &&char| matches!(**c, '*' | '~' | '=' | '`');
        let before = text[..start].iter().rev().skip_while(sign).next();
        let after = text[end..].iter().skip_while(sign).next();
        let signs = |near: Option<&char>, next: Option<&char>| {
            next.is_some_and(|c| sign(&c)) && near.is_some_and(|c| joins(*c) && *c != '_')
        };
        if signs(before, text[..start].last()) || signs(after, text.get(end)) {
            continue;
        }
        while start < end && text[start] == '_' {
            start += 1;
        }
        while end > start && text[end - 1] == '_' {
            end -= 1;
        }
        let word = &text[start..end];
        if wanted(word) {
            let text = word.iter().map(|c| if *c == '’' { '\'' } else { *c });
            found.push(Word {
                start,
                end,
                text: text.collect(),
            });
        }
    }
}

/// Single letters, abbreviations in capitals and names with digits or lines are left alone.
fn wanted(word: &[char]) -> bool {
    let letters = word.iter().filter(|c| !accent(**c)).count();
    if letters < 2 || word.iter().any(|c| *c == '_' || c.is_numeric()) {
        return false;
    }
    let stem = word.strip_suffix(&['s']).unwrap_or(word);
    let stem = stem.strip_suffix(&['\'']).unwrap_or(stem);
    let stem = stem.strip_suffix(&['’']).unwrap_or(stem);
    let capital = |c: &char| c.is_uppercase() || accent(*c);
    stem.len() < 2 || !stem.iter().all(capital)
}

/// The parts of a line of the properties that hold tags: the value of `tags`, and the list below.
fn tag_lines(text: &str) -> Vec<(usize, usize)> {
    let (mut found, mut at, mut inside) = (vec![], 0, false);
    for line in text.split_inclusive('\n') {
        let length = line.chars().count();
        if !line.starts_with([' ', '\t', '-', '#']) {
            let name = line.split(':').next().unwrap_or_default();
            inside = matches!(name.trim().to_lowercase().as_str(), "tags" | "tag");
        }
        if inside {
            found.push((at, at + length));
        }
        at += length;
    }
    found
}

/// What of a link is no prose: where it leads. Its words stay, as in `[words](address)` and
/// `[[note|words]]`.
fn link_ends(link: &str) -> (usize, usize) {
    let place = |byte: usize| link[..byte].chars().count();
    let whole = (0, link.chars().count());
    if link.starts_with("[[") {
        link.find('|').map_or(whole, |bar| (0, place(bar)))
    } else if link.starts_with('[') {
        let end = link.rfind("](").or_else(|| link.rfind("]["));
        end.map_or(whole, |end| (place(end), whole.1))
    } else {
        whole
    }
}

fn language(tag: &str) -> &str {
    tag.split(['_', '-']).next().unwrap_or(tag)
}

/// The languages that someone has set, the first ones first, as `de_DE`.
fn user_languages() -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for name in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        let value = std::env::var(name).unwrap_or_default();
        all.extend(value.split(':').map(str::to_owned));
    }
    all.extend(glib::language_names().iter().map(|n| n.to_string()));
    let mut found = vec![];
    for name in all {
        let tag = name.split(['.', '@']).next().unwrap_or_default();
        if !matches!(tag, "" | "C" | "POSIX") && !found.iter().any(|f| f == tag) {
            found.push(tag.to_owned());
        }
    }
    found
}

/// The dictionaries to ask for these languages and for English, and the first language without one.
fn choose(wanted: &[String], there: &[String]) -> (Vec<String>, Option<String>) {
    let mut chosen: Vec<String> = vec![];
    let mut missing = None;
    for tag in wanted.iter().map(String::as_str).chain(["en"]) {
        let name = language(tag);
        // Their words are not looked up.
        if matches!(name, "ja" | "zh" | "ko") {
            continue;
        }
        let exact = there.iter().find(|t| *t == tag && *t != name);
        if exact.is_none() && chosen.iter().any(|t| language(t) == name) {
            continue;
        }
        let home = match name {
            "en" => "en_US".to_owned(),
            _ => format!("{name}_{}", name.to_uppercase()),
        };
        let near = |t: &&String| language(t) == name && !t.contains('-');
        let found = exact
            .or_else(|| there.iter().find(|t| **t == home))
            .or_else(|| there.iter().find(|t| *t == name))
            .or_else(|| there.iter().filter(near).min());
        match found {
            Some(tag) if !chosen.contains(tag) => chosen.push(tag.clone()),
            Some(_) => {}
            None => {
                missing.get_or_insert(tag.to_owned());
            }
        }
    }
    (chosen, missing)
}

/// What has to be installed first.
#[derive(Debug, PartialEq)]
enum Lack {
    Library,
    Dictionary(String),
}

impl Lack {
    fn words(&self) -> String {
        match self {
            Self::Library => t("Spell check needs Enchant. Install libenchant-2-2 and a dictionary such as hunspell-en-us with your package manager.").to_owned(),
            Self::Dictionary(tag) => {
                let name = if language(tag) == "en" { t("English") } else { tag };
                tr!(
                    "No dictionary for {0}. Install one such as hunspell-en-us with your package manager.",
                    name
                )
            }
        }
    }
}

/// The dictionaries. Enchant serves one caller at a time, so whoever asks holds the lock of this.
struct Speller {
    library: &'static Library,
    broker: Raw,
    dictionaries: Vec<(Raw, pango::Language)>,
}
// Nothing in Enchant belongs to the thread that made it.
unsafe impl Send for Speller {}

unsafe extern "C" fn note_tag(tag: Text, _: Text, _: Text, _: Text, found: Raw) {
    let found = unsafe { &mut *found.cast::<Vec<String>>() };
    if !tag.is_null() {
        found.push(
            unsafe { CStr::from_ptr(tag) }
                .to_string_lossy()
                .into_owned(),
        );
    }
}

impl Speller {
    fn open(languages: &[String]) -> (Option<Self>, Option<Lack>) {
        let Some(library) = library() else {
            return (None, Some(Lack::Library));
        };
        let broker = unsafe { (library.enchant_broker_init)() };
        if broker.is_null() {
            return (None, Some(Lack::Library));
        }
        let mut speller = Self {
            library,
            broker,
            dictionaries: vec![],
        };
        let mut there: Vec<String> = vec![];
        unsafe {
            (library.enchant_broker_list_dicts)(broker, note_tag, (&raw mut there).cast());
        }
        let (chosen, missing) = choose(languages, &there);
        for tag in chosen {
            let Ok(name) = CString::new(tag.as_str()) else {
                continue;
            };
            let found = unsafe { (library.enchant_broker_request_dict)(broker, name.as_ptr()) };
            if !found.is_null() {
                let language = pango::Language::from_string(&tag);
                speller.dictionaries.push((found, language));
            }
        }
        (Some(speller), missing.map(Lack::Dictionary))
    }

    /// Those for the letters of this word. Without one nobody can say that it is wrong.
    fn judges(&self, word: &str) -> impl Iterator<Item = Raw> {
        let first = word.chars().next().unwrap_or(' ');
        // GLib has a newer function for it, and Pango no way to take its answer.
        #[allow(deprecated)]
        let script = pango::Script::for_unichar(first);
        let all = self.dictionaries.iter();
        all.filter(move |(_, language)| language.includes_script(script))
            .map(|(dictionary, _)| *dictionary)
    }

    fn wrong(&self, word: &str) -> bool {
        let Ok(text) = CString::new(word) else {
            return false;
        };
        let mut wrong = false;
        for dictionary in self.judges(word) {
            let length = word.len() as isize;
            let answer =
                unsafe { (self.library.enchant_dict_check)(dictionary, text.as_ptr(), length) };
            // Less than 0 is an error, and that is not the fault of the word.
            if answer <= 0 {
                return false;
            }
            wrong = true;
        }
        wrong
    }

    fn suggest(&self, word: &str) -> Vec<String> {
        let Ok(text) = CString::new(word) else {
            return vec![];
        };
        let mut found: Vec<String> = vec![];
        for dictionary in self.judges(word) {
            let mut count = 0;
            unsafe {
                let length = word.len() as isize;
                let list = (self.library.enchant_dict_suggest)(
                    dictionary,
                    text.as_ptr(),
                    length,
                    &mut count,
                );
                if list.is_null() {
                    continue;
                }
                for index in 0..count.min(SUGGESTIONS) {
                    let word = CStr::from_ptr(*list.add(index)).to_string_lossy();
                    if !found.iter().any(|known| *known == word) {
                        found.push(word.into_owned());
                    }
                }
                (self.library.enchant_dict_free_string_list)(dictionary, list);
            }
        }
        found.truncate(SUGGESTIONS);
        found
    }

    /// Puts a word into the list of its own that someone has for the first of these languages.
    fn add(&self, word: &str) -> Result<()> {
        let text = CString::new(word)?;
        let Some(dictionary) = self.judges(word).next() else {
            return Ok(());
        };
        // Enchant says nothing when it cannot write the list. It knows the word until it ends.
        let folder = unsafe {
            (self.library.enchant_dict_add)(dictionary, text.as_ptr(), word.len() as isize);
            Option::<glib::GString>::from_glib_full((self.library.enchant_get_user_config_dir)())
        };
        tempfile::tempfile_in(folder.context(t("Settings folder not found."))?)?;
        Ok(())
    }
}

impl Drop for Speller {
    fn drop(&mut self) {
        unsafe {
            for (dictionary, _) in &self.dictionaries {
                (self.library.enchant_broker_free_dict)(self.broker, *dictionary);
            }
            (self.library.enchant_broker_free)(self.broker);
        }
    }
}

/// None until the first words come. It is opened away from the window, as reading a dictionary
/// takes a moment.
#[derive(Default)]
enum Desk {
    #[default]
    Closed,
    Open(Option<Speller>),
}

#[derive(Default)]
pub(crate) struct Spelling {
    on: Cell<bool>,
    desk: RefCell<Arc<Mutex<Desk>>>,
    /// A look at the page is about to begin, and the number of the last one.
    waits: Cell<bool>,
    ticket: Cell<u64>,
    /// The version of the text in which the writing rested.
    rested: Cell<u64>,
    /// Someone wrote since the last look.
    typed: Cell<bool>,
    /// The word that is still written. It gets its mark when the caret leaves it.
    held: Cell<Option<(i32, i32)>>,
    /// Words that are left alone for as long as the program runs, in small letters.
    ignored: RefCell<HashSet<String>>,
    /// What the menu that opens now offers for the word.
    offered: RefCell<Option<Offer>>,
}

#[derive(Clone)]
struct Offer {
    place: (i32, i32),
    generation: u64,
    word: String,
    suggestions: Vec<String>,
}

/// The places that have the mark, in their order.
fn marked(buffer: &gtk::TextBuffer, tag: &gtk::TextTag) -> Vec<(i32, i32)> {
    let mut found = vec![];
    let mut at = buffer.start_iter();
    while at.starts_tag(Some(tag)) || at.forward_to_tag_toggle(Some(tag)) && !at.is_end() {
        let start = at.offset();
        at.forward_to_tag_toggle(Some(tag));
        found.push((start, at.offset()));
    }
    found
}

impl Ui {
    /// The mark is a tag of the editor alone. It is no part of the text or of its history.
    pub fn wire_spelling(&self) {
        self.text().create_tag(Some(TAG), &[]);
    }

    fn spelling_tag(&self) -> Option<gtk::TextTag> {
        self.text().tag_table().lookup(TAG)
    }

    /// Follows the setting and the colors of the window.
    pub fn show_spelling(&self, on: bool) {
        let Some(tag) = self.spelling_tag() else {
            return;
        };
        let color = look::color(self.palette.get().danger);
        tag.set_underline_rgba(Some(&color));
        // This also clears the notes of other tabs.
        tag.set_underline(if on {
            pango::Underline::Error
        } else {
            pango::Underline::None
        });
        if self.spelling.on.replace(on) == on {
            return;
        }
        if !on {
            self.spelling.desk.take();
            self.spelling.held.take();
            self.mark_words(&[]);
        }
        self.spell_soon();
    }

    /// The writing rests, and the looks of the text are known.
    pub fn spell_rested(&self) {
        self.spelling.rested.set(self.generation.get());
        self.spell_soon();
    }

    /// Takes the mark off a word as soon as someone writes in it.
    pub fn spell_typed(&self) {
        if !self.spelling.on.get() {
            return;
        }
        self.spelling.typed.set(true);
        // A letter that comes behind the last one of a word belongs to it.
        let mut caret = self.text().iter_at_offset(self.text().cursor_position());
        if caret.backward_char() && !joins(caret.char()) {
            caret.forward_char();
        }
        let caret = caret.offset();
        if let (Some(tag), Some((from, to))) = (self.spelling_tag(), self.marked_at(caret, caret)) {
            self.text().remove_tag(&tag, &from, &to);
        }
    }

    /// The caret moved. The word that it left is finished.
    pub fn spell_left(&self) {
        if let Some((start, end)) = self.spelling.held.get()
            && !(start..=end).contains(&self.text().cursor_position())
        {
            self.spelling.held.take();
            self.spell_soon();
        }
    }

    /// Looks at the words in sight when nothing else is to do.
    pub fn spell_soon(&self) {
        if !self.spelling.on.get() || self.spelling.waits.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(PAUSE, move || {
            glib::idle_add_local_once(move || {
                ui.spelling.waits.set(false);
                ui.spell_visible();
            });
        });
    }

    fn can_spell(&self, generation: u64) -> bool {
        self.spelling.on.get()
            && generation == self.generation.get()
            && !self.composing.get()
            && !self.injecting.get()
            && !self.close.get()
            && self.mode.get() != Mode::Read
    }

    fn spell_visible(&self) {
        let generation = self.generation.get();
        // Someone who writes on comes here again after the next pause.
        if !self.can_spell(generation)
            || self.spelling.rested.get() != generation
            || self.display.borrow().generation() != generation
        {
            return;
        }
        let area = self.edit.visible_rect();
        if !self.edit.is_mapped() || area.height() <= 0 {
            return;
        }
        let margin = (area.height() / 3).max(100);
        let (first, _) = self.edit.line_at_y((area.y() - margin).max(0));
        let (mut last, _) = self.edit.line_at_y(area.y() + area.height() + margin);
        last.forward_line();
        let mut found = self.visible_words(first.offset(), last.offset());

        let caret = self.text().cursor_position();
        let caret = (!self.text().has_selection()).then_some(caret);
        let at = found.iter().map(|(place, _)| *place);
        let at = caret.and_then(|caret| {
            let mut at = at;
            at.find(|(start, end)| (*start..=*end).contains(&caret))
        });
        if self.spelling.typed.take() {
            self.spelling.held.set(at);
        } else if self.spelling.held.get() != at {
            self.spelling.held.take();
        }
        let held = self.spelling.held.get();
        {
            let ignored = self.spelling.ignored.borrow();
            found.retain(|(place, word)| {
                Some(*place) != held && !ignored.contains(&word.to_lowercase())
            });
        }
        let ticket = self.spelling.ticket.get() + 1;
        self.spelling.ticket.set(ticket);
        if found.is_empty() {
            self.mark_words(&[]);
            return;
        }
        self.spawn(move |ui| async move {
            let wrong = ui.ask_speller(move |speller| {
                let wrong = found.into_iter().filter(|(_, word)| speller.wrong(word));
                let places: Vec<_> = wrong.map(|(place, _)| place).take(MARKS).collect();
                places
            });
            let wrong = wrong.await.unwrap_or_default();
            while ui.can_spell(generation)
                && ui.spelling.ticket.get() == ticket
                && ui.mark_words(&wrong)
            {
                glib::timeout_future(Duration::from_millis(1)).await;
            }
            Ok(())
        });
    }

    /// The words between two places of the note, without what is no prose.
    fn visible_words(&self, first: i32, last: i32) -> Vec<((i32, i32), String)> {
        let buffer = self.text();
        let layout = self.display.borrow();
        let mut found = vec![];
        for (from, to) in short_lines(buffer.upcast_ref(), first, last) {
            let text = buffer.text(&from, &to, true);
            let (start, end) = (from.offset(), to.offset());
            let inside = |(a, b): (i32, i32)| (a.clamp(start, end), b.clamp(start, end));
            let part = |(a, b): (i32, i32)| {
                buffer.text(&buffer.iter_at_offset(a), &buffer.iter_at_offset(b), true)
            };
            let within = |place: i32, (a, b): (usize, usize)| (place + a as i32, place + b as i32);
            let mut out = layout.no_prose(start, end);
            for link in layout.link_places(start, end) {
                // One that began above is in sight only in part.
                let whole = inside(link);
                let ends = link_ends(&part(whole));
                out.push(if whole == link {
                    within(whole.0, ends)
                } else {
                    whole
                });
            }
            if let Some(top) = layout.properties() {
                let top = inside(top);
                let tags = tag_lines(&part(top));
                out.extend(tags.into_iter().map(|place| within(top.0, place)));
            }
            let out = out.into_iter().map(inside);
            let out: Vec<_> = out
                .map(|(a, b)| ((a - start) as usize, (b - start) as usize))
                .collect();
            let all = words(&text, &out).into_iter();
            found.extend(all.map(|word| (within(start, (word.start, word.end)), word.text)));
        }
        found
    }

    /// Asks away from the window. None without a dictionary.
    async fn ask_speller<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&Speller) -> T + Send + 'static,
    ) -> Option<T> {
        let desk = self.spelling.desk.borrow().clone();
        let languages = user_languages();
        let answer = gio::spawn_blocking(move || {
            let mut desk = desk.lock().ok()?;
            if let Desk::Closed = *desk {
                *desk = Desk::Open(Speller::open(&languages).0);
            }
            match &*desk {
                Desk::Open(Some(speller)) => Some(ask(speller)),
                _ => None,
            }
        });
        answer.await.ok().flatten()
    }

    /// Marks these places and no others. Only what differs is touched, so the lines stay as they
    /// are laid out. True when some are left for the next time.
    fn mark_words(&self, wrong: &[(i32, i32)]) -> bool {
        let Some(tag) = self.spelling_tag() else {
            return false;
        };
        let buffer = self.text();
        let at = |n: i32| buffer.iter_at_offset(n);
        let now = marked(buffer.upcast_ref(), &tag);
        for place in now.iter().filter(|place| !wrong.contains(place)) {
            buffer.remove_tag(&tag, &at(place.0), &at(place.1));
        }
        let mut new = wrong.iter().filter(|place| !now.contains(place));
        for place in new.by_ref().take(PIECE) {
            buffer.apply_tag(&tag, &at(place.0), &at(place.1));
        }
        new.next().is_some()
    }

    /// The marked word that the caret touches or that is selected.
    fn marked_word(&self) -> Option<(gtk::TextIter, gtk::TextIter)> {
        let (low, high) = self.chosen();
        self.marked_at(low, high)
    }

    fn marked_at(&self, low: i32, high: i32) -> Option<(gtk::TextIter, gtk::TextIter)> {
        let tag = self.spelling_tag().filter(|_| self.spelling.on.get())?;
        let mut start = self.text().iter_at_offset(low);
        if !start.has_tag(&tag) && !start.ends_tag(Some(&tag)) {
            return None;
        }
        if !start.starts_tag(Some(&tag)) {
            start.backward_to_tag_toggle(Some(&tag));
        }
        let mut end = start;
        end.forward_to_tag_toggle(Some(&tag));
        (high <= end.offset()).then_some((start, end))
    }

    /// Opens the menu of the text a moment later, when it is for a marked word, with what the
    /// dictionary suggests.
    pub fn menu_waits(&self, place: Option<(i32, i32)>) -> bool {
        if self.spelling.offered.borrow().is_some() {
            return false;
        }
        let Some((from, to)) = self.marked_word() else {
            return false;
        };
        let shown = self.text().text(&from, &to, true).to_string();
        let mut offer = Offer {
            place: (from.offset(), to.offset()),
            generation: self.generation.get(),
            word: shown.replace('’', "'"),
            suggestions: vec![],
        };
        self.spawn(move |ui| async move {
            let word = offer.word.clone();
            let answer = ui.ask_speller(move |speller| speller.suggest(&word));
            let answer = glib::future_with_timeout(PATIENCE, answer).await;
            offer.suggestions = answer.ok().flatten().unwrap_or_default();
            if shown.contains('’') {
                for word in &mut offer.suggestions {
                    *word = word.replace('\'', "’");
                }
            }
            if offer.generation == ui.generation.get() {
                ui.spelling.offered.replace(Some(offer));
                ui.text_menu(place);
                ui.spelling.offered.take();
            }
            Ok(())
        });
        true
    }

    /// The first items of the menu for a marked word.
    pub fn add_spelling(&self, menu: &gio::Menu, actions: &gio::SimpleActionGroup) {
        let Some(offer) = self.spelling.offered.take() else {
            return;
        };
        let add = |part: &gio::Menu, id: &str, label: &str, act: Box<dyn Fn(&Ui)>| {
            let action = gio::SimpleAction::new(id, None);
            let ui = self.clone();
            action.connect_activate(move |_, _| act(&ui));
            actions.add_action(&action);
            // A line before a letter would name a key.
            part.append(Some(&label.replace('_', "__")), Some(&format!("text.{id}")));
        };
        let suggestions = gio::Menu::new();
        for (index, word) in offer.suggestions.iter().enumerate() {
            let (offer, with) = (offer.clone(), word.clone());
            let id = format!("suggestion{index}");
            let act = Box::new(move |ui: &Ui| ui.correct(&offer, &with));
            add(&suggestions, &id, word, act);
        }
        menu.append_section(None, &suggestions);
        let keep = gio::Menu::new();
        let word = offer.word.clone();
        let learn = Box::new(move |ui: &Ui| ui.learn(word.clone()));
        add(&keep, "learn", t("Add to dictionary"), learn);
        let ignore = Box::new(move |ui: &Ui| ui.ignore(&offer.word));
        add(&keep, "ignore", t("Ignore"), ignore);
        menu.append_section(None, &keep);
    }

    /// Writes another word in the place of this one, as one step of undo.
    fn correct(&self, offer: &Offer, with: &str) {
        if offer.generation != self.generation.get() || !self.can_edit() {
            return;
        }
        let text = self.text();
        let at = |n: i32| text.iter_at_offset(n);
        text.begin_user_action();
        text.delete(&mut at(offer.place.0), &mut at(offer.place.1));
        text.insert(&mut at(offer.place.0), with);
        text.place_cursor(&at(offer.place.0 + with.chars().count() as i32));
        text.end_user_action();
        self.edit.grab_focus();
    }

    fn learn(&self, word: String) {
        self.spawn(move |ui| async move {
            let added = word.clone();
            let answer = ui.ask_speller(move |speller| speller.add(&added)).await;
            ui.spell_soon();
            if let Some(Err(error)) = answer {
                bail!(tr!(
                    "Could not add “{0}” to the dictionary. {1}",
                    word,
                    error
                ));
            }
            Ok(())
        });
    }

    fn ignore(&self, word: &str) {
        let mut ignored = self.spelling.ignored.borrow_mut();
        ignored.insert(word.to_lowercase());
        self.spell_soon();
    }

    /// Says below the switch of the settings what has to be installed first.
    pub fn note_dictionaries(&self, row: &gtk::Widget) {
        let Some(group) = row.parent().and_downcast::<gtk::Box>() else {
            return;
        };
        let note = commands::message("");
        note.set_selectable(false);
        note.set_max_width_chars(40);
        note.add_css_class("explains");
        note.set_visible(false);
        group.insert_child_after(&note, Some(row));
        // The search of the settings hides the row.
        let below = note.clone();
        row.connect_visible_notify(move |row| {
            below.set_visible(row.get_visible() && !below.text().is_empty());
        });
        let row = row.clone();
        self.spawn(move |ui| async move {
            let languages = user_languages();
            let found = gio::spawn_blocking(move || {
                let (speller, lack) = Speller::open(&languages);
                (speller.is_some_and(|s| !s.dictionaries.is_empty()), lack)
            });
            let Ok((some, lack)) = found.await else {
                return Ok(());
            };
            if let Some(lack) = lack {
                note.set_text(&lack.words());
                note.set_visible(row.get_visible());
            }
            if some {
                // They can have come after the first look for them.
                ui.spelling.desk.take();
                ui.spell_soon();
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<String> {
        words(text, &[]).into_iter().map(|word| word.text).collect()
    }

    #[test]
    fn a_text_is_cut_into_words() {
        assert_eq!(
            cut("The tide, (again) rises."),
            ["The", "tide", "again", "rises"]
        );
        assert_eq!(
            cut("don't 'quote' the dogs' l’heure"),
            ["don't", "quote", "the", "dogs", "l'heure"]
        );
        assert_eq!(cut("well-known and/or"), ["well", "known", "and", "or"]);
        assert_eq!(cut("wait...what —yes"), ["wait", "what", "yes"]);
        assert_eq!(cut("cafe\u{301} über"), ["cafe\u{301}", "über"]);
        assert_eq!(cut(""), Vec::<String>::new());
        let found = words("海 on the béach", &[]);
        let places: Vec<_> = found.iter().map(|word| (word.start, word.end)).collect();
        assert_eq!(places, [(2, 4), (5, 8), (9, 14)]);
    }

    #[test]
    fn what_no_dictionary_knows_is_left_out() {
        // Writing without spaces, and the words of another one beside it.
        assert_eq!(
            cut("砂浜のカメラとlinuxを見る。한국어 中文 ＡＢＣ"),
            ["linux"]
        );
        assert_eq!(cut("3 2027 v2 h2o snake_case a I"), Vec::<String>::new());
        assert_eq!(cut("NASA PDFs PDF's GTK As Is"), ["As", "Is"]);
        assert_eq!(
            cut("see https://example.com/teh or www.example.com, me@example.com and main.rs"),
            ["see", "or", "and"]
        );
        assert_eq!(
            cut("in /usr/share/dict ~/notes ./run or (/etc)"),
            ["in", "or"]
        );
        assert_eq!(cut("a&nbsp;b R&D AT&T; &copy; it"), ["it"]);
        assert_eq!(
            cut("<div class=\"teh\">text</div> 1 < two"),
            ["text", "two"]
        );
        assert_eq!(cut("> [!warning] Mind"), ["Mind"]);
    }

    #[test]
    fn signs_of_emphasis_do_not_split_a_word() {
        assert_eq!(
            cut("**bold** _slanted_ ==marked== ~~gone~~"),
            ["bold", "slanted", "marked", "gone"]
        );
        assert_eq!(cut("**be**ginning and re*mark*able"), ["and"]);
        assert_eq!(cut("**word**を"), ["word"]);
    }

    /// What is looked up in a whole note, as the parser sees it.
    fn prose(note: &str) -> Vec<String> {
        let layout = Presentation::parse(note, "note.md", 1);
        let length = note.chars().count() as i32;
        let part = |(a, b): (i32, i32)| -> String {
            note.chars()
                .skip(a as usize)
                .take((b - a) as usize)
                .collect()
        };
        let mut out: Vec<(usize, usize)> = (layout.no_prose(0, length).into_iter())
            .map(|(a, b)| (a as usize, b as usize))
            .collect();
        for link in layout.link_places(0, length) {
            let (a, b) = link_ends(&part(link));
            out.push((link.0 as usize + a, link.0 as usize + b));
        }
        if let Some(top) = layout.properties() {
            let tags = tag_lines(&part(top)).into_iter();
            out.extend(tags.map(|(a, b)| (top.0 as usize + a, top.0 as usize + b)));
        }
        words(note, &out)
            .into_iter()
            .map(|word| word.text)
            .collect()
    }

    #[test]
    fn code_links_tags_formulas_and_names_of_properties_are_no_prose() {
        assert_eq!(
            prose("one `teh` two\n\n```rust\nfn teh() {}\n```\n\nthree"),
            ["one", "two", "three"]
        );
        assert_eq!(prose("one\n\n    indented code\n\ntwo"), ["one", "two"]);
        assert_eq!(prose("#tagg and #deep/tagg end"), ["and", "end"]);
        assert_eq!(
            prose("sum $alpha+beta$ and\n\n$$\ngamma\n$$\n\nend"),
            ["sum", "and", "end"]
        );
        assert_eq!(
            prose(
                "[[Some Notte]] [[Some Notte|shown]] ![[pictur.png]] [words](teh.md) [more](https://teh.example) ![alt](teh.png)"
            ),
            ["shown", "words", "more"]
        );
        assert_eq!(
            prose("---\nstatuss: nearly done\ntags: [tagg, other]\nkind:\n  - sketch\n---\n\nBody"),
            ["nearly", "done", "sketch", "Body"]
        );
        assert_eq!(
            prose("---\ntags:\n  - tagg\nup: \"[[Plann]]\"\n---\nBody"),
            ["Body"]
        );
        assert_eq!(
            prose("A note[^teh] here\n\n[^teh]: Its words"),
            ["note", "here", "Its", "words"]
        );
        assert_eq!(
            prose("# Head\n\n- [x] done\n\n| one | two |\n|:--|--|\n| `x1` teh | four |"),
            ["Head", "done", "one", "two", "teh", "four"]
        );
    }

    #[test]
    fn a_link_keeps_its_words() {
        assert_eq!(link_ends("[[海|空]]"), (0, 3));
        assert_eq!(link_ends("[[海]]"), (0, 5));
        assert_eq!(link_ends("[海](空.md)"), (2, 9));
        assert_eq!(link_ends("[海][空]"), (2, 6));
        assert_eq!(link_ends("![海](空.png)"), (0, 11));
        assert_eq!(link_ends("https://example.com"), (0, 19));
    }

    #[test]
    fn the_dictionaries_follow_the_languages_of_the_user() {
        let of = |wanted: &[&str], there: &[&str]| {
            let own = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
            choose(&own(wanted), &own(there))
        };
        let all = [
            "de_AT", "de_DE", "en", "en_GB", "en_US", "fr_FR", "pt_BR", "pt_PT",
        ];
        let named = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(of(&[], &all), (named(&["en_US"]), None));
        assert_eq!(of(&["ja_JP", "ja"], &all), (named(&["en_US"]), None));
        assert_eq!(of(&["en_GB", "en"], &all), (named(&["en_GB"]), None));
        assert_eq!(
            of(&["de_CH", "de"], &all),
            (named(&["de_DE", "en_US"]), None)
        );
        assert_eq!(
            of(&["pt_BR", "pt_PT"], &all),
            (named(&["pt_BR", "pt_PT", "en_US"]), None)
        );
        assert_eq!(
            of(&["sv_SE", "sv"], &all),
            (named(&["en_US"]), Some("sv_SE".to_owned()))
        );
        assert_eq!(of(&["ja_JP"], &[]), (vec![], Some("en".to_owned())));
    }

    /// Needs libenchant-2-2 and a dictionary of English. Says so and passes where they are missing.
    #[test]
    fn enchant_knows_english_words() {
        let (speller, lack) = Speller::open(&[]);
        let Some(speller) = speller.filter(|speller| !speller.dictionaries.is_empty()) else {
            return eprintln!("Not tested without libenchant-2-2 and hunspell-en-us: {lack:?}");
        };
        assert_eq!(lack, None);
        for word in ["tide", "Tide", "don't", "beginning"] {
            assert!(!speller.wrong(word), "{word}");
        }
        assert!(speller.wrong("begining"));
        assert!(
            speller
                .suggest("begining")
                .contains(&"beginning".to_owned())
        );
        assert!(speller.suggest("begining").len() <= SUGGESTIONS);
        // No dictionary here has these letters.
        assert!(!speller.wrong("море"));
        assert!(!speller.wrong("nul\0"));
    }
}
