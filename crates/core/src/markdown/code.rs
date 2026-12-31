//! Colours for the code blocks of a reading view. A small scanner for each family of languages
//! finds comments, strings, numbers, keywords and names. It does not check a program, so a
//! half-written block keeps its colours and an unknown language stays plain.
use super::Span;
use std::ops::Range;

/// A long listing stays plain rather than slowing down the note around it.
const LONGEST: usize = 128 * 1024;
/// The most coloured pieces in one note.
const MOST: usize = 6_000;

#[derive(Clone, Copy, PartialEq)]
enum Keys {
    None,
    /// `"key": value`
    Quoted,
    /// `key: value` at the start of a line
    Line,
    /// `key = value` at the start of a line, below `[sections]`
    Equals,
    /// `property: value` anywhere
    Property,
}
struct Language {
    names: &'static str,
    keywords: &'static str,
    /// What starts a comment that ends with its line.
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    /// The quotes whose strings may continue on another line.
    long: &'static str,
    triple: bool,
    keys: Keys,
    /// Characters inside a name beside letters, digits and `_`.
    inside: &'static str,
    /// Characters before a name that belong to it, as in `$home` or `@Override`.
    before: &'static str,
    any_case: bool,
    /// A name before `(` or with a capital letter at its start stands out.
    named: bool,
}
const PLAIN: Language = Language {
    names: "",
    keywords: "",
    line: &[],
    block: None,
    quotes: "\"'",
    long: "",
    triple: false,
    keys: Keys::None,
    inside: "",
    before: "",
    any_case: false,
    named: true,
};
const C: Language = Language {
    line: &["//"],
    block: Some(("/*", "*/")),
    ..PLAIN
};
static LANGUAGES: &[Language] = &[
    Language {
        names: "rust rs",
        keywords: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while yield bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize",
        long: "\"",
        ..C
    },
    Language {
        names: "javascript js mjs cjs jsx typescript ts mts cts tsx node",
        keywords: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in infer instanceof interface keyof let namespace never new null number object of private protected public readonly return satisfies set static string super switch symbol this throw true try type typeof undefined unknown var void while with yield",
        quotes: "\"'`",
        long: "`",
        inside: "$",
        before: "$@#",
        ..C
    },
    Language {
        names: "python py python3 gyp",
        keywords: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield",
        line: &["#"],
        triple: true,
        before: "@",
        ..PLAIN
    },
    Language {
        names: "json jsonc json5 geojson",
        keywords: "true false null",
        quotes: "\"",
        keys: Keys::Quoted,
        named: false,
        ..C
    },
    Language {
        names: "yaml yml",
        keywords: "true false null yes no on off",
        line: &["#"],
        keys: Keys::Line,
        inside: "-",
        before: "&*!",
        named: false,
        ..PLAIN
    },
    Language {
        names: "toml ini cfg conf properties env dotenv editorconfig gitconfig",
        keywords: "true false",
        line: &["#", ";"],
        triple: true,
        keys: Keys::Equals,
        inside: "-",
        named: false,
        ..PLAIN
    },
    Language {
        names: "css scss sass less",
        keywords: "important inherit initial unset none auto",
        keys: Keys::Property,
        inside: "-",
        before: "@$",
        ..C
    },
    Language {
        names: "bash sh shell zsh fish ksh console shellsession",
        keywords: "alias break case cd continue declare do done echo elif else esac eval exec exit export fi for function if in local read readonly return select set shift source then trap unset until while",
        line: &["#"],
        long: "\"'",
        inside: "-",
        before: "$",
        named: false,
        ..PLAIN
    },
    Language {
        names: "powershell ps1 pwsh ps",
        keywords: "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach from function if in param process return switch throw trap try until using while",
        line: &["#"],
        block: Some(("<#", "#>")),
        long: "\"'",
        inside: "-",
        before: "$",
        any_case: true,
        ..PLAIN
    },
    Language {
        names: "sql mysql postgres postgresql psql plpgsql sqlite tsql",
        keywords: "add all alter and any as asc begin between bigint boolean by case cast check collate column commit constraint create cross database date decimal default delete desc distinct drop else end except exists explain false foreign from full grant group having if in index inner insert int integer intersect into is join key left like limit not null numeric offset on or order outer over partition primary references replace returning revoke right rollback select set smallint table temporary text then timestamp transaction trigger true truncate union unique update using values varchar view when where with",
        line: &["--"],
        block: Some(("/*", "*/")),
        long: "'",
        any_case: true,
        ..PLAIN
    },
    Language {
        names: "java",
        keywords: "abstract assert boolean break byte case catch char class const continue default do double else enum extends false final finally float for if implements import instanceof int interface long native new null package permits private protected public record return sealed short static strictfp super switch synchronized this throw throws transient true try var void volatile while yield",
        triple: true,
        before: "@",
        ..C
    },
    Language {
        names: "kotlin kt kts",
        keywords: "abstract actual annotation as break by catch class companion const constructor continue crossinline data do else enum expect external false final finally for fun get if import in infix init inline inner interface internal is lateinit noinline null object open operator out override package private protected public reified return sealed set super suspend tailrec this throw true try typealias val value var vararg when where while",
        triple: true,
        before: "@",
        ..C
    },
    Language {
        names: "swift",
        keywords: "Any actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough false fileprivate final for func get guard if import in indirect init inout internal is isolated lazy let mutating nil nonisolated open operator override private protocol public repeat rethrows return self Self set some static struct subscript super switch throw throws true try typealias unowned var weak where while",
        quotes: "\"",
        triple: true,
        before: "@#",
        ..C
    },
    Language {
        names: "go golang",
        keywords: "any bool break byte case chan complex128 complex64 const continue default defer else error fallthrough false float32 float64 for func go goto if import int int16 int32 int64 int8 interface iota map nil package range return rune select string struct switch true type uint uint16 uint32 uint64 uint8 uintptr var",
        quotes: "\"'`",
        long: "`",
        ..C
    },
    Language {
        names: "c h cpp c++ cc cxx hpp hxx objective-c objectivec objc m mm arduino ino cuda glsl hlsl",
        keywords: "alignas alignof auto bool break case catch char char16_t char32_t class co_await co_return co_yield concept const const_cast consteval constexpr constinit continue decltype default delete do double dynamic_cast else enum explicit export extern false final float for friend goto if inline int long mutable namespace new nil noexcept nullptr NULL operator override private protected public register reinterpret_cast requires restrict return self short signed sizeof static static_assert static_cast struct super switch template this throw true try typedef typeid typename union unsigned using virtual void volatile wchar_t while",
        before: "@#",
        ..C
    },
    Language {
        names: "csharp c# cs",
        keywords: "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach get if implicit in init int interface internal is lock long namespace new null object operator out override params partial private protected public readonly record ref required return sbyte sealed set short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile when where while with yield",
        triple: true,
        before: "@#",
        ..C
    },
    Language {
        names: "ruby rb rake gemfile",
        keywords: "alias and begin break case class def defined? do else elsif end ensure extend false for if in include module next nil not or private protected public raise redo require require_relative rescue retry return self super then true undef unless until when while yield",
        line: &["#"],
        block: Some(("=begin", "=end")),
        long: "\"'",
        before: "@$:",
        ..PLAIN
    },
    Language {
        names: "php",
        keywords: "abstract and array as bool break callable case catch class clone const continue declare default do echo else elseif empty enum extends false final finally float fn for foreach function global goto if implements include include_once instanceof insteadof int interface isset list match mixed namespace new null or print private protected public readonly require require_once return self static string switch this throw trait true try unset use var void while xor yield",
        line: &["//", "#"],
        long: "\"'",
        before: "$",
        any_case: true,
        ..C
    },
    Language {
        names: "lua",
        keywords: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
        line: &["--"],
        block: Some(("--[[", "]]")),
        ..PLAIN
    },
    Language {
        names: "r rscript",
        keywords: "break else FALSE for function if in Inf NA NaN next NULL repeat return TRUE while",
        line: &["#"],
        long: "\"'",
        inside: ".",
        ..PLAIN
    },
    Language {
        names: "dart",
        keywords: "abstract as assert async await base bool break case catch class const continue covariant default deferred do double dynamic else enum export extends extension external factory false final finally for Function get if implements import in int interface is late library mixin new null num on operator part required rethrow return sealed set show static String super switch sync this throw true try typedef var void when while with yield",
        triple: true,
        before: "@",
        ..C
    },
    Language {
        names: "scala",
        keywords: "abstract case catch class def do else enum export extends extension false final finally for given if implicit import inline lazy match new null object opaque open override package private protected return sealed super then this throw trait transparent true try type using val var while with yield",
        triple: true,
        before: "@",
        ..C
    },
    Language {
        names: "perl pl",
        keywords: "and cmp continue do else elsif eq foreach for ge given gt if last le local lt my ne next no not or our package redo require return sub unless until use when while xor",
        line: &["#"],
        long: "\"'",
        before: "$@%",
        ..PLAIN
    },
    Language {
        names: "haskell hs elm purescript",
        keywords: "case class data default deriving do else family forall foreign hiding if import in infix infixl infixr instance let module newtype of qualified then type where",
        line: &["--"],
        block: Some(("{-", "-}")),
        inside: "'",
        ..PLAIN
    },
    Language {
        names: "elixir ex exs",
        keywords: "after and case catch cond def defimpl defmacro defmodule defp defprotocol defstruct do else end false fn for if import in nil not or quote raise receive require rescue true try unless unquote use when with",
        line: &["#"],
        triple: true,
        before: "@:",
        ..PLAIN
    },
    Language {
        names: "zig",
        keywords: "align allowzero and anyerror anytype asm async await bool break callconv catch comptime const continue defer else enum errdefer error export extern false fn for if inline noalias null or orelse packed pub resume return struct suspend switch test threadlocal true try type undefined union unreachable usingnamespace var void volatile while",
        line: &["//"],
        before: "@",
        ..PLAIN
    },
    Language {
        names: "nix",
        keywords: "assert else false if in inherit let null or rec then true with",
        line: &["#"],
        block: Some(("/*", "*/")),
        long: "\"",
        inside: "-'",
        quotes: "\"",
        named: false,
        ..PLAIN
    },
    Language {
        names: "dockerfile docker containerfile",
        keywords: "add arg as cmd copy entrypoint env expose from healthcheck label maintainer onbuild run shell stopsignal user volume workdir",
        line: &["#"],
        before: "$",
        any_case: true,
        named: false,
        ..PLAIN
    },
    Language {
        names: "makefile make mk",
        keywords: "define else endef endif export ifdef ifeq ifndef ifneq include override undefine unexport vpath",
        line: &["#"],
        before: "$.",
        inside: "-",
        named: false,
        ..PLAIN
    },
    Language {
        names: "graphql gql protobuf proto",
        keywords: "bool bytes directive double enum extend false float fixed32 fixed64 fragment implements import input int32 int64 interface map message mutation null on oneof option optional package query repeated reserved returns rpc scalar schema service string subscription syntax true type uint32 uint64 union",
        line: &["//", "#"],
        block: Some(("/*", "*/")),
        triple: true,
        before: "$@",
        ..PLAIN
    },
];
const MARKUP: &str = "html htm xhtml xml svg vue svelte xaml plist rss atom xsl";

