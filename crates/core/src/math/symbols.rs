//! The commands that stand for one character, by their class.

/// How an atom is spaced against its neighbours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Ord,
    /// A large operator or a function name.
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}
use Class::*;

/// `name character` pairs. A letter after a command ends its name, so names are letters only.
const TABLE: &[(Class, &str)] = &[
    (
        Ord,
        "alpha α beta β gamma γ delta δ epsilon ϵ varepsilon ε zeta ζ eta η theta θ vartheta ϑ iota ι kappa κ \
         varkappa ϰ lambda λ mu μ nu ν xi ξ omicron ο pi π varpi ϖ rho ρ varrho ϱ sigma σ varsigma ς tau τ \
         upsilon υ phi ϕ varphi φ chi χ psi ψ omega ω digamma ϝ Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π \
         Sigma Σ Upsilon Υ Phi Φ Psi Ψ Omega Ω infty ∞ partial ∂ nabla ∇ ell ℓ hbar ℏ hslash ℏ imath ı jmath ȷ Re ℜ \
         Im ℑ wp ℘ aleph ℵ beth ℶ gimel ℷ daleth ℸ forall ∀ exists ∃ nexists ∄ emptyset ∅ varnothing ∅ neg ¬ lnot ¬ \
         top ⊤ bot ⊥ angle ∠ measuredangle ∡ sphericalangle ∢ triangle △ triangledown ▽ square □ Box □ Diamond ◇ \
         blacksquare ■ lozenge ◊ blacklozenge ⧫ bigstar ★ clubsuit ♣ diamondsuit ♢ heartsuit ♡ spadesuit ♠ \
         flat ♭ natural ♮ sharp ♯ prime ′ backprime ‵ degree ° checkmark ✓ maltese ✠ surd √ complement ∁ \
         eth ð mho ℧ Finv Ⅎ Game ⅁ Bbbk 𝕜 circledR ® circledS Ⓢ yen ¥ pounds £ copyright © S § P ¶ dag † ddag ‡ \
         R ℝ N ℕ Z ℤ Q ℚ C ℂ reals ℝ \
         ldots … dots … dotsc … dotso … cdots ⋯ dotsb ⋯ dotsm ⋯ dotsi ⋯ vdots ⋮ ddots ⋱ mathellipsis … \
         diagup ╱ diagdown ╲ blacktriangle ▲ blacktriangledown ▼ Vert ‖ vert | backslash \\",
    ),
    (
        Bin,
        "pm ± mp ∓ times × div ÷ cdot ⋅ ast ∗ star ⋆ circ ∘ bullet ∙ oplus ⊕ ominus ⊖ otimes ⊗ oslash ⊘ odot ⊙ \
         cap ∩ cup ∪ uplus ⊎ sqcap ⊓ sqcup ⊔ vee ∨ lor ∨ wedge ∧ land ∧ setminus ∖ smallsetminus ∖ wr ≀ amalg ⨿ \
         dagger † ddagger ‡ diamond ⋄ bigtriangleup △ bigtriangledown ▽ triangleleft ◁ triangleright ▷ bigcirc ◯ \
         ltimes ⋉ rtimes ⋊ leftthreetimes ⋋ rightthreetimes ⋌ curlywedge ⋏ curlyvee ⋎ barwedge ⊼ veebar ⊻ \
         doublebarwedge ⩞ circledast ⊛ circledcirc ⊚ circleddash ⊝ boxplus ⊞ boxminus ⊟ boxtimes ⊠ boxdot ⊡ \
         divideontimes ⋇ dotplus ∔ intercal ⊺ Cap ⋒ Cup ⋓ centerdot ⋅ unlhd ⊴ unrhd ⊵ lhd ⊲ rhd ⊳ And &",
    ),
    (
        Rel,
        "leq ≤ le ≤ geq ≥ ge ≥ leqslant ⩽ geqslant ⩾ leqq ≦ geqq ≧ neq ≠ ne ≠ equiv ≡ sim ∼ simeq ≃ approx ≈ \
         approxeq ≊ cong ≅ propto ∝ varpropto ∝ ll ≪ gg ≫ lll ⋘ ggg ⋙ lt < gt > doteq ≐ doteqdot ≑ triangleq ≜ \
         coloneqq ≔ coloneq ≔ eqqcolon ≕ circeq ≗ bumpeq ≏ Bumpeq ≎ asymp ≍ bowtie ⋈ Join ⋈ smile ⌣ frown ⌢ \
         in ∈ notin ∉ ni ∋ owns ∋ subset ⊂ supset ⊃ subseteq ⊆ supseteq ⊇ nsubseteq ⊈ nsupseteq ⊉ subsetneq ⊊ \
         supsetneq ⊋ subseteqq ⫅ supseteqq ⫆ Subset ⋐ Supset ⋑ sqsubset ⊏ sqsupset ⊐ sqsubseteq ⊑ sqsupseteq ⊒ \
         prec ≺ succ ≻ preceq ⪯ succeq ⪰ preccurlyeq ≼ succcurlyeq ≽ precsim ≾ succsim ≿ curlyeqprec ⋞ curlyeqsucc ⋟ \
         perp ⊥ parallel ∥ nparallel ∦ mid ∣ nmid ∤ vdash ⊢ dashv ⊣ vDash ⊨ models ⊨ Vdash ⊩ Vvdash ⊪ nvdash ⊬ nvDash ⊭ \
         lesssim ≲ gtrsim ≳ lessgtr ≶ gtrless ≷ lesseqgtr ⋚ gtreqless ⋛ lessapprox ⪅ gtrapprox ⪆ lessdot ⋖ gtrdot ⋗ \
         nless ≮ ngtr ≯ nleq ≰ ngeq ≱ lneq ⪇ gneq ⪈ lneqq ≨ gneqq ≩ lnsim ⋦ gnsim ⋧ nprec ⊀ nsucc ⊁ nsim ≁ ncong ≇ \
         trianglelefteq ⊴ trianglerighteq ⊵ vartriangleleft ⊲ vartriangleright ⊳ ntriangleleft ⋪ ntriangleright ⋫ \
         blacktriangleleft ◀ blacktriangleright ▶ between ≬ pitchfork ⋔ backsim ∽ backsimeq ⋍ thicksim ∼ thickapprox ≈ \
         therefore ∴ because ∵ vartriangle △ eqcirc ≖ risingdotseq ≓ fallingdotseq ≒ \
         to → rightarrow → gets ← leftarrow ← leftrightarrow ↔ uparrow ↑ downarrow ↓ updownarrow ↕ Rightarrow ⇒ \
         Leftarrow ⇐ Leftrightarrow ⇔ Uparrow ⇑ Downarrow ⇓ Updownarrow ⇕ longrightarrow ⟶ longleftarrow ⟵ \
         longleftrightarrow ⟷ Longrightarrow ⟹ Longleftarrow ⟸ Longleftrightarrow ⟺ implies ⟹ impliedby ⟸ iff ⟺ \
         mapsto ↦ longmapsto ⟼ hookrightarrow ↪ hookleftarrow ↩ rightharpoonup ⇀ rightharpoondown ⇁ leftharpoonup ↼ \
         leftharpoondown ↽ rightleftharpoons ⇌ leftrightharpoons ⇋ upharpoonright ↾ upharpoonleft ↿ downharpoonright ⇂ \
         downharpoonleft ⇃ nearrow ↗ searrow ↘ swarrow ↙ nwarrow ↖ rightsquigarrow ⇝ leadsto ⇝ leftrightsquigarrow ↭ \
         twoheadrightarrow ↠ twoheadleftarrow ↞ rightarrowtail ↣ leftarrowtail ↢ looparrowright ↬ looparrowleft ↫ \
         curvearrowright ↷ curvearrowleft ↶ circlearrowright ↻ circlearrowleft ↺ rightrightarrows ⇉ leftleftarrows ⇇ \
         upuparrows ⇈ downdownarrows ⇊ rightleftarrows ⇄ leftrightarrows ⇆ Lsh ↰ Rsh ↱ dashrightarrow ⇢ dashleftarrow ⇠ \
         multimap ⊸ nrightarrow ↛ nleftarrow ↚ nRightarrow ⇏ nLeftarrow ⇍ nleftrightarrow ↮ nLeftrightarrow ⇎ \
         Rrightarrow ⇛ Lleftarrow ⇚",
    ),
    (
        Op,
        "sum ∑ prod ∏ coprod ∐ int ∫ iint ∬ iiint ∭ oint ∮ oiint ∯ oiiint ∰ bigcap ⋂ bigcup ⋃ bigvee ⋁ bigwedge ⋀ \
         bigoplus ⨁ bigotimes ⨂ bigodot ⨀ biguplus ⨄ bigsqcup ⨆ smallint ∫",
    ),
    (
        Open,
        "langle ⟨ lbrace { lbrack [ lfloor ⌊ lceil ⌈ lvert | lVert ‖ lgroup ⟮ llbracket ⟦ ulcorner ⌜ llcorner ⌞ lparen (",
    ),
    (
        Close,
        "rangle ⟩ rbrace } rbrack ] rfloor ⌋ rceil ⌉ rvert | rVert ‖ rgroup ⟯ rrbracket ⟧ urcorner ⌝ lrcorner ⌟ rparen )",
    ),
    (Punct, "colon :"),
];

