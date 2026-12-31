//! Reads the TeX of a formula. It knows the commands people write in notes. Anything else is an
//! error, and the note then shows its source.
use super::symbols::{self, Class, Letters};
use anyhow::{Result, bail, ensure};

const DEEPEST: usize = 60;
const MOST: usize = 6_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Style {
    Display,
    Text,
    Script,
    Small,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spread {
    /// A matrix: a gap between columns.
    Matrix,
    /// Aligned equations: pairs of columns that touch.
    Pairs,
    Cases,
    Small,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Char {
        c: char,
        class: Class,
    },
    /// Words in the font of the note, or a function name when `class` is `Op`.
    Words {
        text: String,
        style: Letters,
        class: Class,
        limits: bool,
    },
    Group(Vec<Node>),
    Classed(Class, Vec<Node>),
    Fraction {
        over: Vec<Node>,
        under: Vec<Node>,
        bar: bool,
        fences: Option<(char, char)>,
        style: Option<Style>,
    },
    Root {
        index: Option<Vec<Node>>,
        body: Vec<Node>,
    },
    Scripts {
        base: Box<Node>,
        sub: Option<Vec<Node>>,
        sup: Option<Vec<Node>>,
        limits: Option<bool>,
    },
    Fenced {
        open: Option<char>,
        close: Option<char>,
        /// The parts between `\middle` marks, and those marks.
        parts: Vec<Vec<Node>>,
        middle: Vec<char>,
    },
    Large {
        c: char,
        size: u8,
        class: Class,
    },
    Accent {
        mark: char,
        wide: bool,
        body: Vec<Node>,
    },
    /// A line, a brace or an arrow that covers the body.
    Cover {
        mark: Cover,
        above: bool,
        body: Vec<Node>,
    },
    Stack {
        base: Vec<Node>,
        above: Option<Vec<Node>>,
        below: Option<Vec<Node>>,
        class: Class,
    },
    Arrow {
        c: char,
        above: Vec<Node>,
        below: Option<Vec<Node>>,
    },
    Table {
        rows: Vec<Vec<Vec<Node>>>,
        align: Vec<Align>,
        /// Lines before the column of the same number, and after the last one.
        bars: Vec<bool>,
        /// Lines above the row of the same number, and below the last one.
        rules: Vec<bool>,
        spread: Spread,
    },
    Space(f32),
    Styled(Style, Vec<Node>),
    Coloured(u32, Vec<Node>),
    Phantom {
        body: Vec<Node>,
        wide: bool,
        tall: bool,
        shown: bool,
    },
    Boxed(Vec<Node>),
    Struck(Vec<Node>),
    /// The slash of `\not` through the next relation.
    Not(Box<Node>),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cover {
    Line,
    Brace,
    Bracket,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Command(String),
    Char(char),
    Open,
    Close,
    Space,
}
struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    letters: Letters,
    made: usize,
    aligned: bool,
}

pub fn parse(source: &str) -> Result<Vec<Node>> {
    ensure!(source.len() <= 8_000, "formula too long");
    let mut p = Parser {
        tokens: tokens(source),
        at: 0,
        depth: 0,
        letters: Letters::Normal,
        made: 0,
        aligned: false,
    };
    // A displayed formula may break its lines without naming an environment.
    if top_level_rows(&p.tokens) {
        let table = p.rows(Spread::Pairs, vec![], "")?;
        ensure!(p.at == p.tokens.len(), "unexpected end");
        return Ok(vec![table]);
    }
    let nodes = p.list(&[])?;
    ensure!(p.at == p.tokens.len(), "unexpected closing");
    ensure!(!nodes.is_empty(), "empty formula");
    Ok(nodes)
}

fn tokens(source: &str) -> Vec<Token> {
    let mut found = vec![];
    let mut rest = source.chars().peekable();
    while let Some(c) = rest.next() {
        let token = match c {
            '\\' => match rest.peek() {
                Some(c) if c.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while let Some(c) = rest.next_if(char::is_ascii_alphabetic) {
                        name.push(c);
                    }
                    if rest.next_if_eq(&'*').is_some() && name != "operatorname" && name != "tag" {
                        // Only the names of a few commands end in a star. It means nothing here.
                        let spacing = name == "hspace";
                        found.push(Token::Command(name));
                        if !spacing {
                            found.push(Token::Char('*'));
                        }
                        continue;
                    }
                    Token::Command(name)
                }
                Some(_) => Token::Command(rest.next().unwrap_or(' ').to_string()),
                None => Token::Char('\\'),
            },
            '{' => Token::Open,
            '}' => Token::Close,
            '%' => {
                while rest.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            '~' => Token::Command(" ".into()),
            c if c.is_whitespace() => Token::Space,
            c => Token::Char(c),
        };
        found.push(token);
    }
    found
}
fn top_level_rows(tokens: &[Token]) -> bool {
    let mut depth = 0;
    tokens.iter().any(|token| {
        match token {
            Token::Open => depth += 1,
            Token::Close => depth -= 1,
            Token::Command(name) if name == "begin" || name == "left" => depth += 1,
            Token::Command(name) if name == "end" || name == "right" => depth -= 1,
            Token::Command(name) if name == "\\" && depth == 0 => return true,
            _ => (),
        }
        false
    })
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }
    fn spaces(&mut self) {
        while self.peek() == Some(&Token::Space) {
            self.at += 1;
        }
    }
    fn is(&self, name: &str) -> bool {
        matches!(self.peek(), Some(Token::Command(n)) if n == name)
    }
    fn enter<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        ensure!(self.depth <= DEEPEST, "formula too deep");
        let done = work(self);
        self.depth -= 1;
        done
    }

    /// Nodes until one of the commands, a closing brace, `&` in a table or the end.
    fn list(&mut self, ends: &[&str]) -> Result<Vec<Node>> {
        self.enter(|p| {
            let letters = p.letters;
            let mut nodes: Vec<Node> = vec![];
            loop {
                p.spaces();
                match p.peek() {
                    None | Some(Token::Close) => break,
                    Some(Token::Char('&')) if p.aligned => break,
                    Some(Token::Command(name)) if ends.contains(&name.as_str()) => break,
                    _ => (),
                }
                p.made += 1;
                ensure!(p.made <= MOST, "formula too long");
                if let Some(node) = p.infix(ends, &mut nodes)? {
                    nodes = vec![node];
                    break;
                }
                p.item(&mut nodes, ends)?;
            }
            p.letters = letters;
            Ok(nodes)
        })
    }
    /// `a \over b` and `n \choose k` take everything around them.
    fn infix(&mut self, ends: &[&str], before: &mut Vec<Node>) -> Result<Option<Node>> {
        let Some(Token::Command(name)) = self.peek() else {
            return Ok(None);
        };
        let (bar, fences) = match name.as_str() {
            "over" => (true, None),
            "choose" => (false, Some(('(', ')'))),
            "atop" => (false, None),
            _ => return Ok(None),
        };
        self.at += 1;
        let under = self.list(ends)?;
        Ok(Some(Node::Fraction {
            over: std::mem::take(before),
            under,
            bar,
            fences,
            style: None,
        }))
    }
    /// One atom with its scripts, or a command that changes what follows.
    fn item(&mut self, nodes: &mut Vec<Node>, ends: &[&str]) -> Result<()> {
        if let Some(Token::Command(name)) = self.peek() {
            let style = match name.as_str() {
                "displaystyle" => Some(Style::Display),
                "textstyle" => Some(Style::Text),
                "scriptstyle" => Some(Style::Script),
                "scriptscriptstyle" => Some(Style::Small),
                _ => None,
            };
            if let Some(style) = style {
                self.at += 1;
                let rest = self.list(ends)?;
                nodes.push(Node::Styled(style, rest));
                return Ok(());
            }
            if name == "color" {
                self.at += 1;
                let colour = self.colour()?;
                let rest = self.list(ends)?;
                nodes.push(Node::Coloured(colour, rest));
                return Ok(());
            }
            if let Some(letters) = switch(name) {
                self.at += 1;
                self.letters = letters;
                return Ok(());
            }
            if matches!(name.as_str(), "limits" | "nolimits") {
                let wanted = name == "limits";
                self.at += 1;
                let base = nodes.pop();
                ensure!(base.is_some(), "limits without an operator");
                let base = base.unwrap_or(Node::Group(vec![]));
                let scripts = self.scripts(base, Some(wanted))?;
                nodes.push(scripts);
                return Ok(());
            }
        }
        let base = if matches!(self.peek(), Some(Token::Char('_' | '^'))) {
            Node::Group(vec![])
        } else {
            match self.atom()? {
                Some(node) => node,
                None => return Ok(()),
            }
        };
        let node = self.scripts(base, None)?;
        nodes.push(node);
        Ok(())
    }
    fn scripts(&mut self, base: Node, limits: Option<bool>) -> Result<Node> {
        let (mut sub, mut sup) = (None, None);
        loop {
            // A space or \limits may stand between an operator and its limits.
            let before = self.at;
            self.spaces();
            match self.peek() {
                Some(Token::Char('_')) if sub.is_none() => {
                    self.at += 1;
                    sub = Some(self.argument()?);
                }
                Some(Token::Char('^')) if !matches!(&sup, Some((_, false))) => {
                    self.at += 1;
                    let mut more = self.argument()?;
                    // x'^2 joins both marks.
                    let mut marks = sup.map_or(vec![], |(marks, _): (Vec<Node>, bool)| marks);
                    marks.append(&mut more);
                    sup = Some((marks, false));
                }
                Some(Token::Char('\'' | '’')) => {
                    self.at += 1;
                    let (marks, _) = sup.get_or_insert((vec![], true));
                    marks.push(Node::Char {
                        c: '′',
                        class: Class::Ord,
                    });
                }
                Some(Token::Char('_' | '^')) => bail!("two scripts of one kind"),
                Some(Token::Command(name))
                    if (name == "limits" || name == "nolimits")
                        && sub.is_none()
                        && sup.is_none()
                        && limits.is_none() =>
                {
                    let wanted = name == "limits";
                    self.at += 1;
                    return self.scripts(base, Some(wanted));
                }
                _ => {
                    self.at = before;
                    break;
                }
            }
        }
        if sub.is_none() && sup.is_none() {
            return Ok(base);
        }
        Ok(Node::Scripts {
            base: Box::new(base),
            sub,
            sup: sup.map(|(marks, _)| marks),
            limits,
        })
    }
    /// The next braces, or the next single character or command.
    fn argument(&mut self) -> Result<Vec<Node>> {
        self.spaces();
        if self.peek() == Some(&Token::Open) {
            return self.braces();
        }
        let node = self.enter(Self::atom)?;
        ensure!(node.is_some(), "missing argument");
        Ok(node.into_iter().collect())
    }
    fn braces(&mut self) -> Result<Vec<Node>> {
        ensure!(self.next() == Some(Token::Open), "missing brace");
        let aligned = std::mem::take(&mut self.aligned);
        let body = self.list(&[])?;
        self.aligned = aligned;
        ensure!(self.next() == Some(Token::Close), "missing closing brace");
        Ok(body)
    }
    /// The words between braces as they are written.
    fn words(&mut self) -> Result<String> {
        self.spaces();
        if self.peek() != Some(&Token::Open) {
            return match self.next() {
                Some(Token::Char(c)) => Ok(c.to_string()),
                _ => bail!("missing words"),
            };
        }
        self.at += 1;
        let (mut text, mut depth) = (String::new(), 0);
        loop {
            match self.next() {
                None => bail!("missing closing brace"),
                Some(Token::Open) => depth += 1,
                Some(Token::Close) if depth == 0 => return Ok(text),
                Some(Token::Close) => depth -= 1,
                Some(Token::Space) => text.push(' '),
                Some(Token::Char('$')) => bail!("a formula inside words"),
                Some(Token::Char(c)) => text.push(c),
                Some(Token::Command(name)) => match name.as_str() {
                    " " | "," | ";" | ":" | "quad" | "qquad" => text.push(' '),
                    "%" | "$" | "&" | "#" | "_" | "{" | "}" => text.push_str(&name),
                    "textbf" | "textit" | "textrm" | "text" | "mathrm" => (),
                    "ldots" | "dots" => text.push('…'),
                    _ => bail!("a command inside words"),
                },
            }
        }
    }
    fn optional(&mut self) -> Option<Vec<Token>> {
        let before = self.at;
        self.spaces();
        if self.peek() != Some(&Token::Char('[')) {
            self.at = before;
            return None;
        }
        let (mut end, mut depth) = (self.at + 1, 0);
        while let Some(token) = self.tokens.get(end) {
            match token {
                Token::Open => depth += 1,
                Token::Close => depth -= 1,
                Token::Char(']') if depth == 0 => {
                    let found = self.tokens[self.at + 1..end].to_vec();
                    self.at = end + 1;
                    return Some(found);
                }
                _ => (),
            }
            end += 1;
        }
        self.at = before;
        None
    }
    fn optional_list(&mut self) -> Result<Option<Vec<Node>>> {
        let Some(tokens) = self.optional() else {
            return Ok(None);
        };
        let rest = std::mem::replace(&mut self.tokens, tokens);
        let at = std::mem::take(&mut self.at);
        let aligned = std::mem::take(&mut self.aligned);
        let list = self.list(&[]);
        let whole = self.at >= self.tokens.len();
        (self.tokens, self.at, self.aligned) = (rest, at, aligned);
        ensure!(whole, "unexpected closing");
        list.map(Some)
    }
    fn colour(&mut self) -> Result<u32> {
        let name = self.words()?;
        match symbols::colour(&name) {
            Some(colour) => Ok(colour),
            None => bail!("unknown colour"),
        }
    }
    /// A delimiter after \left, \right, \middle or \big. A dot stands for none.
    fn delimiter(&mut self) -> Result<Option<char>> {
        self.spaces();
        Ok(match self.next() {
            Some(Token::Char('.')) => None,
            Some(Token::Char('<')) => Some('⟨'),
            Some(Token::Char('>')) => Some('⟩'),
            Some(Token::Char(c)) if "()[]|/".contains(c) => Some(c),
            Some(Token::Command(name)) => match name.as_str() {
                "{" => Some('{'),
                "}" => Some('}'),
                "|" => Some('‖'),
                _ => match symbols::symbol(&name) {
                    Some((_, c)) if "⟨⟩{}[]()⌊⌋⌈⌉|‖↑↓↕⇑⇓⇕\\⟮⟯⟦⟧⌜⌝⌞⌟".contains(c) => {
                        Some(c)
                    }
                    _ => bail!("not a delimiter"),
                },
            },
            _ => bail!("missing delimiter"),
        })
    }

    fn letters_of(&mut self, letters: Letters) -> Result<Vec<Node>> {
        let before = std::mem::replace(&mut self.letters, letters);
        let body = self.argument();
        self.letters = before;
        body
    }

    fn atom(&mut self) -> Result<Option<Node>> {
        self.spaces();
        let Some(token) = self.next() else {
            bail!("missing argument")
        };
        let name = match token {
            Token::Open => {
                self.at -= 1;
                return Ok(Some(Node::Group(self.braces()?)));
            }
            Token::Close => bail!("unexpected closing brace"),
            Token::Space => return Ok(None),
            Token::Char('&') => bail!("a column outside a table"),
            Token::Char('$' | '#') => bail!("unexpected sign"),
            Token::Char(c) => {
                let (class, c) = symbols::typed(c);
                return Ok(Some(Node::Char {
                    c: symbols::letter(c, self.letters),
                    class,
                }));
            }
            Token::Command(name) => name,
        };
        self.command(&name).map(Some)
    }

    fn command(&mut self, name: &str) -> Result<Node> {
        let fraction = |over, under, bar, fences, style| Node::Fraction {
            over,
            under,
            bar,
            fences,
            style,
        };
        if let Some(letters) = alphabet(name) {
            return Ok(Node::Group(self.letters_of(letters)?));
        }
        if let Some((mark, wide)) = symbols::accent(name) {
            let body = self.argument()?;
            return Ok(Node::Accent { mark, wide, body });
        }
        if symbols::LIMITS.split(' ').any(|n| n == name)
            || symbols::NAMES.split(' ').any(|n| n == name)
        {
            let text = match name {
                "limsup" | "varlimsup" => "lim sup",
                "liminf" | "varliminf" => "lim inf",
                "injlim" => "inj lim",
                "projlim" => "proj lim",
                "argmax" => "arg max",
                "argmin" => "arg min",
                name => name,
            };
            return Ok(Node::Words {
                text: text.into(),
                style: Letters::Upright,
                class: Class::Op,
                limits: symbols::LIMITS.split(' ').any(|n| n == name),
            });
        }
        if let Some(size) = large(name) {
            let (size, class) = size;
            return Ok(match self.delimiter()? {
                Some(c) => Node::Large { c, size, class },
                None => Node::Space(0.),
            });
        }
        Ok(match name {
            "," => Node::Space(1. / 6.),
            ":" | ">" => Node::Space(2. / 9.),
            ";" => Node::Space(5. / 18.),
            "!" => Node::Space(-1. / 6.),
            " " | "\n" | "space" | "nobreakspace" => Node::Space(0.25),
            "quad" => Node::Space(1.),
            "qquad" => Node::Space(2.),
            "enspace" => Node::Space(0.5),
            "thinspace" => Node::Space(1. / 6.),
            "medspace" => Node::Space(2. / 9.),
            "thickspace" => Node::Space(5. / 18.),
            "negthinspace" => Node::Space(-1. / 6.),
            "hspace" | "mspace" | "hskip" | "mskip" | "kern" | "mkern" => {
                let size = if self.peek() == Some(&Token::Open) || name.ends_with("space") {
                    self.words()?
                } else {
                    self.length()
                };
                Node::Space(length(&size)?)
            }
            "{" | "}" | "|" | "%" | "$" | "&" | "#" | "_" => {
                let (class, c) = match name {
                    "{" => (Class::Open, '{'),
                    "}" => (Class::Close, '}'),
                    "|" => (Class::Ord, '‖'),
                    name => (Class::Ord, name.chars().next().unwrap_or(' ')),
                };
                Node::Char { c, class }
            }
            "\\" | "newline" => Node::Space(0.),
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let over = self.argument()?;
                let under = self.argument()?;
                let style = match name.as_bytes()[0] {
                    b'd' | b'c' => Some(Style::Display),
                    b't' => Some(Style::Text),
                    _ => None,
                };
                let choose = name.ends_with("binom");
                fraction(over, under, !choose, choose.then_some(('(', ')')), style)
            }
            "sqrt" => {
                let index = self.optional_list()?;
                Node::Root {
                    index,
                    body: self.argument()?,
                }
            }
            "left" => {
                let open = self.delimiter()?;
                let aligned = std::mem::take(&mut self.aligned);
                let (mut parts, mut middle) = (vec![], vec![]);
                let close = loop {
                    parts.push(self.list(&["right", "middle"])?);
                    match self.next() {
                        Some(Token::Command(n)) if n == "right" => break self.delimiter()?,
                        Some(Token::Command(n)) if n == "middle" => {
                            middle.push(self.delimiter()?.unwrap_or('|'));
                        }
                        _ => bail!("missing right"),
                    }
                };
                self.aligned = aligned;
                Node::Fenced {
                    open,
                    close,
                    parts,
                    middle,
                }
            }
            "text" | "textrm" | "textnormal" | "mbox" | "hbox" | "textbf" | "textit" | "textsf"
            | "texttt" => Node::Words {
                text: self.words()?,
                style: match name {
                    "textbf" => Letters::Bold,
                    "textit" => Letters::Italic,
                    "textsf" => Letters::Sans,
                    "texttt" => Letters::Mono,
                    _ => Letters::Upright,
                },
                class: Class::Ord,
                limits: false,
            },
            "operatorname" => {
                self.spaces();
                let limits = self.peek() == Some(&Token::Char('*'));
                if limits {
                    self.at += 1;
                }
                Node::Words {
                    text: self.words()?,
                    style: Letters::Upright,
                    class: Class::Op,
                    limits,
                }
            }
            "overline" | "underline" | "overbrace" | "underbrace" | "overbracket"
            | "underbracket" => Node::Cover {
                mark: match name.trim_start_matches("over").trim_start_matches("under") {
                    "line" => Cover::Line,
                    "brace" => Cover::Brace,
                    _ => Cover::Bracket,
                },
                above: name.starts_with('o'),
                body: self.argument()?,
            },
            "overset" | "stackrel" | "underset" => {
                let mark = self.argument()?;
                let base = self.argument()?;
                let class = match base.as_slice() {
                    [Node::Char { class, .. }] => *class,
                    _ if name == "stackrel" => Class::Rel,
                    _ => Class::Ord,
                };
                let (above, below) = if name == "underset" {
                    (None, Some(mark))
                } else {
                    (Some(mark), None)
                };
                Node::Stack {
                    base,
                    above,
                    below,
                    class,
                }
            }
            "substack" => {
                ensure!(self.next() == Some(Token::Open), "missing brace");
                let aligned = std::mem::replace(&mut self.aligned, true);
                let mut rows = vec![];
                loop {
                    rows.push(vec![self.list(&["\\"])?]);
                    if !self.is("\\") {
                        break;
                    }
                    self.at += 1;
                }
                self.aligned = aligned;
                ensure!(self.next() == Some(Token::Close), "missing closing brace");
                table(rows, vec![Align::Center], Spread::Small)
            }
            "xrightarrow" | "xleftarrow" | "xleftrightarrow" | "xRightarrow" | "xLeftarrow"
            | "xmapsto" => {
                let below = self.optional_list()?;
                Node::Arrow {
                    c: match name {
                        "xleftarrow" => '←',
                        "xleftrightarrow" => '↔',
                        "xRightarrow" => '⇒',
                        "xLeftarrow" => '⇐',
                        "xmapsto" => '↦',
                        _ => '→',
                    },
                    above: self.argument()?,
                    below,
                }
            }
            "textcolor" => {
                let colour = self.colour()?;
                Node::Coloured(colour, self.argument()?)
            }
            "phantom" | "hphantom" | "vphantom" | "smash" | "mathstrut" | "strut" => {
                let body = if name.ends_with("strut") {
                    vec![Node::Char {
                        c: '(',
                        class: Class::Ord,
                    }]
                } else {
                    self.argument()?
                };
                Node::Phantom {
                    body,
                    wide: matches!(name, "phantom" | "hphantom" | "smash"),
                    tall: !matches!(name, "hphantom" | "smash"),
                    shown: name == "smash",
                }
            }
            "boxed" | "fbox" => Node::Boxed(self.argument()?),
            "cancel" | "bcancel" | "xcancel" | "sout" => Node::Struck(self.argument()?),
            "not" => {
                let next = self.argument()?;
                Node::Not(Box::new(next.into_iter().next().unwrap_or(Node::Space(0.))))
            }
            "mathop" | "mathbin" | "mathrel" | "mathord" | "mathopen" | "mathclose"
            | "mathpunct" | "mathinner" => {
                let class = match name {
                    "mathop" => Class::Op,
                    "mathbin" => Class::Bin,
                    "mathrel" => Class::Rel,
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathpunct" => Class::Punct,
                    "mathinner" => Class::Inner,
                    _ => Class::Ord,
                };
                Node::Classed(class, self.argument()?)
            }
            "bmod" => Node::Classed(
                Class::Bin,
                vec![Node::Words {
                    text: "mod".into(),
                    style: Letters::Upright,
                    class: Class::Ord,
                    limits: false,
                }],
            ),
            "pmod" | "pod" => {
                let body = self.argument()?;
                let mut inside = vec![Node::Char {
                    c: '(',
                    class: Class::Open,
                }];
                if name == "pmod" {
                    inside.push(Node::Words {
                        text: "mod".into(),
                        style: Letters::Upright,
                        class: Class::Ord,
                        limits: false,
                    });
                    inside.push(Node::Space(1. / 3.));
                }
                inside.extend(body);
                inside.push(Node::Char {
                    c: ')',
                    class: Class::Close,
                });
                inside.insert(0, Node::Space(1.));
                Node::Group(inside)
            }
            "tag" => {
                if self.peek() == Some(&Token::Char('*')) {
                    self.at += 1;
                }
                let text = format!("({})", self.words()?);
                Node::Group(vec![
                    Node::Space(2.),
                    Node::Words {
                        text,
                        style: Letters::Upright,
                        class: Class::Ord,
                        limits: false,
                    },
                ])
            }
            "nonumber" | "notag" | "displaybreak" | "relax" | "allowbreak" => Node::Space(0.),
            "label" => {
                self.words()?;
                Node::Space(0.)
            }
            "begin" => self.environment()?,
            _ => match symbols::symbol(name) {
                Some((class, c)) => Node::Char {
                    c: symbols::letter(c, self.letters),
                    class: if matches!(c, '…' | '⋯') {
                        Class::Inner
                    } else {
                        class
                    },
                },
                None => bail!("unknown command {name}"),
            },
        })
    }
    /// A length without braces, as in \kern3mu.
    fn length(&mut self) -> String {
        let mut size = String::new();
        self.spaces();
        while let Some(Token::Char(c)) = self.peek() {
            let c = *c;
            let done = size.ends_with(|c: char| c.is_ascii_alphabetic());
            if !(c.is_ascii_digit() || "+-.".contains(c) || c.is_ascii_lowercase())
                || done
                    && size
                        .chars()
                        .rev()
                        .take_while(char::is_ascii_alphabetic)
                        .count()
                        == 2
            {
                break;
            }
            size.push(c);
            self.at += 1;
        }
        size
    }

    fn environment(&mut self) -> Result<Node> {
        let name = self.words()?;
        let plain = name.trim_end_matches('*');
        let (spread, fences) = match plain {
            "matrix" => (Spread::Matrix, None),
            "pmatrix" => (Spread::Matrix, Some((Some('('), Some(')')))),
            "bmatrix" => (Spread::Matrix, Some((Some('['), Some(']')))),
            "Bmatrix" => (Spread::Matrix, Some((Some('{'), Some('}')))),
            "vmatrix" => (Spread::Matrix, Some((Some('|'), Some('|')))),
            "Vmatrix" => (Spread::Matrix, Some((Some('‖'), Some('‖')))),
            "smallmatrix" => (Spread::Small, None),
            "array" => (Spread::Matrix, None),
            "cases" | "dcases" => (Spread::Cases, Some((Some('{'), None))),
            "rcases" => (Spread::Cases, Some((None, Some('}')))),
            "aligned" | "align" | "split" | "alignat" | "alignedat" | "eqnarray" | "flalign" => {
                (Spread::Pairs, None)
            }
            "gathered" | "gather" | "equation" | "multline" => (Spread::Pairs, None),
            _ => bail!("unknown environment {name}"),
        };
        let (mut align, mut bars) = (vec![], vec![]);
        match plain {
            "array" => {
                self.optional();
                for c in self.words()?.chars() {
                    match c {
                        'l' | 'c' | 'r' => {
                            bars.resize(bars.len().max(align.len() + 1), false);
                            align.push(match c {
                                'l' => Align::Left,
                                'r' => Align::Right,
                                _ => Align::Center,
                            });
                        }
                        '|' => {
                            bars.resize(align.len() + 1, false);
                            bars[align.len()] = true;
                        }
                        ' ' => (),
                        _ => bail!("unknown column"),
                    }
                }
            }
            "gathered" | "gather" | "equation" | "multline" => align.push(Align::Center),
            "alignat" | "alignedat" => {
                self.words()?;
            }
            "cases" | "dcases" | "rcases" => align = vec![Align::Left, Align::Left],
            "eqnarray" => align = vec![Align::Right, Align::Center, Align::Left],
            _ => {
                self.optional();
            }
        }
        let mut node = self.rows(spread, align, &name)?;
        if let Node::Table { bars: lines, .. } = &mut node {
            *lines = bars;
        }
        if plain == "dcases" {
            node = Node::Styled(Style::Display, vec![node]);
        }
        Ok(match fences {
            Some((open, close)) => Node::Fenced {
                open,
                close,
                parts: vec![vec![node]],
                middle: vec![],
            },
            None => node,
        })
    }
    /// The rows of an environment and its end. Without a name they reach to the end of the formula.
    fn rows(&mut self, spread: Spread, mut align: Vec<Align>, name: &str) -> Result<Node> {
        let aligned = std::mem::replace(&mut self.aligned, true);
        let (mut rows, mut rules) = (vec![], vec![false]);
        let mut row = vec![];
        loop {
            self.spaces();
            while self.is("hline") {
                self.at += 1;
                if let Some(last) = rules.last_mut() {
                    *last = true;
                }
                self.spaces();
            }
            row.push(self.list(&["\\", "end", "cr"])?);
            match self.next() {
                Some(Token::Char('&')) => continue,
                Some(Token::Command(n)) if n == "\\" || n == "cr" => {
                    self.optional();
                    rows.push(std::mem::take(&mut row));
                    rules.push(false);
                }
                Some(Token::Command(n)) if n == "end" && !name.is_empty() => {
                    ensure!(self.words()? == name, "another environment ends");
                    break;
                }
                None if name.is_empty() => {
                    self.at -= 1;
                    break;
                }
                _ => bail!("missing end"),
            }
        }
        // The last line break ends the table and starts no row.
        if row.iter().any(|cell| !cell.is_empty()) {
            rows.push(row);
            rules.push(false);
        }
        self.aligned = aligned;
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        ensure!(
            columns > 0 && columns <= 60 && rows.len() <= 200,
            "table size"
        );
        if name.is_empty() && columns == 1 {
            align = vec![Align::Center];
        }
        for column in align.len()..columns {
            align.push(match spread {
                Spread::Pairs if column % 2 == 0 => Align::Right,
                Spread::Pairs => Align::Left,
                _ => Align::Center,
            });
        }
        let mut node = table(rows, align, spread);
        if let Node::Table { rules: lines, .. } = &mut node {
            *lines = rules;
        }
        Ok(node)
    }
}
fn table(rows: Vec<Vec<Vec<Node>>>, align: Vec<Align>, spread: Spread) -> Node {
    Node::Table {
        rows,
        align,
        bars: vec![],
        rules: vec![],
        spread,
    }
}
/// \rm and its relatives change the letters up to the end of the group.
fn switch(name: &str) -> Option<Letters> {
    Some(match name {
        "rm" => Letters::Upright,
        "bf" | "bold" => Letters::Bold,
        "it" => Letters::Italic,
        "cal" => Letters::Script,
        "sf" => Letters::Sans,
        "tt" => Letters::Mono,
        _ => return None,
    })
}
fn alphabet(name: &str) -> Option<Letters> {
    Some(match name {
        "mathrm" | "mathup" | "rmfamily" => Letters::Upright,
        "mathbf" | "bf" => Letters::Bold,
        "mathit" => Letters::Italic,
        "mathnormal" => Letters::Normal,
        "boldsymbol" | "bm" | "pmb" => Letters::BoldItalic,
        "mathbb" | "Bbb" => Letters::Double,
        "mathcal" | "mathscr" => Letters::Script,
        "mathfrak" | "frak" => Letters::Fraktur,
        "mathsf" => Letters::Sans,
        "mathtt" => Letters::Mono,
        _ => return None,
    })
}
fn large(name: &str) -> Option<(u8, Class)> {
    let base = name.trim_end_matches(['l', 'r', 'm']);
    // \bigl and \bigr belong together. \big alone has the class of its character in TeX: ordinary.
    let class = match &name[base.len()..] {
        "l" => Class::Open,
        "r" => Class::Close,
        "m" => Class::Rel,
        "" => Class::Ord,
        _ => return None,
    };
    let size = match base {
        "big" => 1,
        "Big" => 2,
        "bigg" => 3,
        "Bigg" => 4,
        _ => return None,
    };
    Some((size, class))
}
fn length(text: &str) -> Result<f32> {
    let text = text.trim().replace(' ', "");
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f32 = number.parse()?;
    ensure!(number.abs() <= 1_000., "length too long");
    Ok(number
        * match unit {
            "em" => 1.,
            "ex" => 0.45,
            "mu" => 1. / 18.,
            "pt" => 0.1,
            "cm" => 2.85,
            "mm" => 0.285,
            "px" => 0.075,
            _ => bail!("unknown unit"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_formulas_are_read_and_others_are_refused() {
        for good in [
            r"E = mc^2",
            r"\frac{-b \pm \sqrt{b^2-4ac}}{2a}",
            r"\sum_{i=1}^n i = \frac{n(n+1)}{2}",
            r"\int\limits_0^\infty e^{-x^2}\,dx",
            r"\begin{pmatrix} a & b \\ c & d \\ \end{pmatrix}",
            r"\begin{aligned} a &= b \\[4pt] &= c \end{aligned}",
            r"f(x)=\begin{cases} 1 & x>0 \\ 0 & \text{それ以外} \end{cases}",
            r"\left\{ x \,\middle|\, x > 0 \right.",
            r"\mathbb{R}^n \to \mathcal{L}(\boldsymbol{\theta})",
            r"x'' + x'^2 + x_1'",
            r"\begin{array}{c|cc} a & b & c \\ \hline 1 & 2 & 3 \end{array}",
            r"a \over b",
            r"\overbrace{a+b}^{n}",
            r"\lim_{x \to 0} \sin x",
            r"\sqrt[3]{x}",
            r"a \\ b",
            r"\color{red} a + \textcolor{#00f}{b}",
            r"\not= \bigl( \Bigr] \pmod{n} \hspace{1em} \kern3mu x",
            r"\operatorname*{argmax}_x \mathrm{d}x",
            r"{\bf a} \xrightarrow[b]{a}",
            r"\sum\nolimits_{\substack{a \\ b}}",
        ] {
            assert!(parse(good).is_ok(), "{good}: {:?}", parse(good));
        }
        for bad in [
            "",
            "{",
            "}",
            r"\frac{1}",
            r"\unknown",
            "a^1^2",
            "a & b",
            r"\left( a",
            r"\begin{x}a\end{x}",
            r"\begin{matrix}a",
            "#",
            r"\text{$a$}",
            r"\color{zz}a",
            "^",
        ] {
            assert!(parse(bad).is_err(), "{bad}: {:?}", parse(bad));
        }
        assert!(parse(&"{".repeat(500)).is_err());
        assert!(parse(&"a".repeat(9_000)).is_err());
    }
    #[test]
    fn scripts_and_letters_have_their_shape() {
        let char = |c, class| Node::Char { c, class };
        assert_eq!(parse("x_1^2").unwrap(), parse("x^2_1").unwrap());
        assert_eq!(
            parse(r"\mathrm{h}h-").unwrap(),
            [
                Node::Group(vec![char('h', Class::Ord)]),
                char('ℎ', Class::Ord),
                char('−', Class::Bin)
            ]
        );
        assert_eq!(parse(r"\Gamma").unwrap(), [char('Γ', Class::Ord)]);
    }
}
