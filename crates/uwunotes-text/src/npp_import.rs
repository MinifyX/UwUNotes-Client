//! Parsers for the Notepad++ settings folder (`%APPDATA%\Notepad++`): theme,
//! macros, session and user defined languages.
//!
//! Everything is pure (XML text in, data out). Reading files, asking the
//! person, and turning the data into app settings is the caller's job, so the
//! Tauri app and the native app share one set of rules. Input is untrusted:
//! malformed XML yields an empty/`None` result, never a panic.
//!
//! Remapped menu keys in `shortcuts.xml` are counted, not taken: the app's own
//! keys are fixed, and the report says so instead of pretending.

use std::collections::{BTreeMap, HashMap};

use roxmltree::{Document, Node};

fn parse_xml(xml: &str) -> Option<Document<'_>> {
    Document::parse(xml).ok()
}

/// Descendant elements (not `node` itself) with this tag name, in document order.
fn named<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.descendants()
        .skip(1)
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// Child elements with this tag name.
fn children_named<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// All descendant text, like the DOM's `textContent`.
fn text_content(node: Node) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

/// An integer attribute the way `Number()` reads it: missing or empty is 0,
/// garbage is `None`.
fn int_attr(node: Node, name: &str) -> Option<i64> {
    let raw = node.attribute(name).unwrap_or("").trim();
    if raw.is_empty() {
        Some(0)
    } else {
        raw.parse().ok()
    }
}

/* ── Theme ─────────────────────────────────────────────── */

/// `FF8000` → `#ff8000`; anything else is not a colour Notepad++ wrote.
fn hex(value: Option<&str>) -> Option<String> {
    let v = value?;
    (v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{}", v.to_ascii_lowercase()))
}

/// Global widget styles: (style name, attribute, theme token).
const GLOBAL_MAP: &[(&str, &str, &str)] = &[
    ("Default Style", "fgColor", "--uwu-ink"),
    ("Default Style", "bgColor", "--uwu-deep"),
    ("Line number margin", "bgColor", "--uwu-deep-gutter"),
    ("Line number margin", "fgColor", "--uwu-code-line-number"),
    (
        "Current line background colour",
        "bgColor",
        "--uwu-code-active-line",
    ),
    ("Selected text colour", "bgColor", "--uwu-code-selection"),
    (
        "Selected text colour",
        "bgColor",
        "--uwu-code-selection-blur",
    ),
    ("Caret colour", "fgColor", "--uwu-code-cursor"),
    (
        "Indent guideline style",
        "fgColor",
        "--uwu-code-indent-guide",
    ),
    ("Edge colour", "fgColor", "--uwu-hairline"),
    ("Smart Highlighting", "bgColor", "--uwu-code-match"),
    ("Find Mark Style", "bgColor", "--uwu-code-match-active"),
    ("Bad brace colour", "fgColor", "--uwu-code-invalid"),
    ("Change History saved", "fgColor", "--uwu-code-added"),
    ("Change History modified", "fgColor", "--uwu-code-modified"),
];

/// Syntax colours: the first (lexer, style) pair that has a colour wins.
const SYNTAX_MAP: &[(&str, &[(&str, &str)])] = &[
    (
        "--uwu-code-keyword",
        &[("cpp", "INSTRUCTION WORD"), ("python", "KEYWORDS")],
    ),
    (
        "--uwu-code-string",
        &[("cpp", "STRING"), ("python", "STRING")],
    ),
    (
        "--uwu-code-number",
        &[("cpp", "NUMBER"), ("python", "NUMBER")],
    ),
    (
        "--uwu-code-comment",
        &[
            ("cpp", "COMMENT LINE"),
            ("cpp", "COMMENT"),
            ("python", "COMMENT LINE"),
        ],
    ),
    ("--uwu-code-function", &[("python", "DEF NAME")]),
    (
        "--uwu-code-type",
        &[("cpp", "TYPE WORD"), ("python", "CLASS NAME")],
    ),
    ("--uwu-code-variable", &[("php", "VARIABLE")]),
    ("--uwu-code-constant", &[("cpp", "PREPROCESSOR")]),
    (
        "--uwu-code-operator",
        &[("cpp", "OPERATOR"), ("python", "OPERATOR")],
    ),
    ("--uwu-code-tag", &[("html", "TAG"), ("xml", "TAG")]),
    (
        "--uwu-code-attribute",
        &[("html", "ATTRIBUTE"), ("xml", "ATTRIBUTE")],
    ),
];

/// A Notepad++ theme as colours per theme token (`#rrggbb`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NppTheme {
    pub name: String,
    pub dark: bool,
    pub values: BTreeMap<&'static str, String>,
}