/// Functions that are written upright. The first ones put their limits below in a displayed formula.
pub const LIMITS: &str =
    "lim limsup liminf max min sup inf det gcd Pr argmax argmin injlim projlim varlimsup varliminf";
pub const NAMES: &str = "sin cos tan cot sec csc sinh cosh tanh coth arcsin arccos arctan arg deg dim exp hom ker lg ln log";

/// Marks above one or more characters, and whether they grow with them.
const ACCENTS: &str =
    "hat ̂ check ̌ tilde ̃ acute ́ grave ̀ dot ̇ ddot ̈ dddot ⃛ breve ̆ bar ̄ vec ⃗ mathring ̊";
const WIDE: &str =
    "widehat ̂ widetilde ̃ widecheck ̌ overrightarrow ⃗ overleftarrow ⃖ overleftrightarrow ⃡";

fn pair(list: &str, name: &str) -> Option<char> {
    let mut words = list.split_whitespace();
    while let (Some(word), Some(value)) = (words.next(), words.next()) {
        if word == name {
            return value.chars().next();
        }
    }
    None
}
pub fn symbol(name: &str) -> Option<(Class, char)> {
    TABLE
        .iter()
        .find_map(|(class, list)| pair(list, name).map(|c| (*class, c)))
}
pub fn accent(name: &str) -> Option<(char, bool)> {
    pair(ACCENTS, name)
        .map(|c| (c, false))
        .or_else(|| pair(WIDE, name).map(|c| (c, true)))
}
/// The class of a character that is typed as it is.
pub fn typed(c: char) -> (Class, char) {
    match c {
        '-' => (Bin, '−'),
        '*' => (Bin, '∗'),
        '+' => (Bin, c),
        '/' | '.' | '\'' | '"' | '@' | '!' | '?' | '|' => match c {
            '!' | '?' => (Close, c),
            _ => (Ord, c),
        },
        '=' | '<' | '>' | ':' => (Rel, c),
        '(' | '[' => (Open, c),
        ')' | ']' => (Close, c),
        ',' | ';' | '、' | '，' => (Punct, c),
        _ => TABLE
            .iter()
            .find(|(_, list)| {
                list.split_whitespace()
                    .skip(1)
                    .step_by(2)
                    .any(|value| value.starts_with(c))
            })
            .map_or((Ord, c), |(class, _)| (*class, c)),
    }
}
/// Every character the table can ask the font for.
#[cfg(test)]
pub fn all() -> impl Iterator<Item = char> {
    TABLE
        .iter()
        .map(|(_, list)| *list)
        .chain([ACCENTS, WIDE])
        .flat_map(|list| list.split_whitespace().skip(1).step_by(2))
        .filter_map(|value| value.chars().next())
}