/// The kind of a piece without the prefix `code-`.
type Token = (&'static str, Range<usize>);

fn word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}
struct Scanner<'a> {
    code: &'a str,
    at: usize,
    found: Vec<Token>,
}
impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        &self.code[self.at..]
    }
    fn to(&mut self, kind: &'static str, length: usize) {
        self.found.push((kind, self.at..self.at + length));
        self.at += length;
    }
    /// The end of the line, or of the code.
    fn line(&self) -> usize {
        self.rest().find('\n').unwrap_or(self.rest().len())
    }
    /// The length of a string that starts here. A string without its end stops at the line,
    /// unless its kind may continue.
    fn string(&self, quote: char, long: bool, triple: bool) -> usize {
        let rest = self.rest();
        let width = quote.len_utf8();
        let marks: String = std::iter::repeat_n(quote, 3).collect();
        if triple && rest.starts_with(&marks) {
            return rest[marks.len()..]
                .find(&marks)
                .map_or(rest.len(), |end| end + 2 * marks.len());
        }
        let mut escaped = false;
        for (at, c) in rest.char_indices().skip(1) {
            match c {
                '\n' if !long => return at,
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                c if c == quote => return at + width,
                _ => (),
            }
        }
        rest.len()
    }
    fn number(&self) -> usize {
        let rest = self.rest().as_bytes();
        let mut end = 0;
        while let Some(c) = rest.get(end) {
            let sign = matches!(c, b'+' | b'-')
                && matches!(rest[end - 1], b'e' | b'E')
                && !rest.starts_with(b"0x");
            let point = *c == b'.' && rest.get(end + 1).is_some_and(u8::is_ascii_digit);
            if !(c.is_ascii_alphanumeric() || *c == b'_' || point || end > 0 && sign) {
                break;
            }
            end += 1;
        }
        end
    }
}