/// Maps a `stylers.xml` onto theme tokens; `None` if nothing usable is in it.
pub fn parse_stylers(xml: &str, name: &str) -> Option<NppTheme> {
    let doc = parse_xml(xml)?;
    let root = doc.root();
    let mut values = BTreeMap::new();

    // First widget of a name wins, as in Notepad++'s own lookup.
    let mut widgets: HashMap<&str, Node> = HashMap::new();
    for node in named(root, "WidgetStyle") {
        if let Some(key) = node.attribute("name").filter(|k| !k.is_empty()) {
            widgets.entry(key).or_insert(node);
        }
    }
    for &(style, attribute, token) in GLOBAL_MAP {
        let colour = hex(widgets.get(style).and_then(|n| n.attribute(attribute)));
        if let Some(colour) = colour {
            values.entry(token).or_insert(colour);
        }
    }

    // A repeated lexer overrides the earlier one.
    let mut lexers: HashMap<&str, Node> = HashMap::new();
    for node in named(root, "LexerType") {
        lexers.insert(node.attribute("name").unwrap_or(""), node);
    }
    for &(token, candidates) in SYNTAX_MAP {
        let colour = candidates.iter().find_map(|&(lexer, style)| {
            let lexer = lexers.get(lexer)?;
            let node = named(*lexer, "WordsStyle").find(|n| n.attribute("name") == Some(style))?;
            hex(node.attribute("fgColor"))
        });
        if let Some(colour) = colour {
            values.insert(token, colour);
        }
    }

    if values.is_empty() {
        return None;
    }
    let dark = is_dark(values.get("--uwu-deep").map_or("#ffffff", String::as_str));
    Some(NppTheme {
        name: name.to_owned(),
        dark,
        values,
    })
}

/// Perceived luminance of a `#rrggbb` colour below one half.
fn is_dark(colour: &str) -> bool {
    let channel = |at: usize| {
        colour
            .get(at..at + 2)
            .and_then(|s| u8::from_str_radix(s, 16).ok())
            .map_or(0.0, |v| f64::from(v) / 255.0)
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5) < 0.5
}

/// The theme file `config.xml` points at, or `None` for the default `stylers.xml`.
pub fn active_theme_path(config_xml: &str) -> Option<String> {
    let doc = parse_xml(config_xml)?;
    let node =
        named(doc.root(), "GuiConfig").find(|n| n.attribute("name") == Some("stylerTheme"))?;
    let path = node.attribute("path")?.trim();
    (!path.is_empty()).then(|| path.to_owned())
}

/* ── Macros ────────────────────────────────────────────── */

/// Scintilla messages a recorded macro uses, by editor command name (the
/// CodeMirror command names the app's editor registers).
fn scintilla_command(message: i64) -> Option<&'static str> {
    Some(match message {
        2013 => "selectAll",
        2180 => "deleteCharForward",
        2300 => "cursorLineDown",
        2301 => "selectLineDown",
        2302 => "cursorLineUp",
        2303 => "selectLineUp",
        2304 => "cursorCharLeft",
        2305 => "selectCharLeft",
        2306 => "cursorCharRight",
        2307 => "selectCharRight",
        2308 => "cursorGroupLeft",
        2309 => "selectGroupLeft",
        2310 => "cursorGroupRight",
        2311 => "selectGroupRight",
        2312 => "cursorLineStart",
        2313 => "selectLineStart",
        2314 => "cursorLineEnd",
        2315 => "selectLineEnd",
        2316 => "cursorDocStart",
        2317 => "selectDocStart",
        2318 => "cursorDocEnd",
        2319 => "selectDocEnd",
        2320 => "cursorPageUp",
        2321 => "selectPageUp",
        2322 => "cursorPageDown",
        2323 => "selectPageDown",
        2326 => "deleteCharBackward",
        2328 => "indentLess",
        2329 => "insertNewlineAndIndent",
        2331 => "cursorLineBoundaryBackward",
        2332 => "selectLineBoundaryBackward",
        2335 => "deleteGroupBackward",
        2336 => "deleteGroupForward",
        2338 => "deleteLine",
        2395 => "deleteLineBoundaryBackward",
        2396 => "deleteLineBoundaryForward",
        2404 => "copyLineDown",
        2620 => "moveLineUp",
        2621 => "moveLineDown",
        _ => return None,
    })
}