/// The styles of letters that Unicode has as characters of their own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Letters {
    /// Latin and small Greek letters slant, digits and capital Greek letters do not.
    #[default]
    Normal,
    Upright,
    Italic,
    Bold,
    BoldItalic,
    Double,
    Script,
    Fraktur,
    Sans,
    Mono,
}
pub fn letter(c: char, style: Letters) -> char {
    use Letters::*;
    let at = |base: u32, first: char| char::from_u32(base + (c as u32 - first as u32)).unwrap_or(c);
    let style = match (style, c) {
        (
            Normal,
            'a'..='z' | 'A'..='Z' | 'α'..='ω' | 'ϵ' | 'ϑ' | 'ϕ' | 'ϱ' | 'ϖ' | 'ϰ' | 'ı' | 'ȷ' | '∂',
        ) => Italic,
        (Normal, _) => Upright,
        (style, _) => style,
    };
    // Letters that had their own characters before the blocks of mathematical letters.
    match (style, c) {
        (Italic, 'h') => return 'ℎ',
        (Italic, 'ı') => return '𝚤',
        (Italic, 'ȷ') => return '𝚥',
        (Script, 'B') => return 'ℬ',
        (Script, 'E') => return 'ℰ',
        (Script, 'F') => return 'ℱ',
        (Script, 'H') => return 'ℋ',
        (Script, 'I') => return 'ℐ',
        (Script, 'L') => return 'ℒ',
        (Script, 'M') => return 'ℳ',
        (Script, 'R') => return 'ℛ',
        (Script, 'e') => return 'ℯ',
        (Script, 'g') => return 'ℊ',
        (Script, 'o') => return 'ℴ',
        (Fraktur, 'C') => return 'ℭ',
        (Fraktur, 'H') => return 'ℌ',
        (Fraktur, 'I') => return 'ℑ',
        (Fraktur, 'R') => return 'ℜ',
        (Fraktur, 'Z') => return 'ℨ',
        (Double, 'C') => return 'ℂ',
        (Double, 'H') => return 'ℍ',
        (Double, 'N') => return 'ℕ',
        (Double, 'P') => return 'ℙ',
        (Double, 'Q') => return 'ℚ',
        (Double, 'R') => return 'ℝ',
        (Double, 'Z') => return 'ℤ',
        _ => (),
    }
    let (capital, small, digit, greek) = match style {
        Italic => (0x1D434, 0x1D44E, 0, 0x1D6E2),
        Bold => (0x1D400, 0x1D41A, 0x1D7CE, 0x1D6A8),
        BoldItalic => (0x1D468, 0x1D482, 0x1D7CE, 0x1D71C),
        Double => (0x1D538, 0x1D552, 0x1D7D8, 0),
        Script => (0x1D49C, 0x1D4B6, 0, 0),
        Fraktur => (0x1D504, 0x1D51E, 0, 0),
        Sans => (0x1D5A0, 0x1D5BA, 0x1D7E2, 0),
        Mono => (0x1D670, 0x1D68A, 0x1D7F6, 0),
        Normal | Upright => return c,
    };
    match c {
        'A'..='Z' => at(capital, 'A'),
        'a'..='z' => at(small, 'a'),
        '0'..='9' if digit > 0 => at(digit, '0'),
        'Α'..='Ω' if greek > 0 => at(greek, 'Α'),
        'α'..='ω' if greek > 0 => at(greek + 26, 'α'),
        '∂' if greek > 0 => at(greek + 51, '∂'),
        'ϵ' if greek > 0 => at(greek + 52, 'ϵ'),
        'ϑ' if greek > 0 => at(greek + 53, 'ϑ'),
        'ϰ' if greek > 0 => at(greek + 54, 'ϰ'),
        'ϕ' if greek > 0 => at(greek + 55, 'ϕ'),
        'ϱ' if greek > 0 => at(greek + 56, 'ϱ'),
        'ϖ' if greek > 0 => at(greek + 57, 'ϖ'),
        '∇' if greek > 0 && style != Italic => at(greek + 25, '∇'),
        _ => c,
    }
}

/// Colours by name for `\color` and `\textcolor`.
pub fn colour(name: &str) -> Option<u32> {
    let name = name.trim();
    if let Some(code) = name.strip_prefix('#') {
        return match code.len() {
            6 => u32::from_str_radix(code, 16).ok(),
            3 => u32::from_str_radix(code, 16).ok().map(|n| {
                let (r, g, b) = (n >> 8, n >> 4 & 15, n & 15);
                (r * 17) << 16 | (g * 17) << 8 | (b * 17)
            }),
            _ => None,
        };
    }
    // Shades that stay readable on a light and on a dark page.
    Some(match name.to_lowercase().as_str() {
        "red" => 0xD0342C,
        "blue" => 0x3B7DD8,
        "green" => 0x2E8B40,
        "orange" => 0xD97706,
        "purple" | "violet" => 0x9553C8,
        "magenta" | "pink" => 0xCC4A94,
        "cyan" | "teal" => 0x16909C,
        "gray" | "grey" | "lightgray" | "darkgray" => 0x808080,
        "brown" => 0xA0673A,
        "yellow" => 0xB59000,
        _ => return None,
    })
}
