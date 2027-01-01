use serde_json::{Value, json};

fn parse(text: &str) -> Value {
    sanukite::execute(&json!({"op":"parse","text":text})).unwrap()
}

/// The source without everything that a reading view leaves out.
fn read(text: &str) -> String {
    let doc = parse(text);
    let mut out = String::new();
    let mut at = 0;
    for part in doc["hidden"].as_array().unwrap() {
        let start = part["start"].as_u64().unwrap() as usize;
        assert!(start >= at, "{part} overlaps in {text:?}");
        out.push_str(&text[at..start]);
        at = part["end"].as_u64().unwrap() as usize;
    }
    out + &text[at..]
}

fn spans<'a>(text: &'a str, wanted: &str) -> Vec<&'a str> {
    parse(text)["spans"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == wanted)
        .map(|s| &text[s["start"].as_u64().unwrap() as usize..s["end"].as_u64().unwrap() as usize])
        .collect()
}

#[test]
fn delimiters_are_left_out() {
    assert_eq!(read("# 見出し\n"), "見出し\n");
    assert_eq!(read("## 閉じる ##\n"), "閉じる\n");
    assert_eq!(read("題名\n===\n本文\n"), "題名\n\n本文\n");
    assert_eq!(read("**太字**と*斜体*と~~消す~~\n"), "太字と斜体と消す\n");
    assert_eq!(read("***両方***と**中に*斜体*も**\n"), "両方と中に斜体も\n");
    assert_eq!(read("`a`と`` b`c ``\n"), "aと b`c \n");
    assert_eq!(
        read("[[会議]]と[[会議#議題|見る]]と[表](a%20b.md \"題\")\n"),
        "会議と見ると表\n"
    );
    assert_eq!(read("[**太い**表](a.md)\n"), "太い表\n");
    // A picture or an embedded note takes the place of its source in each client.
    assert_eq!(read("![[会議]] ![絵](a.png)\n"), "![[会議]] ![絵](a.png)\n");
    // What looks like a delimiter stays in code and in plain text.
    assert_eq!(
        read("```rust\nlet a = \"**b**\";\n```\n"),
        "\nlet a = \"**b**\";\n\n"
    );
    assert_eq!(
        read("2 * 3 * 4 と #1 と a_b_c\n"),
        "2 * 3 * 4 と #1 と a_b_c\n"
    );
    assert_eq!(read("~~~\n閉じない\n"), "\n閉じない\n");
    assert_eq!(read("```\n```\n"), "\n\n");
    assert_eq!(read("---\ntags: [a]\n---\n本文\n"), "\ntags: a\n\n本文\n");
}

#[test]
fn lists_have_markers_and_depth() {
    let text = "- 一\n  続き\n  - 二\n    1. 三\n- [ ] 作業\n  - [x] 済み\n";
    assert_eq!(read(text), "- 一\n続き\n- 二\n1. 三\n[ ] 作業\n[x] 済み\n");
    assert_eq!(spans(text, "bullet"), ["-", "-"]);
    assert_eq!(spans(text, "number"), ["1."]);
    assert_eq!(spans(text, "task"), ["[ ]", "[x]"]);
    // The spaces in front of a nested item belong to it, so that a line has one depth.
    assert_eq!(spans(text, "item3"), ["    1. 三"]);
    assert_eq!(spans(text, "continued"), ["  続き"]);
    assert_eq!(spans(text, "item1").len(), 2);
    // Eight levels are drawn like six.
    let deep: String = (0..8)
        .map(|n| format!("{}- {n}\n", "  ".repeat(n)))
        .collect();
    assert_eq!(spans(&deep, "item6").len(), 3);
    assert_eq!(spans("- \n- a\n", "bullet"), ["-", "-"]);
    // Four spaces are more than an item needs here.
    assert_eq!(spans("- a\n    - b\n", "bullet"), ["-", "-"]);
    assert_eq!(spans("10) a\n", "number"), ["10)"]);
    // Obsidian indents with a tab.
    let tabs = "- a\n\t- b\n\t\t- c\n\t- [ ] d\n1. e\n\t1. f\n";
    assert_eq!(spans(tabs, "bullet"), ["-", "-", "-"]);
    assert_eq!(read(tabs), "- a\n- b\n- c\n[ ] d\n1. e\n1. f\n");
}