const SCI_REPLACESEL: i64 = 2170;
const SCI_TAB: i64 = 2327;

// Notepad++'s find dialog as it appears in a macro (`FindReplaceDlg_rc.h`).
const FR_INIT: i64 = 1700;
const FR_EXEC: i64 = 1701;
const FR_BOOLEANS: i64 = 1702;
const FR_WHAT: i64 = 1601;
const FR_SEARCH_TYPE: i64 = 1625;
const FR_EXEC_FIND: i64 = 1; // IDOK
const FR_EXEC_NEXT: i64 = 1723;
const FR_EXEC_PREV: i64 = 1721;
const IDF_WHOLEWORD: i64 = 1;
const IDF_MATCHCASE: i64 = 2;
const IDF_DOWN: i64 = 512;

/// One step of an imported macro; carries what the editor's own step format needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroStep {
    /// Type this text (`\t` for a tab).
    Input { text: String },
    /// Run an editor command by name (see [`scintilla_command`]'s names).
    /// The caller must check the name is one its editor registers.
    Editor { name: &'static str },
    Find {
        query: String,
        regex: bool,
        case_sensitive: bool,
        whole_word: bool,
        back: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NppMacro {
    pub name: String,
    pub steps: Vec<MacroStep>,
    /// The chord (`Ctrl+KeyK`, `Ctrl+Shift+Digit5`) if the macro sits on a
    /// Ctrl key. The caller normalises it and drops it when the app already
    /// uses it (a macro then comes over without a key).
    pub shortcut: Option<String>,
}

/// Windows virtual-key code → `KeyboardEvent.code`, for the keys a macro can sit on.
fn key_code(vk: i64) -> Option<String> {
    match vk {
        65..=90 => Some(format!("Key{}", char::from(u8::try_from(vk).ok()?))),
        48..=57 => Some(format!("Digit{}", vk - 48)),
        96..=105 => Some(format!("Numpad{}", vk - 96)),
        112..=123 => Some(format!("F{}", vk - 111)),
        _ => None,
    }
}

fn macro_shortcut(node: Node) -> Option<String> {
    let on = |name: &str| node.attribute(name) == Some("yes");
    let code = key_code(int_attr(node, "Key")?)?;
    if !on("Ctrl") || on("Alt") {
        return None;
    }
    Some(if on("Shift") {
        format!("Ctrl+Shift+{code}")
    } else {
        format!("Ctrl+{code}")
    })
}

struct FindState {
    query: String,
    kind: i64,
    flags: i64,
}

impl FindState {
    fn new() -> Self {
        Self {
            query: String::new(),
            kind: 0,
            flags: IDF_DOWN,
        }
    }
}

/// One macro's steps, or `None` when a step has no counterpart here.
fn macro_steps(node: Node) -> Option<Vec<MacroStep>> {
    let mut steps = Vec::new();
    let mut find = FindState::new();
    for action in named(node, "Action") {
        let kind = int_attr(action, "type");
        let message = int_attr(action, "message").unwrap_or(0);
        let l_param = int_attr(action, "lParam").unwrap_or(0);
        let s_param = action.attribute("sParam").unwrap_or("");

        match kind {
            Some(0 | 1) => {
                if message == SCI_REPLACESEL {
                    if !s_param.is_empty() {
                        steps.push(MacroStep::Input {
                            text: s_param.to_owned(),
                        });
                    }
                } else if message == SCI_TAB {
                    steps.push(MacroStep::Input {
                        text: "\t".to_owned(),
                    });
                } else {
                    steps.push(MacroStep::Editor {
                        name: scintilla_command(message)?,
                    });
                }
            }
            Some(3) => match message {
                FR_INIT => find = FindState::new(),
                FR_WHAT => find.query = s_param.to_owned(),
                FR_SEARCH_TYPE => find.kind = l_param,
                FR_BOOLEANS => find.flags = l_param,
                FR_EXEC => {
                    let is_find = matches!(l_param, FR_EXEC_FIND | FR_EXEC_NEXT | FR_EXEC_PREV);
                    // Extended mode (`\n`, `\t` escapes) and replace/mark/count have no step here.
                    if !is_find || find.kind == 1 || find.query.is_empty() {
                        return None;
                    }
                    steps.push(MacroStep::Find {
                        query: find.query.clone(),
                        regex: find.kind == 2,
                        case_sensitive: find.flags & IDF_MATCHCASE != 0,
                        whole_word: find.flags & IDF_WHOLEWORD != 0,
                        back: l_param == FR_EXEC_PREV
                            || (l_param == FR_EXEC_FIND && find.flags & IDF_DOWN == 0),
                    });
                }
                // Other dialog fields only matter to the exec kinds refused above.
                _ => {}
            },
            // Type 2 is a menu command by Notepad++'s own id.
            _ => return None,
        }
    }
    (!steps.is_empty()).then_some(steps)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NppShortcuts {
    pub macros: Vec<NppMacro>,
    /// Names of macros with a step that has no counterpart here.
    pub skipped_macros: Vec<String>,
    /// Remapped menu and editor keys; counted, not taken.
    pub remapped_keys: usize,
}

pub fn parse_shortcuts(xml: &str) -> NppShortcuts {
    let mut result = NppShortcuts::default();
    let Some(doc) = parse_xml(xml) else {
        return result;
    };
    let root = doc.root();
    for node in named(root, "Macro") {
        let name = node.attribute("name").unwrap_or("").trim().to_owned();
        match macro_steps(node) {
            Some(steps) => {
                result.macros.push(NppMacro {
                    name,
                    steps,
                    shortcut: macro_shortcut(node),
                });
            }
            None => result.skipped_macros.push(name),
        }
    }
    let under = |parent: &str, child: &str| {
        named(root, parent)
            .map(|p| children_named(p, child).count())
            .sum::<usize>()
    };
    result.remapped_keys =
        under("InternalCommands", "Shortcut") + under("ScintillaKeys", "ScintKey");
    result
}

/* ── Session ───────────────────────────────────────────── */

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NppSession {
    /// Files on disk, main view first.
    pub files: Vec<String>,
    /// Backup files of unsaved `new 3` tabs: their text lives there.
    pub backups: Vec<String>,
}

pub fn parse_session(xml: &str) -> NppSession {
    let mut result = NppSession::default();
    let Some(doc) = parse_xml(xml) else {
        return result;
    };
    for view in ["mainView", "subView"] {
        for session in named(doc.root(), "Session") {
            for file in children_named(session, view).flat_map(|v| children_named(v, "File")) {
                let name = file.attribute("filename").unwrap_or("");
                let backup = file.attribute("backupFilePath").unwrap_or("");
                // A real path has a separator; `new 3` does not.
                if name.contains(['/', '\\']) {
                    result.files.push(name.to_owned());
                } else if !backup.is_empty() {
                    result.backups.push(backup.to_owned());
                }
            }
        }
    }
    result
}

/* ── User defined languages ────────────────────────────── */

/// Keyword lists per language; the editor maps group 1..=8 onto its syntax
/// colours (keyword, type, atom, variable, property, attribute, tag, meta) so
/// the groups stay apart. Folding and the UDL's own colours are left out on
/// purpose: the active theme paints the tokens.
const KEYWORD_GROUPS: usize = 8;
const MAX_WORDS: usize = 20_000;
const MAX_NAME_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlDelimiter {
    pub open: String,
    pub close: String,
    pub escape: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlKeywords {
    /// 1-based `Keywords1`…`Keywords8`.
    pub group: u8,
    pub words: Vec<String>,
    /// Words match as prefixes.
    pub prefix: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlSpec {
    /// `udl-…`, stable: it is what a tab's language override stores.
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub case_ignored: bool,
    pub line_comments: Vec<String>,
    /// (open, close)
    pub block_comments: Vec<(String, String)>,
    pub delimiters: Vec<UdlDelimiter>,
    pub operators: Vec<String>,
    /// Non-empty groups only.
    pub keywords: Vec<UdlKeywords>,
}

fn id_for(name: &str) -> String {
    let mut out = String::from("udl-");
    let mut dash = false;
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            '+' => slug.push('p'),
            '#' => slug.push_str("sharp"),
            c if c.is_ascii_alphanumeric() => slug.push(c),
            _ => slug.push('-'),
        }
    }
    // Collapse dash runs, trim at both ends.
    for c in slug.chars() {
        if c == '-' {
            dash = true;
        } else {
            if dash && out.len() > 4 {
                out.push('-');
            }
            dash = false;
            out.push(c);
        }
    }
    out
}

/// UDL marker lists: `00// 00# 01 02 03/* 04*/`, a two-digit slot per entry.
fn slots(text: &str) -> HashMap<u32, Vec<String>> {
    let mut out: HashMap<u32, Vec<String>> = HashMap::new();
    for token in text.split_whitespace() {
        let b = token.as_bytes();
        if b.len() < 2 || !b[0].is_ascii_digit() || !b[1].is_ascii_digit() {
            continue;
        }
        let value = &token[2..];
        // `((EOL))` / `((EOF))` say "until the line ends", which is the default anyway.
        let is_marker = value.len() >= 4 && value.starts_with("((") && value.ends_with("))");
        if value.is_empty() || is_marker {
            continue;
        }
        let slot = u32::from(b[0] - b'0') * 10 + u32::from(b[1] - b'0');
        out.entry(slot).or_default().push(value.to_owned());
    }
    out
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// Every `<UserLang>` in one file; a `userDefineLang.xml` may hold several.
pub fn parse_udl(xml: &str) -> Vec<UdlSpec> {
    let Some(doc) = parse_xml(xml) else {
        return Vec::new();
    };
    let mut specs = Vec::new();
    for lang in named(doc.root(), "UserLang") {
        let name: String = lang
            .attribute("name")
            .unwrap_or("")
            .trim()
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        if name.is_empty() {
            continue;
        }
        let list = |key: &str| {
            named(lang, "Keywords")
                .find(|n| n.attribute("name") == Some(key))
                .map(text_content)
                .unwrap_or_default()
        };
        let prefix = named(lang, "Prefix").next();
        let global = named(lang, "Global").next();

        let comments = slots(&list("Comments"));
        let no_values = Vec::new();
        let close_block = comments.get(&4).unwrap_or(&no_values);
        let block_comments = comments
            .get(&3)
            .unwrap_or(&no_values)
            .iter()
            .enumerate()
            .map(|(i, open)| {
                let close = close_block
                    .get(i)
                    .or(close_block.first())
                    .cloned()
                    .unwrap_or_default();
                (open.clone(), close)
            })
            .collect();

        let marks = slots(&list("Delimiters"));
        let first = |slot: u32| marks.get(&slot).and_then(|v| v.first()).cloned();
        let delimiters = (0..8)
            .filter_map(|i| {
                Some(UdlDelimiter {
                    open: first(i * 3)?,
                    escape: first(i * 3 + 1).unwrap_or_default(),
                    close: first(i * 3 + 2).unwrap_or_default(),
                })
            })
            .collect();

        let keywords = (1..=KEYWORD_GROUPS)
            .filter_map(|n| {
                let mut list = words(&list(&format!("Keywords{n}")));
                list.truncate(MAX_WORDS);
                (!list.is_empty()).then(|| UdlKeywords {
                    group: u8::try_from(n).unwrap_or(u8::MAX),
                    words: list,
                    prefix: prefix.is_some_and(|p| {
                        p.attribute(format!("Keywords{n}").as_str()) == Some("yes")
                    }),
                })
            })
            .collect();

        specs.push(UdlSpec {
            id: id_for(&name),
            name,
            extensions: lang
                .attribute("ext")
                .unwrap_or("")
                .split_whitespace()
                .map(|e| e.strip_prefix('.').unwrap_or(e).to_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            case_ignored: global.is_some_and(|g| g.attribute("caseIgnored") == Some("yes")),
            line_comments: comments.get(&0).cloned().unwrap_or_default(),
            block_comments,
            delimiters,
            operators: words(&list("Operators1")),
            keywords,
        });
    }
    specs
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLERS: &str = r#"<NotepadPlus>
    <LexerStyles>
      <LexerType name="cpp">
        <WordsStyle name="INSTRUCTION WORD" fgColor="DFC47D" bgColor="3F3F3F" />
        <WordsStyle name="STRING" fgColor="CC9393" />
        <WordsStyle name="COMMENT LINE" fgColor="7F9F7F" />
      </LexerType>
      <LexerType name="html"><WordsStyle name="TAG" fgColor="E3CEAB" /></LexerType>
    </LexerStyles>
    <GlobalStyles>
      <WidgetStyle name="Default Style" fgColor="DCDCCC" bgColor="3F3F3F" />
      <WidgetStyle name="Caret colour" fgColor="8FAF9F" />
      <WidgetStyle name="Selected text colour" bgColor="nope" />
    </GlobalStyles>
  </NotepadPlus>"#;

    #[test]
    fn maps_global_and_syntax_colours_onto_theme_tokens() {
        let theme = parse_stylers(STYLERS, "Zenburn").unwrap();
        let expected: BTreeMap<&str, String> = [
            ("--uwu-ink", "#dcdccc"),
            ("--uwu-deep", "#3f3f3f"),
            ("--uwu-code-cursor", "#8faf9f"),
            ("--uwu-code-keyword", "#dfc47d"),
            ("--uwu-code-string", "#cc9393"),
            ("--uwu-code-comment", "#7f9f7f"),
            ("--uwu-code-tag", "#e3ceab"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_owned()))
        .collect();
        assert_eq!(theme.name, "Zenburn");
        assert!(theme.dark);
        assert_eq!(theme.values, expected);
    }

    #[test]
    fn knows_light_from_dark_and_the_active_theme_file() {
        let light = parse_stylers(
            r#"<a><WidgetStyle name="Default Style" fgColor="000000" bgColor="FFFFFF" /></a>"#,
            "x",
        );
        assert!(!light.unwrap().dark);
        assert_eq!(
            active_theme_path(
                r#"<NotepadPlus><GUIConfigs><GuiConfig name="stylerTheme" path="C:\t\Dark.xml" /></GUIConfigs></NotepadPlus>"#
            ),
            Some(r"C:\t\Dark.xml".to_owned())
        );
        assert_eq!(parse_stylers("<a/>", "x"), None);
        assert_eq!(parse_stylers("not xml <", "x"), None);
    }

    const SHORTCUTS: &str = r#"<NotepadPlus>
    <InternalCommands><Shortcut id="41001" Ctrl="yes" Alt="no" Shift="no" Key="78" /></InternalCommands>
    <Macros>
      <Macro name="Semikolon" Ctrl="yes" Alt="no" Shift="yes" Key="75">
        <Action type="0" message="2314" wParam="0" lParam="0" sParam="" />
        <Action type="1" message="2170" wParam="0" lParam="0" sParam=";" />
        <Action type="0" message="2300" wParam="0" lParam="0" sParam="" />
      </Macro>
      <Macro name="Next TODO" Ctrl="yes" Alt="no" Shift="no" Key="83">
        <Action type="3" message="1700" wParam="0" lParam="0" sParam="" />
        <Action type="3" message="1601" wParam="0" lParam="0" sParam="TODO\d+" />
        <Action type="3" message="1625" wParam="0" lParam="2" sParam="" />
        <Action type="3" message="1702" wParam="0" lParam="514" sParam="" />
        <Action type="3" message="1701" wParam="0" lParam="1" sParam="" />
      </Macro>
      <Macro name="Alle ersetzen" Ctrl="no" Alt="no" Shift="no" Key="0">
        <Action type="3" message="1700" wParam="0" lParam="0" sParam="" />
        <Action type="3" message="1601" wParam="0" lParam="0" sParam="a" />
        <Action type="3" message="1701" wParam="0" lParam="1609" sParam="" />
      </Macro>
      <Macro name="Menü" Ctrl="no" Alt="no" Shift="no" Key="0">
        <Action type="2" message="42001" wParam="0" lParam="0" sParam="" />
      </Macro>
    </Macros>
  </NotepadPlus>"#;

    #[test]
    fn turns_recorded_keys_and_searches_into_steps() {
        let result = parse_shortcuts(SHORTCUTS);
        assert_eq!(
            result.macros,
            vec![
                NppMacro {
                    name: "Semikolon".into(),
                    shortcut: Some("Ctrl+Shift+KeyK".into()),
                    steps: vec![
                        MacroStep::Editor {
                            name: "cursorLineEnd"
                        },
                        MacroStep::Input { text: ";".into() },
                        MacroStep::Editor {
                            name: "cursorLineDown"
                        },
                    ],
                },
                NppMacro {
                    name: "Next TODO".into(),
                    // Ctrl+S is saving in the app; the caller drops the taken chord.
                    shortcut: Some("Ctrl+KeyS".into()),
                    steps: vec![MacroStep::Find {
                        query: r"TODO\d+".into(),
                        regex: true,
                        case_sensitive: true,
                        whole_word: false,
                        back: false,
                    }],
                },
            ]
        );
        assert_eq!(result.skipped_macros, ["Alle ersetzen", "Menü"]);
        assert_eq!(result.remapped_keys, 1);
    }

    #[test]
    fn malformed_macros_do_not_panic() {
        assert_eq!(parse_shortcuts("<a"), NppShortcuts::default());
        let odd = r#"<n><Macro name=" x "><Action type="zz" message="99999999999999999999"/></Macro></n>"#;
        assert_eq!(parse_shortcuts(odd).skipped_macros, ["x"]);
    }

    #[test]
    fn splits_files_on_disk_from_unsaved_notes() {
        let session = parse_session(
            r#"<NotepadPlus><Session activeView="0">
      <mainView activeIndex="0">
        <File filename="C:\cfg\sw01.cfg" backupFilePath="" />
        <File filename="new 3" backupFilePath="C:\AppData\Notepad++\backup\new 3@2026-12-01_101010" />
        <File filename="new 4" backupFilePath="" />
      </mainView>
      <subView activeIndex="0"><File filename="/home/a/notes.txt" backupFilePath="" /></subView>
    </Session></NotepadPlus>"#,
        );
        assert_eq!(
            session,
            NppSession {
                files: vec![r"C:\cfg\sw01.cfg".into(), "/home/a/notes.txt".into()],
                backups: vec![r"C:\AppData\Notepad++\backup\new 3@2026-12-01_101010".into()],
            }
        );
    }

    const UDL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<NotepadPlus>
  <UserLang name="Cisco IOS" ext="cfg .IOS" udlVersion="2.0">
    <Settings>
      <Global caseIgnored="yes" />
      <Prefix Keywords1="no" Keywords2="yes" />
    </Settings>
    <KeywordLists>
      <Keywords name="Comments">00! 00remark 01 02((EOF)) 03/* 04*/</Keywords>
      <Keywords name="Operators1">. /</Keywords>
      <Keywords name="Keywords1">hostname interface no</Keywords>
      <Keywords name="Keywords2">GigabitEthernet Vlan</Keywords>
      <Keywords name="Delimiters">00" 01\ 02" 03 04 05</Keywords>
    </KeywordLists>
  </UserLang>
</NotepadPlus>"#;

    #[test]
    fn reads_the_udl_marker_lists() {
        let specs = parse_udl(UDL);
        let spec = &specs[0];
        assert_eq!(spec.id, "udl-cisco-ios");
        assert_eq!(spec.extensions, ["cfg", "ios"]);
        assert!(spec.case_ignored);
        assert_eq!(spec.line_comments, ["!", "remark"]);
        assert_eq!(spec.block_comments, [("/*".to_owned(), "*/".to_owned())]);
        assert_eq!(
            spec.delimiters,
            [UdlDelimiter {
                open: "\"".into(),
                escape: "\\".into(),
                close: "\"".into()
            }]
        );
        assert_eq!(spec.operators, [".", "/"]);
        let groups: Vec<_> = spec.keywords.iter().map(|g| (g.group, g.prefix)).collect();
        assert_eq!(groups, [(1, false), (2, true)]);
    }

    #[test]
    fn ignores_files_that_are_not_xml() {
        assert!(parse_udl("not xml <").is_empty());
    }

    #[test]
    fn udl_ids_are_slugs() {
        assert_eq!(id_for("C++ / C#  Mix!"), "udl-cpp-csharp-mix");
    }
}