/// Finds the language that the information after the opening fence names.
fn language(info: &str) -> Option<&'static Language> {
    LANGUAGES
        .iter()
        .find(|language| language.names.split(' ').any(|name| name == info))
}

fn scan(info: &str, code: &str) -> Vec<Token> {
    let name = info
        .trim_start_matches(['{', '.'])
        .split(|c: char| c.is_whitespace() || ",{}:".contains(c))
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if matches!(name.as_str(), "diff" | "patch") {
        return diff(code);
    }
    let scanner = Scanner {
        code,
        at: 0,
        found: vec![],
    };
    if MARKUP.split(' ').any(|known| known == name) {
        return markup(scanner);
    }
    match language(&name) {
        Some(language) => program(scanner, language),
        None => vec![],
    }
}

fn diff(code: &str) -> Vec<Token> {
    let mut at = 0;
    let mut found = vec![];
    for line in code.split_inclusive('\n') {
        let kind = match line.as_bytes() {
            [b'+', b'+', b'+', ..] | [b'-', b'-', b'-', ..] | [b'd', b'i', b'f', b'f', ..] => {
                Some("comment")
            }
            [b'+', ..] => Some("added"),
            [b'-', ..] => Some("removed"),
            [b'@', b'@', ..] => Some("name"),
            _ => None,
        };
        let end = at + line.trim_end().len();
        if let Some(kind) = kind
            && at < end
        {
            found.push((kind, at..end));
        }
        at += line.len();
    }
    found
}