#[test]
fn quotes_lose_their_marks_on_every_line() {
    assert_eq!(
        read("> 一\n> > 二\n>\n>三\nまだ引用\n\n外\n"),
        "一\n二\n\n三\nまだ引用\n\n外\n"
    );
    assert_eq!(read("> - 一\n>   続き\n"), "- 一\n続き\n");
    assert_eq!(read("- 一\n\n  > 引用\n"), "- 一\n\n引用\n");
    assert_eq!(read("> ```\n>   a > b\n> ```\n"), "\n  a > b\n\n");
}

#[test]
fn rules_are_not_headings_or_properties() {
    let text = "一\n\n---\n\n***\n二\n---\n";
    assert_eq!(spans(text, "rule"), ["---", "***"]);
    assert_eq!(spans(text, "heading2"), ["二\n---"]);
}

#[test]
fn tables_have_cells_without_delimiters() {
    let text = "前\n\n| 名前 | **数** | |\n|:--|--:|:-:|\n| [[会議\\|見る]] | `1` ~~2~~ |\n| a \\| b | [表](b.md) | 後 |\n\n後\n";
    let doc = parse(text);
    let table = &doc["tables"][0];
    assert_eq!(table["align"], json!(["left", "right", "center"]));
    let rows: Vec<Vec<&str>> = table["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            r.as_array()
                .unwrap()
                .iter()
                .map(|c| c["text"].as_str().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(rows[0], ["名前", "数", ""]);
    assert_eq!(rows[1][1], "1 2");
    assert_eq!(rows[2], ["a | b", "表", "後"]);
    assert!(rows.iter().all(|r| r.len() == 3));
    assert_eq!(table["rows"][2][1]["target"], "b.md");
    assert_eq!(table["rows"][2][0]["target"], Value::Null);
    assert_eq!(
        table["rows"][1][1]["pieces"],
        json!([{"text":"1","look":["code"]},{"text":" ","look":[]},{"text":"2","look":["strike"]}])
    );
    assert_eq!(
        table["rows"][2][1]["pieces"],
        json!([{"text":"表","look":[],"target":"b.md"}])
    );
    assert_eq!(table["rows"][2][0]["pieces"], Value::Null);
    let web = parse("| [a](https://example.com) **b *c*** |\n|--|\n");
    assert_eq!(
        web["tables"][0]["rows"][0][0]["pieces"],
        json!([
            {"text":"a","look":[],"web":"https://example.com"}, {"text":" ","look":[]},
            {"text":"b ","look":["strong"]}, {"text":"c","look":["strong","italic"]}
        ])
    );
    let (start, end) = (
        table["start"].as_u64().unwrap() as usize,
        table["end"].as_u64().unwrap() as usize,
    );
    assert!(text[start..end].starts_with("| 名前") && text[start..end].ends_with("| 後 |"));
}

#[test]
fn code_keeps_its_colours_in_a_quote_and_a_list() {
    let text = "> ```js\n> /* 二\n> 行 */ let a\n> ```\n\n- 項目\n\n  ```py\n  x = 1\n  return\n  ```\n\n    let b\n";
    assert_eq!(spans(text, "code-comment"), ["/* 二", "行 */"]);
    assert_eq!(spans(text, "code-keyword"), ["let", "return"]);
    assert_eq!(spans(text, "code-number"), ["1"]);
}

#[test]
fn a_callout_has_a_tone_and_a_title() {
    let text = "> [!warning]- 注意 **強調**\n> 本文\n>\n> > [!tip]\n> > 入れ子\n\n> [!自作] 引用\n\n> [!mine] 題\n";
    assert_eq!(spans(text, "callout-title"), ["注意 **強調**", "tip", "題"]);
    assert_eq!(spans(text, "callout-orange").len(), 1);
    assert_eq!(spans(text, "callout-teal"), ["> > [!tip]\n> > 入れ子"]);
    assert_eq!(spans(text, "callout-blue"), ["> [!mine] 題"]);
    assert_eq!(spans(text, "quote").len(), 4);
    assert_eq!(
        read(text),
        "注意 強調\n本文\n\ntip\n入れ子\n\n[!自作] 引用\n\n題\n"
    );
}

#[test]
fn formulas_are_found_and_prices_are_not() {
    let text = "式$x_1*y*$と$5か$6、$100の本と$200の本。`$a$`\n\n$$\n\\frac{a}{b}\n$$\n\n> $$x\n> y$$\n\n|a|\n|-|\n|$b$|\n";
    let doc = parse(text);
    let math: Vec<_> = doc["math"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["tex"].as_str().unwrap(), m["display"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        math,
        [
            ("x_1*y*", false),
            ("\n\\frac{a}{b}\n", true),
            ("x\ny", true)
        ]
    );
    let cell = &doc["tables"][0]["rows"][1][0];
    assert_eq!(cell["text"], "b");
    assert_eq!(cell["pieces"][0]["look"], json!(["code", "math"]));
    assert_eq!(spans(text, "italic").len(), 0);
}

#[test]
fn words_between_equals_signs_are_marked() {
    let text = "a ==b **c** d== e\n\n1 == 2 == 3 ==x\n\ny== `==z==` ==日本==語\n\n===\n";
    assert_eq!(spans(text, "mark"), ["==b **c** d==", "==日本=="]);
    assert!(read(text).starts_with("a b c d e\n\n1 == 2 == 3 ==x\n\ny== ==z== 日本語\n"));
    assert_eq!(spans("```\n==a==\n```\n", "mark"), [""; 0]);
    assert_eq!(spans("---\na: ==b==\n---\n", "mark"), [""; 0]);
    let cell = parse("| ==a **b**== c | ==d |\n|--|--|\n");
    assert_eq!(
        cell["tables"][0]["rows"][0],
        json!([
            {"text":"a b c","start":1,"end":16,"target":null,"pieces":[
                {"text":"a ","look":["mark"]}, {"text":"b","look":["mark","strong"]}, {"text":" c","look":[]}
            ]},
            {"text":"==d","start":17,"end":22,"target":null}
        ])
    );
}

#[test]
fn a_heading_has_a_plain_title_and_a_link_in_a_table_its_target() {
    let doc = parse("# **海**の ==[[波|音]]== と `x`\n\n| [[海\\|波]] |\n|--|\n");
    assert_eq!(doc["headings"][0]["plain"], "海の 音 と x");
    assert_eq!(doc["headings"][0]["title"], "**海**の ==[[波|音]]== と `x`");
    assert_eq!(doc["links"][1]["target"], "海");
    assert_eq!(doc["tables"][0]["rows"][0][0]["pieces"][0]["text"], "波");
}

#[test]
fn a_comment_is_left_out_of_what_is_read() {
    let without = |text: &str| {
        let doc = parse(text);
        let mut out = text.to_owned();
        for part in doc["comments"].as_array().unwrap().iter().rev() {
            let place = |name: &str| part[name].as_u64().unwrap() as usize;
            out.replace_range(place("start")..place("end"), "");
        }
        out
    };
    let text = "海 %%[[山]] **a**%% と\n\n%%\n# 題\n\n![[絵.png]]\n%%\n\n終 %%1\n\n2%%\n";
    assert_eq!(without(text), "海  と\n\n終 %%1\n\n2%%\n");
    assert_eq!(
        spans(text, "comment"),
        ["%%[[山]] **a**%%", "%%\n# 題\n\n![[絵.png]]\n%%"]
    );
    let doc = parse(text);
    assert_eq!((&doc["links"], &doc["headings"]), (&json!([]), &json!([])));
    assert_eq!(doc["hidden"], json!([]));
    assert_eq!(without("a\n%%x%%\nb %%y%%"), "a\nb ");
    assert_eq!(without("%%x%%\n\nb"), "b");
    assert_eq!(without("- %%x%%\n> a\n> %%y%%\n> b\n"), "- \n> a\n> b\n");
    for whole in [
        "`%%a%%` $%%b%%$",
        "```\n%%a%%\n```",
        "---\na: '%%b%%'\n---\n",
        "100%% と 5",
        "[a](x%%y) [b](x%%y)",
    ] {
        assert_eq!(without(whole), whole);
    }
    assert_eq!(parse("# 題 %%b%%\n")["headings"][0]["plain"], "題");
    let table = parse("| a %%b%% c | %%d |\n|--|--|\n");
    assert_eq!(table["tables"][0]["rows"][0][0]["text"], "a  c");
    assert_eq!(table["tables"][0]["rows"][0][1]["text"], "%%d");
}

#[test]
fn a_callout_can_be_folded() {
    let text = "> [!warning]- 注意\n> 本文\n> > [!tip]+\n> > 中\n\n> [!note] 題\n> a\n\n> [!faq]-\n\n> [!faq]- b\n> c";
    let folds = parse(text)["folds"].clone();
    let folds: Vec<_> = folds
        .as_array()
        .unwrap()
        .iter()
        .map(|fold| {
            let place = |name: &str| fold[name].as_u64().unwrap() as usize;
            let body = &text[place("start")..place("end")];
            (body, fold["closed"].as_bool().unwrap())
        })
        .collect();
    assert_eq!(
        folds,
        [
            ("> 本文\n> > [!tip]+\n> > 中\n", true),
            ("> > 中\n", false),
            ("> c", true)
        ]
    );
    assert_eq!(spans(text, "titlecase"), ["tip", "faq"]);
}

#[test]
fn properties_have_names() {
    let text = "---\ntags: [海]\ndate: 2026-01-01T09:00\nlist:\n  - a: b\n# c: d\n---\n本文: x\n";
    assert_eq!(spans(text, "property"), ["tags", "date", "list"]);
    assert_eq!(spans(text, "properties").len(), 1);
    assert_eq!(
        read(text),
        "\ntags: 海\ndate: 2026-01-01T09:00\nlist:\n  - a: b\n# c: d\n\n本文: x\n"
    );
    let text = "---\nup: \"[[企画|計画]]\"\nweb: https://example.com/a\nall: [\"a, b\", '[[海#潮]]', it's]\nmore:\n  - \"[[波]]\"\n# [[無視]]\n---\n";
    assert_eq!(
        read(text),
        "\nup: 計画\nweb: https://example.com/a\nall: a, b, 海#潮, it's\nmore:\n  - 波\n# [[無視]]\n\n"
    );
    let doc = parse(text);
    let targets: Vec<_> = doc["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["target"])
        .collect();
    assert_eq!(targets, ["企画", "海#潮", "波"]);
    assert_eq!(doc["web"][0]["address"], "https://example.com/a");
    assert_eq!(spans(text, "bullet"), ["-"]);
}

#[test]
fn bold_ends_beside_a_sign_where_words_have_no_spaces() {
    for (text, bold, said) in [
        (
            "**締切は1月20日（水）**まで",
            "**締切は1月20日（水）**",
            "締切は1月20日（水）まで",
        ),
        ("**「引用」**です", "**「引用」**", "「引用」です"),
        (
            "今日は**「引用」**です",
            "**「引用」**",
            "今日は「引用」です",
        ),
        ("値は**`x`**で", "**`x`**", "値はxで"),
        ("**[海](b.md)**へ", "**[海](b.md)**", "海へ"),
        ("**완료(끝)**입니다", "**완료(끝)**", "완료(끝)입니다"),
    ] {
        assert_eq!(spans(text, "strong"), [bold], "{text}");
        assert_eq!(read(text), said, "{text}");
    }
    let text = "一つ目は**（水）**まで、二つ目は**（木）**まで。~~「無し」~~と `日**「` と 5*3*2\n";
    assert_eq!(spans(text, "strong"), ["**（水）**", "**（木）**"]);
    assert_eq!(spans(text, "strike"), ["~~「無し」~~"]);
    assert_eq!(spans(text, "code"), ["`日**「`"]);
    let doc = parse("# 第**（一）**章\n");
    assert_eq!(doc["headings"][0]["plain"], "第（一）章");
}

#[test]
fn comments_of_html_are_comments_too() {
    let text = "a <!-- b --> c\n\n<!--\n[[無い]]\n-->\n\n`<!-- d -->`\n";
    let doc = parse(text);
    assert_eq!(
        spans(text, "comment"),
        ["<!-- b -->", "<!--\n[[無い]]\n-->"]
    );
    assert_eq!(doc["links"], json!([]));
    assert_eq!(doc["comments"].as_array().unwrap().len(), 2);
}

#[test]
fn names_of_characters_say_what_they_stand_for() {
    let text = "a &amp; b &copy;&lt;c&gt; &unknown; `&amp;` &\n\n```\n&amp;\n```\n";
    let doc = parse(text);
    let found: Vec<_> = doc["entities"].as_array().unwrap().iter().collect();
    let shown: Vec<_> = found.iter().map(|e| e["text"].as_str().unwrap()).collect();
    assert_eq!(shown, ["&", "©", "<", ">"]);
    assert_eq!(found[1]["start"], 10);
    assert_eq!(found[1]["end"], 16);
}

#[test]
fn code_in_a_list_leaves_no_row_for_its_fence() {
    assert_eq!(read("- a\n\n  ```sh\n  b\n  ```\n"), "- a\n\n\nb\n\n");
}

#[test]
fn escapes_and_tags_are_read_as_what_they_mean() {
    assert_eq!(read(r"\*a\* \\ \[b\] c\d 1\. `\*`"), r"*a* \ [b] c\d 1. \*");
    let text = "<b>太い</b> <U>線</U> H<sub>2</sub>O a < b <i>開き <mark>印</mark>\n";
    assert_eq!(read(text), "太い 線 H<sub>2</sub>O a < b <i>開き 印\n");
    assert_eq!(spans(text, "underline"), ["<U>線</U>"]);
    assert_eq!(spans(text, "strong"), ["<b>太い</b>"]);
    let cell = parse("| a<br>b <b>c</b> \\* |\n|--|\n");
    let cell = &cell["tables"][0]["rows"][0][0];
    assert_eq!(cell["text"], "a\nb c *");
    assert_eq!(cell["pieces"][1], json!({"text":"c","look":["strong"]}));
}

#[test]
fn what_cannot_be_shown_has_a_name() {
    let text = "![[添付/報告.pdf]] ![[a.png|300]] ![[a.png|海|300x20]] ![[会議#議題]] ![絵|200](b.png) ![](x/%20c.png \"t\") ![](https://example.com/d.png?e=f)";
    let names: Vec<_> = parse(text)["embeds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let at = |key: &str| e["name"][key].as_u64().unwrap() as usize;
            &text[at("start")..at("end")]
        })
        .collect();
    assert_eq!(
        names,
        ["報告.pdf", "a.png", "海", "会議", "絵", "%20c.png", "d.png"]
    );
}

#[test]
fn a_footnote_is_not_a_link_to_a_note() {
    let text = "本文[^1]と[^無い]\n\n[^1]: 脚注\n";
    let doc = parse(text);
    assert_eq!(doc["links"], json!([]));
    assert_eq!(spans(text, "footnote"), ["[^1]", "[^1]:"]);
    assert_eq!(read(text), "本文1と[^無い]\n\n1 脚注\n");
}

#[test]
fn any_mixture_of_syntax_stays_inside_the_source() {
    let pieces = [
        "- ", "1. ", "> ", "  ", "\t", "\n", "\n\n", "#", " ", "**", "*", "~~", "`", "```", "|",
        "---", "|--|", "[[", "]]", "[^1]", "[^1]:", "[", "](a.md)", "![", "日本", "é", "🗻", "[ ]",
        "[x] ", "a", "\\", "<b>", "&amp;", "=", "```rs\n", "$", "<!--", "-->", "$$", "[!note]",
        "- x", "==", "</b>", "<br>", "<b>", "</b>", "<br>", "%%", "> [!a]- ", "\n> ",
    ];
    let mut seed = 7u64;
    for _ in 0..30_000 {
        let mut text = String::new();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut bits = seed;
        for _ in 0..12 {
            text.push_str(pieces[(bits % pieces.len() as u64) as usize]);
            bits /= pieces.len() as u64;
            bits ^= seed.rotate_left(31) >> 20;
        }
        read(&text);
        let doc = parse(&text);
        for part in ["comments", "folds"].map(|name| doc[name].as_array().unwrap()) {
            let mut last = 0;
            for range in part {
                let place = |name: &str| range[name].as_u64().unwrap() as usize;
                assert!(
                    text.get(place("start")..place("end"))
                        .is_some_and(|t| !t.is_empty())
                );
                assert!(place("start") >= last, "{range} in {text:?}");
                last = place("start");
            }
        }
        for table in parse(&text)["tables"].as_array().unwrap() {
            let columns = table["align"].as_array().unwrap().len();
            for row in table["rows"].as_array().unwrap() {
                assert_eq!(row.as_array().unwrap().len(), columns, "{text:?}");
            }
        }
    }
}

#[test]
fn addresses_of_the_web_are_found_with_and_without_marks() {
    let text = "[潮汐](https://example.com/tide?a=1#b) と <https://example.org>、\
        https://ja.example.com/wiki/海_(自然)_x。次（https://example.net/a）は [[ノート]]。\n\
        `https://code.example` file:///etc/passwd javascript:alert(1)\n\
        [x](javascript:alert) [m](mailto:a@example.com) https://\n\n\
        ```\nhttps://block.example\n```\n";
    let doc = sanukite::markdown::layout_at(text, Some("日記.md"));
    let found: Vec<_> = doc
        .web
        .iter()
        .map(|web| (web.address.as_str(), &text[web.start..web.end]))
        .collect();
    assert_eq!(
        found,
        [
            (
                "https://example.com/tide?a=1#b",
                "[潮汐](https://example.com/tide?a=1#b)"
            ),
            ("https://example.org", "<https://example.org>"),
            (
                "https://ja.example.com/wiki/海_(自然)_x",
                "https://ja.example.com/wiki/海_(自然)_x"
            ),
            ("https://example.net/a", "https://example.net/a"),
            ("mailto:a@example.com", "[m](mailto:a@example.com)"),
        ]
    );
    // Links to notes stay apart from them, and a part of an address is no tag.
    assert_eq!(doc.links.len(), 1);
    assert!(!doc.spans.iter().any(|s| s.kind == "tag"));
}

#[test]
fn a_picture_in_a_cell_goes_by_its_words_or_its_file_and_not_by_its_size() {
    let cell = |text: &str| {
        let doc = parse(&format!("| {text} |\n|--|\n"));
        doc["tables"][0]["rows"][0][0]["text"].clone()
    };
    assert_eq!(cell("a ![[図/海.png\\|60]] b"), "a 海.png b");
    assert_eq!(cell("![60x40](海.png)"), "海.png");
    assert_eq!(cell("![](図/海.png)"), "海.png");
    assert_eq!(cell("![[海.png\\|波]]"), "波");
    assert_eq!(cell("![`波`](海.png) 60"), "波 60");
    assert_eq!(cell("[[海\\|60]]"), "60");
}