fn markup(mut s: Scanner<'_>) -> Vec<Token> {
    let mut inside = false;
    while let Some(c) = s.rest().chars().next() {
        if s.rest().starts_with("<!--") {
            let end = s.rest().find("-->").map_or(s.rest().len(), |end| end + 3);
            s.to("comment", end);
        } else if !inside && c == '<' {
            let tag = s.rest()[1..].trim_start_matches(['/', '!', '?']);
            let start = s.rest().len() - tag.len();
            let end = tag
                .find(|c: char| !(word(c) || "-:.".contains(c)))
                .unwrap_or(tag.len());
            s.at += start;
            if end > 0 {
                inside = true;
                s.to("keyword", end);
            }
        } else if inside && c == '>' {
            inside = false;
            s.at += 1;
        } else if inside && (c == '"' || c == '\'') {
            let end = s.rest()[1..].find(c).map_or(s.rest().len(), |end| end + 2);
            s.to("string", end);
        } else if inside && (word(c) || "@:#".contains(c)) {
            let end = s
                .rest()
                .find(|c: char| !(word(c) || "-:.@#".contains(c)))
                .unwrap_or(s.rest().len());
            s.to("name", end);
        } else if !inside && c == '&' {
            let end = s
                .rest()
                .find(';')
                .filter(|end| s.rest()[1..*end].chars().all(|c| c == '#' || word(c)));
            match end {
                Some(end) => s.to("number", end + 1),
                None => s.at += 1,
            }
        } else {
            s.at += c.len_utf8();
        }
    }
    s.found
}

fn program(mut s: Scanner<'_>, l: &Language) -> Vec<Token> {
    let keywords: Vec<&str> = l.keywords.split(' ').collect();
    let known = |name: &str| {
        keywords
            .iter()
            .any(|word| *word == name || l.any_case && word.eq_ignore_ascii_case(name))
    };
    let part = |c: char| word(c) || l.inside.contains(c);
    let rust = l.names.starts_with("rust");
    // Whether only spaces and the marks of a list stand before this on its line.
    let mut fresh = true;
    while let Some(c) = s.rest().chars().next() {
        let rest = s.rest();
        let previous = s.code[..s.at].chars().next_back();
        if c.is_whitespace() {
            fresh |= c == '\n';
            s.at += c.len_utf8();
            continue;
        }
        let first = fresh;
        fresh &= c == '-';
        if let Some((open, close)) = l.block
            && rest.starts_with(open)
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(rest.len(), |end| end + open.len() + close.len());
            s.to("comment", end);
            continue;
        }
        // A mark inside a word starts no comment, as in a link or `$#`.
        let apart = |mark: &str| {
            mark == "//" && previous != Some(':')
                || mark == "--"
                || previous.is_none_or(char::is_whitespace)
        };
        if l.line
            .iter()
            .any(|mark| rest.starts_with(mark) && apart(mark))
        {
            s.to("comment", s.line());
            continue;
        }
        if first
            && matches!(l.keys, Keys::Line | Keys::Equals)
            && let Some(end) = key(&s, l.keys)
        {
            s.to(if c == '[' { "keyword" } else { "name" }, end);
            continue;
        }
        if rust && c == '\'' {
            // A lifetime has no second quote.
            let literal = rest[1..].starts_with('\\') || rest.chars().nth(2) == Some('\'');
            if literal {
                s.to("string", s.string('\'', false, false));
            } else {
                let end = rest[1..].find(|c| !word(c)).unwrap_or(rest.len() - 1);
                s.to("name", end + 1);
            }
            continue;
        }
        if rust && matches!(c, 'r' | 'b') && !previous.is_some_and(word) {
            let marks = rest.trim_start_matches('b').trim_start_matches('r');
            let hashes = marks.len() - marks.trim_start_matches('#').len();
            if rest[..rest.len() - marks.len()].contains('r') && marks[hashes..].starts_with('"') {
                let close = format!("\"{}", "#".repeat(hashes));
                let start = rest.len() - marks.len() + hashes + 1;
                let end = rest[start..]
                    .find(&close)
                    .map_or(rest.len(), |end| start + end + close.len());
                s.to("string", end);
                continue;
            }
        }
        // An apostrophe inside a word, as in haskell or a sentence.
        if l.quotes.contains(c) && !(c == '\'' && previous.is_some_and(word) && !l.triple) {
            let end = s.string(c, l.long.contains(c), l.triple);
            let field = matches!(l.keys, Keys::Quoted | Keys::Line)
                && rest[end..].trim_start_matches([' ', '\t']).starts_with(':');
            s.to(if field { "name" } else { "string" }, end);
            continue;
        }
        if c.is_ascii_digit() && !previous.is_some_and(part) {
            let mut end = s.number();
            // A date or a version is no number, and `10px` or `50%` is one.
            if rest[end..].starts_with('%') && l.keys == Keys::Property {
                end += 1;
            }
            s.to("number", end);
            continue;
        }
        if l.keys == Keys::Property && c == '#' {
            let end = rest[1..].find(|c| !part(c)).unwrap_or(rest.len() - 1) + 1;
            let colour =
                matches!(end, 4 | 5 | 7 | 9) && rest[1..end].bytes().all(|c| c.is_ascii_hexdigit());
            s.to(if colour { "number" } else { "name" }, end);
            continue;
        }
        let mark = usize::from(l.before.contains(c));
        let name = &rest[mark..];
        if name.starts_with(|c: char| c == '_' || c.is_alphabetic())
            || mark == 1 && name.starts_with('{')
        {
            let end = if name.starts_with('{') {
                name.char_indices()
                    .take(80)
                    .find(|(_, c)| *c == '}')
                    .map(|(end, _)| end)
                    .map_or(1, |end| end + 1)
            } else {
                name.find(|c| !part(c)).unwrap_or(name.len())
            };
            let said = &name[..end];
            let after = name[end..].trim_start_matches([' ', '\t']);
            let kind = if mark == 1 {
                // A directive such as #include or @media reads like a keyword.
                let directive = c == '#' && first || c == '@' && l.keys == Keys::Property;
                Some(if directive { "keyword" } else { "name" })
            } else if l.keys == Keys::Property && after.starts_with(':') && !after.starts_with("::")
            {
                Some("name")
            } else if known(said) && previous != Some('.') {
                Some("keyword")
            } else if l.named
                && (name[end..].starts_with('(')
                    || name[end..].starts_with("!(") && rust
                    || said.starts_with(char::is_uppercase))
            {
                Some("name")
            } else {
                None
            };
            match kind {
                Some(kind) => s.to(kind, mark + end),
                None => s.at += mark + end,
            }
            continue;
        }
        s.at += c.len_utf8();
    }
    s.found
}

/// The length of a key at the start of a line.
fn key(s: &Scanner<'_>, keys: Keys) -> Option<usize> {
    let line = &s.rest()[..s.line()];
    let named = |name: &str| {
        !name.is_empty() && !name.starts_with(['#', '"', '\'', '{', '[', '-']) && name.len() <= 200
    };
    if keys == Keys::Equals {
        if line.starts_with('[') {
            return Some(line.rfind(']')? + 1);
        }
        let name = line[..line.find('=')?].trim_end();
        return named(name).then_some(name.len());
    }
    let end = line
        .match_indices(':')
        .map(|(at, _)| at)
        .find(|at| line[at + 1..].is_empty() || line[at + 1..].starts_with([' ', '\r']))?;
    named(&line[..end]).then_some(end)
}

/// Collects the lines of one code block, which a quote or a list may set apart.
#[derive(Default)]
pub(super) struct Block {
    info: String,
    pieces: Vec<Range<usize>>,
    length: usize,
}
impl Block {
    pub fn new(info: &str) -> Self {
        Self {
            info: info.to_owned(),
            ..Self::default()
        }
    }
    pub fn add(&mut self, range: &Range<usize>) {
        self.length += range.len();
        match self.pieces.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => self.pieces.push(range.clone()),
        }
    }
    pub fn spans(&self, text: &str, spans: &mut Vec<Span>, used: &mut usize) {
        if self.length > LONGEST {
            return;
        }
        let code: String = self
            .pieces
            .iter()
            .map(|piece| &text[piece.clone()])
            .collect();
        let tokens = scan(&self.info, &code);
        if *used + tokens.len() > MOST {
            return;
        }
        *used += tokens.len();
        let mut before = 0;
        let mut pieces = self.pieces.iter().peekable();
        for (kind, token) in tokens {
            let mut at = token.start;
            while at < token.end {
                let Some(piece) = pieces.peek() else { return };
                if at >= before + piece.len() {
                    before += piece.len();
                    pieces.next();
                    continue;
                }
                let end = token.end.min(before + piece.len());
                let said = code[at..end].trim_end_matches(['\r', '\n']).len();
                if said > 0 {
                    let start = piece.start + at - before;
                    spans.push(Span {
                        kind: format!("code-{kind}"),
                        start,
                        end: start + said,
                    });
                }
                at = end;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(info: &str, code: &str) -> String {
        scan(info, code)
            .into_iter()
            .map(|(kind, at)| format!("{}:{}", &kind[..1], &code[at]))
            .collect::<Vec<_>>()
            .join(" ")
    }
    #[test]
    fn each_family_of_languages_has_its_colours() {
        for (info, code, tokens) in [
            (
                "rust",
                "pub fn go<'a>(n: u8) -> Vec { println!(\"a\\\"b\", 1.5e-3, 'x'); } // 終わり",
                "k:pub k:fn n:'a k:u8 n:Vec n:println s:\"a\\\"b\" n:1.5e-3 s:'x' c:// 終わり",
            ),
            ("rs", "r#\"a\"b\"# 0..10", "s:r#\"a\"b\"# n:0 n:10"),
            (
                "ts",
                "const 値 = `a\n${b}`; f(x.type) // 1",
                "k:const s:`a\n${b}` n:f c:// 1",
            ),
            (
                "py",
                "@cache\ndef f(x):\n    \"\"\"文\n書\"\"\"\n    return None # x",
                "n:@cache k:def n:f s:\"\"\"文\n書\"\"\" k:return k:None c:# x",
            ),
            (
                "json",
                "{\"a\": [1, -2.5, true, \"b\"]}",
                "n:\"a\" n:1 n:2.5 k:true s:\"b\"",
            ),
            (
                "yaml",
                "a b: 1 # c\n- url: http://x/#y\n  'k': \"v\"",
                "n:a b n:1 c:# c n:url n:'k' s:\"v\"",
            ),
            (
                "toml",
                "[a.b]\nkey-1 = \"v\" # c\nx = 2026-01-02",
                "k:[a.b] n:key-1 s:\"v\" c:# c n:x n:2026",
            ),
            (
                "css",
                "@media (x) { .a { color: #ff0011; width: 50% } } /* c */",
                "k:@media n:color n:#ff0011 n:width n:50% c:/* c */",
            ),
            (
                "sh",
                "if [ $# -gt 1 ]; then echo \"${A}\" $HOME; fi # c",
                "k:if n:1 k:then k:echo s:\"${A}\" n:$HOME k:fi c:# c",
            ),
            (
                "SQL",
                "Select count(*) FROM t WHERE a = 'it' -- c",
                "k:Select n:count k:FROM k:WHERE s:'it' c:-- c",
            ),
            (
                "html",
                "<!-- c --><a href=\"x\" on>&amp; a < b</a>",
                "c:<!-- c --> k:a n:href s:\"x\" n:on n:&amp; k:a",
            ),
            (
                "diff",
                "--- a\n+++ b\n@@ 1 @@\n-x\n+y\n z",
                "c:--- a c:+++ b n:@@ 1 @@ r:-x a:+y",
            ),
            (
                "cpp",
                "#include <a>\nint x; // c",
                "k:#include k:int c:// c",
            ),
            ("", "if (x) 1", ""),
            ("mermaid", "graph TD; A --> B", ""),
        ] {
            assert_eq!(shown(info, code), tokens, "{info}");
        }
    }
    #[test]
    fn one_long_line_takes_no_longer_than_many() {
        let start = std::time::Instant::now();
        for (info, piece) in [
            ("yaml", "a "),
            ("html", "&a "),
            ("sh", "${a "),
            ("c", "#a "),
            ("rs", "'a r#"),
        ] {
            let code = piece.repeat(LONGEST / piece.len());
            assert!(!code.is_empty() && scan(info, &code).len() <= code.len());
        }
        assert!(start.elapsed().as_secs() < 20);
    }
    #[test]
    fn every_language_ends_on_any_input() {
        let odd = "\"'`#/*<!--$@{&#😀'\\\n\\\"é\r\n'''\"\"\"-- [[ 1e+ 0x.. =: \t\u{3000}漢字";
        for language in LANGUAGES {
            for name in language.names.split(' ') {
                for (at, _) in odd.char_indices() {
                    for token in [&odd[at..], &odd[..at]] {
                        let mut last = 0;
                        for (_, range) in scan(name, token) {
                            assert!(range.start >= last && range.end > range.start);
                            assert!(token.get(range.clone()).is_some());
                            last = range.end;
                        }
                    }
                }
            }
        }
        for name in MARKUP.split(' ') {
            scan(name, odd);
        }
    }
}
