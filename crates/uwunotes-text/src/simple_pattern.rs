//! Search patterns without regular expressions ("Einfach").
//!
//! The user writes `GigabitEthernet{Zahl}/{Zahl}` and replaces with
//! `Gi{1}/{2}`. A `{Name}` is a building block ("Baustein"); every block that
//! stands for text gets a number, in order, and `{1}`, `{2}` … put that text
//! back in the replacement. The find bar draws the blocks as chips, but the
//! stored form is this plain string, so history, templates, macros and the
//! Mehrfach-Ersetzen list keep working with text.
//!
//! Under the hood a pattern becomes a regular expression for the `regex`
//! crate, the same engine find in files uses. That rules out look-around and
//! backreferences, which the crate does not have.
//!
//! Lenient on purpose: `{` followed by anything that is not a block name is
//! just a brace, because people search JSON all day and must never have to
//! escape it.
//!
//! All offsets are byte offsets into the `&str` (the TypeScript original
//! counted UTF-16 units).
//!
//! The labels, hints and sentences stay German: they are data the UI
//! translates, exactly as in the TypeScript.

use std::ops::Range;
use std::sync::LazyLock;

use regex::{Captures, Regex, RegexBuilder};

/// The blocks, in the order of [`BLOCKS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockId {
    Zahl,
    Wort,
    Irgendwas,
    Leerzeichen,
    Ip,
    Mac,
    Datum,
    EMail,
    EinsVon,
    Zeilenanfang,
    Zeilenende,
    Zeilenumbruch,
    LeereZeile,
}

#[derive(Debug)]
pub struct BlockSpec {
    pub id: BlockId,
    /// What the text form says: `{Zahl}`.
    pub name: &'static str,
    /// The chip's name.
    pub label: &'static str,
    /// Shown in the menu under the name.
    pub hint: &'static str,
    /// How it reads in the plain-language sentence ("eine Zahl").
    pub phrase: &'static str,
    /// Other names the parser accepts (lower case), English ones included.
    pub aliases: &'static [&'static str],
    /// Matches text the replacement can reuse, so it gets a number.
    pub captures: bool,
    /// Spans lines; find in files searches line by line and cannot do these.
    pub multiline: bool,
}

#[allow(clippy::too_many_arguments)]
const fn spec(
    id: BlockId,
    name: &'static str,
    label: &'static str,
    hint: &'static str,
    phrase: &'static str,
    aliases: &'static [&'static str],
    captures: bool,
    multiline: bool,
) -> BlockSpec {
    BlockSpec {
        id,
        name,
        label,
        hint,
        phrase,
        aliases,
        captures,
        multiline,
    }
}

/// Indexed by `BlockId as usize`.
pub const BLOCKS: [BlockSpec; 13] = [
    spec(
        BlockId::Zahl,
        "Zahl",
        "Zahl",
        "Eine oder mehrere Ziffern, z. B. 42",
        "eine Zahl",
        &["number", "zahlen", "ziffer"],
        true,
        false,
    ),
    spec(
        BlockId::Wort,
        "Wort",
        "Wort",
        "Buchstaben, Ziffern, - und _",
        "ein Wort",
        &["word"],
        true,
        false,
    ),
    spec(
        BlockId::Irgendwas,
        "Irgendwas",
        "Irgendwas",
        "Beliebiger Text innerhalb der Zeile",
        "irgendwas",
        &["anything", "text", "beliebig"],
        true,
        false,
    ),
    spec(
        BlockId::Leerzeichen,
        "Leerzeichen",
        "Leerzeichen",
        "Ein oder mehrere Leerzeichen oder Tabs",
        "Leerzeichen",
        &["space", "spaces", "leer"],
        true,
        false,
    ),
    spec(
        BlockId::Ip,
        "IP",
        "IP-Adresse",
        "IPv4-Adresse, z. B. 192.0.2.10",
        "eine IP-Adresse",
        &["ip-adresse", "ipv4"],
        true,
        false,
    ),
    spec(
        BlockId::Mac,
        "MAC",
        "MAC-Adresse",
        "MAC-Adresse, auch Cisco-Schreibweise 0011.2233.4455",
        "eine MAC-Adresse",
        &["mac-adresse"],
        true,
        false,
    ),
    spec(
        BlockId::Datum,
        "Datum",
        "Datum",
        "2026-12-12 oder 12.12.2026",
        "ein Datum",
        &["date"],
        true,
        false,
    ),
    spec(
        BlockId::EMail,
        "E-Mail",
        "E-Mail",
        "E-Mail-Adresse",
        "eine E-Mail-Adresse",
        &["email", "mail"],
        true,
        false,
    ),
    spec(
        BlockId::EinsVon,
        "Eins von",
        "Eins von",
        "Genau eins aus einer Liste, z. B. INFO, WARN, ERROR",
        "eins von",
        &["one of", "einsvon", "oder"],
        true,
        false,
    ),
    spec(
        BlockId::Zeilenanfang,
        "Zeilenanfang",
        "Zeilenanfang",
        "Nur am Anfang einer Zeile",
        "am Zeilenanfang",
        &["line start", "anfang"],
        false,
        false,
    ),
    spec(
        BlockId::Zeilenende,
        "Zeilenende",
        "Zeilenende",
        "Nur am Ende einer Zeile",
        "am Zeilenende",
        &["line end", "ende"],
        false,
        false,
    ),
    spec(
        BlockId::Zeilenumbruch,
        "Zeilenumbruch",
        "Neue Zeile",
        "Sucht über das Zeilenende hinweg in die nächste Zeile",
        "ein Zeilenumbruch",
        &["line break", "umbruch", "newline"],
        false,
        true,
    ),
    spec(
        BlockId::LeereZeile,
        "Leere Zeile",
        "Leere Zeile",
        "Eine Zeile ohne Inhalt, samt Umbruch",
        "eine leere Zeile",
        &["empty line", "leerzeile"],
        false,
        true,
    ),
];

pub fn block_spec(id: BlockId) -> &'static BlockSpec {
    &BLOCKS[id as usize]
}

fn block_by_name(name: &str) -> Option<&'static BlockSpec> {
    let name = name.trim().to_lowercase();
    BLOCKS
        .iter()
        .find(|spec| spec.name.to_lowercase() == name || spec.aliases.contains(&name.as_str()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPiece {
    pub block: BlockId,
    /// `{Zahl?}`: may be missing.
    pub optional: bool,
    /// After the colon: digit count for Zahl (`3`, `2-4`), choices for Eins von (`a|b`).
    pub arg: String,
    /// 1-based number for `{1}` in the replacement; 0 for blocks that match no text.
    pub group: usize,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text { text: String, span: Range<usize> },
    Block(BlockPiece),
}

static BLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([^{}:?]+?)(\?)?(?::([^{}]*))?\}").unwrap());

/// Appends `text[span]` to the last piece if that is text too, so literal runs stay whole.
fn push_text<P>(
    pieces: &mut Vec<P>,
    text: &str,
    span: Range<usize>,
    merge: impl Fn(&mut P) -> Option<(&mut String, &mut Range<usize>)>,
    make: impl Fn(String, Range<usize>) -> P,
) {
    if span.is_empty() {
        return;
    }
    if let Some((last, last_span)) = pieces.last_mut().and_then(merge) {
        last.push_str(&text[span.clone()]);
        last_span.end = span.end;
    } else {
        pieces.push(make(text[span.clone()].to_owned(), span));
    }
}

fn push_piece_text(pieces: &mut Vec<Piece>, text: &str, span: Range<usize>) {
    push_text(
        pieces,
        text,
        span,
        |piece| match piece {
            Piece::Text { text, span } => Some((text, span)),
            Piece::Block(_) => None,
        },
        |text, span| Piece::Text { text, span },
    );
}

/// The pattern split into literal text and blocks, with their offsets.
pub fn parse_simple(text: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut at = 0;
    let mut group = 0;
    for found in BLOCK_RE.captures_iter(text) {
        let Some(spec) = block_by_name(&found[1]) else {
            continue;
        };
        let whole = found.get(0).unwrap();
        push_piece_text(&mut pieces, text, at..whole.start());
        if spec.captures {
            group += 1;
        }
        pieces.push(Piece::Block(BlockPiece {
            block: spec.id,
            optional: found.get(2).is_some(),
            arg: found
                .get(3)
                .map_or("", |arg| arg.as_str())
                .trim()
                .to_owned(),
            group: if spec.captures { group } else { 0 },
            span: whole.range(),
        }));
        at = whole.end();
    }
    push_piece_text(&mut pieces, text, at..text.len());
    pieces
}

/// Writes a block back in its canonical form.
pub fn block_text(block: BlockId, optional: bool, arg: &str) -> String {
    let optional = if optional { "?" } else { "" };
    let arg = if arg.is_empty() {
        String::new()
    } else {
        format!(":{arg}")
    };
    format!("{{{}{optional}{arg}}}", block_spec(block).name)
}

pub fn has_blocks(text: &str) -> bool {
    parse_simple(text)
        .iter()
        .any(|piece| matches!(piece, Piece::Block(_)))
}

/// The numbered blocks, in order: what `{1}`, `{2}` … refer to.
pub fn capturing_blocks(text: &str) -> Vec<BlockPiece> {
    parse_simple(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Block(block) if block.group > 0 => Some(block),
            _ => None,
        })
        .collect()
}

/// `3` → exactly three digits, `2-4` → two to four, anything else → any number.
/// `[0-9]`, not `\d`: the crate's `\d` is Unicode, JavaScript's is ASCII.
fn digits(arg: &str) -> String {
    let count = |part: &str| {
        let part = part.trim();
        (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
    };
    match arg.split_once('-') {
        None if count(arg) => format!("[0-9]{{{arg}}}"),
        Some((low, high)) if count(low) && count(high) => {
            let (low, high): (u32, u32) =
                (low.trim().parse().unwrap(), high.trim().parse().unwrap());
            format!("[0-9]{{{},{}}}", low.min(high), low.max(high))
        }
        _ => "[0-9]+".to_owned(),
    }
}

pub fn choices(arg: &str) -> Vec<&str> {
    arg.split('|')
        .map(str::trim)
        .filter(|choice| !choice.is_empty())
        .collect()
}

const MAC_SOURCE: &str =
    "(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}|[0-9A-Fa-f]{4}\\.[0-9A-Fa-f]{4}\\.[0-9A-Fa-f]{4}";
const IP_SOURCE: &str = "[0-9]{1,3}(?:\\.[0-9]{1,3}){3}";
const DATE_SOURCE: &str =
    "[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}|[0-9]{1,2}\\.[0-9]{1,2}\\.(?:[0-9]{4}|[0-9]{2})";
const MAIL_SOURCE: &str = "[\\p{L}\\p{N}._%+-]+@[\\p{L}\\p{N}-]+(?:\\.[\\p{L}\\p{N}-]+)+";

fn block_source(piece: &BlockPiece, last: bool) -> Result<String, String> {
    Ok(match piece.block {
        BlockId::Zahl => digits(&piece.arg),
        BlockId::Wort => r"[\p{L}\p{N}_-]+".to_owned(),
        // Lazy, so `{Irgendwas}: ` stops at the first colon; greedy at the very
        // end, where lazy would always match nothing.
        BlockId::Irgendwas => if last { ".*" } else { ".*?" }.to_owned(),
        BlockId::Leerzeichen => r"[ \t]+".to_owned(),
        BlockId::Ip => IP_SOURCE.to_owned(),
        BlockId::Mac => MAC_SOURCE.to_owned(),
        BlockId::Datum => DATE_SOURCE.to_owned(),
        BlockId::EMail => MAIL_SOURCE.to_owned(),
        BlockId::EinsVon => {
            let mut list = choices(&piece.arg);
            if list.is_empty() {
                return Err(
                    "Bei „Eins von“ fehlen die Möglichkeiten, z. B. {Eins von:INFO|WARN}."
                        .to_owned(),
                );
            }
            // Longest first, so `WARNING` is not cut down to `WARN`.
            list.sort_by_key(|choice| std::cmp::Reverse(choice.chars().count()));
            list.into_iter()
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join("|")
        }
        BlockId::Zeilenanfang => "^".to_owned(),
        BlockId::Zeilenende => "$".to_owned(),
        BlockId::Zeilenumbruch => r"\r?\n".to_owned(),
        BlockId::LeereZeile => r"^[ \t]*\r?\n".to_owned(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// Regular-expression source; build it with [`build_regex`].
    pub source: String,
    /// Number of `{1}`… groups, which is also the number of regex groups.
    pub groups: usize,
    /// Uses a block that spans lines; find in files cannot do those.
    pub multiline: bool,
}

/// The pattern as a regular expression, or `Ok(None)` when it has no blocks and
/// is meant literally. `Err` holds a sentence for the user.
pub fn compile_simple(text: &str) -> Result<Option<Compiled>, String> {
    let pieces = parse_simple(text);
    if !pieces.iter().any(|piece| matches!(piece, Piece::Block(_))) {
        return Ok(None);
    }
    let mut compiled = Compiled {
        source: String::new(),
        groups: 0,
        multiline: false,
    };
    for (index, piece) in pieces.iter().enumerate() {
        let piece = match piece {
            Piece::Text { text, .. } => {
                compiled.source += &regex::escape(text);
                continue;
            }
            Piece::Block(block) => block,
        };
        let last = pieces[index + 1..]
            .iter()
            .all(|later| matches!(later, Piece::Block(b) if b.block == BlockId::Zeilenende));
        let inner = block_source(piece, last)?;
        let spec = block_spec(piece.block);
        compiled.multiline |= spec.multiline;
        let optional = if piece.optional { "?" } else { "" };
        if spec.captures {
            compiled.groups += 1;
            compiled.source += &format!("({inner}){optional}");
        } else if piece.optional {
            compiled.source += &format!("(?:{inner})?");
        } else {
            compiled.source += &inner;
        }
    }
    Ok(Some(compiled))
}

/// The engine settings every search uses: `^`/`$` at line ends, like
/// CodeMirror's search, and case folding unless asked otherwise.
pub fn build_regex(source: &str, case_sensitive: bool) -> Result<Regex, regex::Error> {
    RegexBuilder::new(source)
        .multi_line(true)
        .case_insensitive(!case_sensitive)
        .build()
}

/* ── The replacement ───────────────────────────────────── */

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplacePiece {
    Text {
        text: String,
        span: Range<usize>,
    },
    /// `{1}`, `{1+10}`, `{2-1}`; group 0 is the whole match.
    Ref {
        group: usize,
        add: i64,
        span: Range<usize>,
    },
    /// `{Nr}` counts the replacements, from 1 or from `{Nr:start}`.
    Counter {
        start: i64,
        span: Range<usize>,
    },
}

static REPLACE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\{\s*(?:([0-9]{1,2})\s*(?:([+-])\s*([0-9]{1,9}))?|(Nr|Nummer|No)\s*(?::\s*(-?[0-9]{1,9}))?|(Zeilenumbruch|Umbruch|line break|Tab))\s*\}").unwrap()
});

fn push_replace_text(pieces: &mut Vec<ReplacePiece>, text: &str, span: Range<usize>) {
    push_text(
        pieces,
        text,
        span,
        |piece| match piece {
            ReplacePiece::Text { text, span } => Some((text, span)),
            _ => None,
        },
        |text, span| ReplacePiece::Text { text, span },
    );
}

/// The replacement split into text and references. A reference to a group the
/// pattern does not have stays text, so `{3}` in a JSON template survives a
/// search that has two blocks.
pub fn parse_replacement(text: &str, groups: usize) -> Vec<ReplacePiece> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for found in REPLACE_RE.captures_iter(text) {
        let span = found.get(0).unwrap().range();
        let piece = if let Some(name) = found.get(6) {
            // Text, but typed as a block: the replace field is one line.
            let text = if name.as_str().eq_ignore_ascii_case("tab") {
                "\t"
            } else {
                "\n"
            };
            ReplacePiece::Text {
                text: text.to_owned(),
                span: span.clone(),
            }
        } else if found.get(4).is_some() {
            let start = found
                .get(5)
                .map_or(1, |start| start.as_str().parse().unwrap());
            ReplacePiece::Counter {
                start,
                span: span.clone(),
            }
        } else {
            let group: usize = found[1].parse().unwrap();
            if group > groups {
                continue;
            }
            let add = match found.get(2) {
                Some(sign) => {
                    let amount: i64 = found[3].parse().unwrap();
                    if sign.as_str() == "-" {
                        -amount
                    } else {
                        amount
                    }
                }
                None => 0,
            };
            ReplacePiece::Ref {
                group,
                add,
                span: span.clone(),
            }
        };
        push_replace_text(&mut pieces, text, at..span.start);
        pieces.push(piece);
        at = span.end;
    }
    push_replace_text(&mut pieces, text, at..text.len());
    pieces
}

pub fn replacement_has_refs(text: &str, groups: usize) -> bool {
    parse_replacement(text, groups)
        .iter()
        .any(|piece| !matches!(piece, ReplacePiece::Text { .. }))
}

/// `007` + 1 is `008`: a number keeps the width it had.
fn add_to(value: &str, add: i64) -> String {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return value.to_owned();
    }
    // shortcut: i128 holds 38 digits; longer numbers stay as typed (JS used BigInt).
    let Some(sum) = value
        .parse::<i128>()
        .ok()
        .and_then(|n| n.checked_add(add.into()))
    else {
        return value.to_owned();
    };
    let width = if value.starts_with('0') {
        digits.len()
    } else {
        0
    };
    let body = format!("{:0width$}", sum.unsigned_abs());
    if sum < 0 {
        format!("-{body}")
    } else {
        body
    }
}

/// `fehler` → `warnung` turns `Fehler` into `Warnung` and `FEHLER` into
/// `WARNUNG`. Anything mixed is left alone, since there is no telling what it
/// meant.
pub fn match_case(original: &str, replacement: &str) -> String {
    let letters: String = original.chars().filter(|c| c.is_alphabetic()).collect();
    let Some(first) = letters.chars().next() else {
        return replacement.to_owned();
    };
    if letters == letters.to_uppercase() && letters != letters.to_lowercase() {
        return replacement.to_uppercase();
    }
    let rest = &letters[first.len_utf8()..];
    if first.to_lowercase().ne(std::iter::once(first)) && rest == rest.to_lowercase() {
        let mut chars = replacement.chars();
        return match chars.next() {
            Some(head) => head.to_uppercase().chain(chars).collect(),
            None => String::new(),
        };
    }
    if letters == letters.to_lowercase() {
        return replacement.to_lowercase();
    }
    replacement.to_owned()
}

/// What one match turns into.
///
/// `groups` is the regex match (index 0 the whole, `None` for a group that did
/// not take part), or just `[Some(text)]` for a plain search; `index` is the
/// 0-based number of this replacement, for `{Nr}`.
pub fn expand_replacement(
    pieces: &[ReplacePiece],
    groups: &[Option<&str>],
    index: usize,
    preserve_case: bool,
) -> String {
    let whole = groups.first().copied().flatten().unwrap_or("");
    let mut out = String::new();
    for piece in pieces {
        match piece {
            ReplacePiece::Text { text, .. } if preserve_case => out += &match_case(whole, text),
            ReplacePiece::Text { text, .. } => out += text,
            ReplacePiece::Counter { start, .. } => out += &(start + index as i64).to_string(),
            ReplacePiece::Ref { group, add, .. } => {
                let value = groups.get(*group).copied().flatten().unwrap_or("");
                out += &if *add != 0 {
                    add_to(value, *add)
                } else {
                    value.to_owned()
                };
            }
        }
    }
    out
}

/// The same replacement in `${1}` syntax for find in files, which the `regex`
/// crate expands. `None` when it counts or calculates — that only works in
/// open documents.
pub fn dollar_template(pieces: &[ReplacePiece]) -> Option<String> {
    let mut out = String::new();
    for piece in pieces {
        match piece {
            ReplacePiece::Text { text, .. } => out += &text.replace('$', "$$"),
            ReplacePiece::Ref { group, add: 0, .. } => out += &format!("${{{group}}}"),
            _ => return None,
        }
    }
    Some(out)
}

/// `$&`, `$1`…`$9` and `$$` in a regex replace field, the way every editor
/// means them. A group that did not take part becomes nothing, and a `$7` with
/// no seventh group stays as it was typed rather than vanishing — a
/// replacement that silently eats characters is worse than one that looks odd.
pub fn expand_dollars(template: &str, groups: &[Option<&str>]) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(&next) = chars.peek().filter(|_| c == '$') else {
            out.push(c);
            continue;
        };
        match next {
            '$' => out.push('$'),
            '&' => out += groups.first().copied().flatten().unwrap_or(""),
            '1'..='9' if (next as usize - '0' as usize) < groups.len() => {
                out += groups[next as usize - '0' as usize].unwrap_or("");
            }
            _ => {
                out.push('$');
                continue;
            }
        }
        chars.next();
    }
    out
}

/* ── Searching ─────────────────────────────────────────── */

/// A find field turned into something that matches: the one place an Einfach
/// pattern, a plain text or a regular expression becomes a search.
#[derive(Debug, Clone)]
pub struct Search {
    regex: Regex,
    /// `Some(groups)` for an Einfach search, whose replacement speaks `{1}`;
    /// `None` for a regular expression, whose replacement speaks `$1`.
    simple_groups: Option<usize>,
    whole_word: bool,
}

/// `Ok(None)` for an empty query. Without `regex` the query is Einfach: blocks
/// become a regular expression, plain text stays plain — looking for `\n`
/// finds a backslash and an n. `Err` holds a sentence for the user; regexes
/// with look-around or backreferences end up there, since the crate has none.
///
/// No "too slow" probe as in the TypeScript: the crate runs in linear time.
pub fn compile_search(
    query: &str,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
) -> Result<Option<Search>, String> {
    if query.is_empty() {
        return Ok(None);
    }
    let (source, simple_groups) = if regex {
        (query.to_owned(), None)
    } else {
        match compile_simple(query)? {
            Some(compiled) => (compiled.source, Some(compiled.groups)),
            None => (regex::escape(query), Some(0)),
        }
    };
    let regex = build_regex(&source, case_sensitive)
        .map_err(|problem| format!("Kein gültiger regulärer Ausdruck: {problem}"))?;
    Ok(Some(Search {
        regex,
        simple_groups,
        whole_word,
    }))
}

impl Search {
    /// Every match that starts at or after `from` and ends by `to`, the text
    /// outside still counting for `^`, `$` and whole words. Empty matches
    /// count (`{Zeilenanfang}` → `{Nr}. ` numbers lines). `word_chars` are the
    /// language's extra word characters on top of letters, digits and `_`.
    pub fn captures<'t>(
        &self,
        text: &'t str,
        from: usize,
        to: usize,
        word_chars: &str,
    ) -> Vec<Captures<'t>> {
        let is_word = |c: Option<char>| {
            c.is_some_and(|c| c.is_alphanumeric() || c == '_' || word_chars.contains(c))
        };
        let before = |at: usize| is_word(text[..at].chars().next_back());
        let after = |at: usize| is_word(text[at..].chars().next());
        let next_char = |at: usize| at + text[at..].chars().next().map_or(1, char::len_utf8);
        let mut hits = Vec::new();
        let mut at = from;
        while at <= to {
            let Some(caps) = self.regex.captures_at(text, at) else {
                break;
            };
            let whole = caps.get(0).unwrap();
            if whole.end() > to {
                break;
            }
            let (start, end) = (whole.start(), whole.end());
            // CodeMirror's rule: no word character on both sides of either edge.
            if self.whole_word
                && start != end
                && ((before(start) && after(start)) || (before(end) && after(end)))
            {
                at = next_char(start);
                continue;
            }
            at = if start == end { next_char(end) } else { end };
            hits.push(caps);
        }
        hits
    }

    /// What one match turns into; `index` is the 0-based number of this
    /// replacement, for `{Nr}`.
    pub fn expand(
        &self,
        template: &str,
        caps: &Captures,
        index: usize,
        preserve_case: bool,
    ) -> String {
        let groups: Vec<Option<&str>> =
            caps.iter().map(|group| group.map(|g| g.as_str())).collect();
        match self.simple_groups {
            Some(count) => expand_replacement(
                &parse_replacement(template, count),
                &groups,
                index,
                preserve_case,
            ),
            None if preserve_case => match_case(&caps[0], &expand_dollars(template, &groups)),
            None => expand_dollars(template, &groups),
        }
    }
}

/* ── Explaining a pattern ──────────────────────────────── */

/// „Findet „Gi“, dann eine Zahl (1), dann „/“ …“ — read aloud, as it were.
pub fn describe_simple(text: &str) -> String {
    let parts: Vec<String> = parse_simple(text)
        .iter()
        .map(|piece| {
            let piece = match piece {
                Piece::Text { text, .. } => return format!("„{text}“"),
                Piece::Block(block) => block,
            };
            let mut phrase = block_spec(piece.block).phrase.to_owned();
            if piece.block == BlockId::Zahl && !piece.arg.is_empty() {
                phrase = format!("eine Zahl mit {} Stellen", piece.arg);
            }
            if piece.block == BlockId::EinsVon {
                let list = choices(&piece.arg).join(", ");
                phrase = format!("eins von {}", if list.is_empty() { "…" } else { &list });
            }
            if piece.optional {
                phrase = format!("{phrase} (darf fehlen)");
            }
            if piece.group > 0 {
                format!("{phrase} ({})", piece.group)
            } else {
                phrase
            }
        })
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("Findet {}.", parts.join(", dann "))
}

/* ── From an example ───────────────────────────────────── */

static EXAMPLE_BLOCKS: LazyLock<[(BlockId, Regex); 5]> = LazyLock::new(|| {
    [
        (BlockId::EMail, Regex::new(MAIL_SOURCE).unwrap()),
        (BlockId::Mac, Regex::new(MAC_SOURCE).unwrap()),
        (BlockId::Ip, Regex::new(IP_SOURCE).unwrap()),
        (BlockId::Datum, Regex::new(DATE_SOURCE).unwrap()),
        (BlockId::Zahl, Regex::new("[0-9]+").unwrap()),
    ]
});

/// A marked piece of text as a pattern: `ip address 192.0.2.10` becomes
/// `ip address {IP}`. Addresses, dates and numbers turn into blocks, the rest
/// stays as typed, so the pattern finds the marked line and all its siblings.
pub fn pattern_from_example(example: &str) -> String {
    let mut out = String::new();
    let mut rest = example;
    loop {
        // Leftmost wins; on a tie the earlier, more specific block.
        let best = EXAMPLE_BLOCKS
            .iter()
            .filter_map(|(block, re)| {
                re.find(rest)
                    .map(|found| (found.start(), *block, found.end()))
            })
            .min_by_key(|&(start, ..)| start);
        let Some((start, block, end)) = best else {
            break;
        };
        out += &rest[..start];
        out += &block_text(block, false, "");
        rest = &rest[end..];
    }
    out += rest;
    out.replace('\n', "{Zeilenumbruch}")
}

/// `{1}`, `{2}` … for every numbered block: the replacement that changes nothing.
pub fn identity_replacement(pattern: &str) -> String {
    parse_simple(pattern)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text { text, .. } => text,
            Piece::Block(block) if block.group > 0 => format!("{{{}}}", block.group),
            Piece::Block(_) => String::new(),
        })
        .collect()
}

/* ── From a regular expression ─────────────────────────── */

type TokenFn = fn(&Captures) -> String;

static REGEX_TOKENS: LazyLock<Vec<(Regex, TokenFn)>> = LazyLock::new(|| {
    let token = |source: &str, make: TokenFn| (Regex::new(source).unwrap(), make);
    vec![
        token(r"^\\d\{([0-9]+)(?:,([0-9]+))?\}", |found| {
            let arg = match found.get(2) {
                Some(high) => format!("{}-{}", &found[1], high.as_str()),
                None => found[1].to_owned(),
            };
            block_text(BlockId::Zahl, false, &arg)
        }),
        token(r"^(?:\\d\+|\[0-9\]\+)", |_| "{Zahl}".to_owned()),
        token(
            r"^(?:\\w\+|\[a-zA-Z0-9_\]\+|\[A-Za-z0-9_\]\+|\[\\w-\]\+)",
            |_| "{Wort}".to_owned(),
        ),
        token(r"^\.[*+]\??", |_| "{Irgendwas}".to_owned()),
        token(r"^(?:\\s\+|\[ \\t\]\+| \+)", |_| "{Leerzeichen}".to_owned()),
        token(r"^(?:\\r\?\\n|\\n)", |_| "{Zeilenumbruch}".to_owned()),
        token(r"^\^", |_| "{Zeilenanfang}".to_owned()),
        token(r"^\$", |_| "{Zeilenende}".to_owned()),
    ]
});

fn is_text_block(block: &str) -> bool {
    ["{Zahl", "{Wort", "{Irgendwas", "{Leerzeichen"]
        .iter()
        .any(|name| block.starts_with(name))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexAsSimple {
    pub pattern: String,
    /// `groups[i]` is the block number that regex group `i + 1` became.
    pub groups: Vec<usize>,
}

/// A regular expression from the internet, as blocks — as far as it goes.
///
/// Covers the common pieces (`\d+`, `\w+`, `.*`, `\s+`, `^`, `$`, groups around
/// them, escaped characters and alternations of plain words). Returns `None`
/// for anything else instead of guessing: a wrong translation is worse than
/// keeping the regex tab. A `$2` in the replacement follows along through
/// [`regex_replacement_to_simple`].
pub fn regex_to_simple(source: &str) -> Option<RegexAsSimple> {
    let mut out = String::new();
    let mut rest = source;
    let mut blocks = 0;
    let mut groups = Vec::new();
    while !rest.is_empty() {
        if rest.starts_with('(') && !rest.starts_with("(?") {
            let close = matching_paren(rest)?;
            let optional = rest.as_bytes().get(close + 1) == Some(&b'?');
            let mut block = group_block(&rest[1..close])?;
            if optional {
                let name_end = block.find([':', '}']).unwrap();
                block.insert(name_end, '?');
            }
            out += &block;
            blocks += 1;
            groups.push(blocks);
            rest = &rest[close + 1 + usize::from(optional)..];
            continue;
        }
        if let Some((text, length)) = REGEX_TOKENS.iter().find_map(|(re, make)| {
            re.captures(rest)
                .map(|found| (make(&found), found[0].len()))
        }) {
            if is_text_block(&text) {
                blocks += 1;
            }
            out += &text;
            rest = &rest[length..];
            continue;
        }
        let mut chars = rest.chars();
        let first = chars.next().unwrap();
        if first == '\\' {
            if let Some(escaped) = chars.next().filter(|c| !c.is_ascii_alphanumeric()) {
                out.push(escaped);
                rest = &rest[1 + escaped.len_utf8()..];
                continue;
            }
        }
        if ".*+?()[]{}|\\".contains(first) {
            return None;
        }
        out.push(first);
        rest = &rest[first.len_utf8()..];
    }
    Some(RegexAsSimple {
        pattern: out,
        groups,
    })
}

static DOLLAR_REF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$(\$|&|\{([0-9]+)\}|[0-9])").unwrap());

/// `$1`, `${2}` and `$&` as `{1}`, `{2}` and `{0}`, following
/// [`regex_to_simple`]'s numbering.
pub fn regex_replacement_to_simple(replacement: &str, groups: &[usize]) -> String {
    DOLLAR_REF_RE
        .replace_all(replacement, |found: &Captures| {
            let token = &found[1];
            if token == "$" {
                return "$".to_owned();
            }
            if token == "&" {
                return "{0}".to_owned();
            }
            let number: usize = found
                .get(2)
                .map_or(token, |braced| braced.as_str())
                .parse()
                .unwrap_or(0);
            match number.checked_sub(1).and_then(|index| groups.get(index)) {
                Some(block) => format!("{{{block}}}"),
                None => found[0].to_owned(),
            }
        })
        .into_owned()
}

fn matching_paren(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn group_block(inner: &str) -> Option<String> {
    for (re, make) in REGEX_TOKENS.iter() {
        if let Some(found) = re
            .captures(inner)
            .filter(|found| found[0].len() == inner.len())
        {
            let block = make(&found);
            return is_text_block(&block).then_some(block);
        }
    }
    let plain = |word: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_alphanumeric() || " _-".contains(c))
    };
    let words: Vec<&str> = inner.split('|').collect();
    (words.len() > 1 && words.iter().all(|word| plain(word)))
        .then(|| block_text(BlockId::EinsVon, false, inner))
}

/* ── Near misses ───────────────────────────────────────── */

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearMiss {
    /// 1-based.
    pub line: usize,
    pub text: String,
    pub reason: &'static str,
}

static SPACES_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("[ \t]+").unwrap());
static NUMBERS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("[0-9]+").unwrap());

/// When nothing matches: lines that would, with one thing loosened, and what
/// that thing is. Tried in order of how often it is the culprit.
pub fn near_misses(
    pattern: &str,
    lines: &[&str],
    case_sensitive: bool,
    limit: usize,
) -> Vec<NearMiss> {
    let tries = [
        (
            "Groß- und Kleinschreibung ist anders",
            pattern.to_owned(),
            false,
        ),
        (
            "Leerzeichen sind anders (Anzahl oder Tab)",
            SPACES_RE.replace_all(pattern, "{Leerzeichen}").into_owned(),
            case_sensitive,
        ),
        (
            "Zahlen sind anders",
            NUMBERS_RE.replace_all(pattern, "{Zahl}").into_owned(),
            case_sensitive,
        ),
    ];
    for (reason, loose, sensitive) in tries {
        if loose == pattern && sensitive == case_sensitive {
            continue;
        }
        let source = match compile_simple(&loose) {
            Err(_) => continue,
            Ok(Some(compiled)) if compiled.multiline => continue,
            Ok(Some(compiled)) => compiled.source,
            Ok(None) => regex::escape(&loose),
        };
        let Ok(re) = build_regex(&source, sensitive) else {
            continue;
        };
        let found: Vec<NearMiss> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| re.is_match(line))
            .take(limit)
            .map(|(index, line)| NearMiss {
                line: index + 1,
                text: (*line).to_owned(),
                reason,
            })
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace_all(text: &str, find: &str, replace: &str) -> String {
        let search = compile_search(find, false, false, false).unwrap().unwrap();
        let mut out = String::new();
        let mut at = 0;
        for (index, caps) in search.captures(text, 0, text.len(), "").iter().enumerate() {
            let whole = caps.get(0).unwrap();
            out += &text[at..whole.start()];
            out += &search.expand(replace, caps, index, false);
            at = whole.end();
        }
        out + &text[at..]
    }

    fn compiled(text: &str) -> Compiled {
        compile_simple(text).unwrap().unwrap()
    }

    #[test]
    fn block_table_is_indexed_by_id() {
        for (index, spec) in BLOCKS.iter().enumerate() {
            assert_eq!(spec.id as usize, index);
        }
    }

    #[test]
    fn keeps_a_pattern_without_blocks_literal() {
        assert_eq!(compile_simple(r#"{"port": 80}"#), Ok(None));
        assert_eq!(compile_simple("a.b*c"), Ok(None));
    }

    #[test]
    fn renames_cisco_interfaces() {
        let config = "interface GigabitEthernet1/0/12\ninterface GigabitEthernet2/0/3";
        assert_eq!(
            replace_all(
                config,
                "GigabitEthernet{Zahl}/{Zahl}/{Zahl}",
                "Gi{1}/{2}/{3}"
            ),
            "interface Gi1/0/12\ninterface Gi2/0/3"
        );
    }

    #[test]
    fn turns_iso_dates_into_german_ones() {
        assert_eq!(
            replace_all("2026-12-01 start", "{Zahl}-{Zahl}-{Zahl}", "{3}.{2}.{1}"),
            "01.12.2026 start"
        );
    }

    #[test]
    fn escapes_literal_text_braces_included() {
        assert_eq!(
            replace_all("a.b {x} a+b", "a.b {Wort}", "[{1}]"),
            "a.b {x} a+b"
        );
        assert_eq!(replace_all("a.b x", "a.b {Wort}", "[{1}]"), "[x]");
    }

    #[test]
    fn finds_addresses() {
        let line =
            "ip 192.0.2.10 mac 0011.2233.4455 aa:bb:cc:dd:ee:ff mail a.b@example.com am 12.12.2026";
        assert!(replace_all(line, "{IP}", "<ip>").contains("ip <ip> mac"));
        assert_eq!(
            replace_all(line, "{MAC}", "<mac>"),
            "ip 192.0.2.10 mac <mac> <mac> mail a.b@example.com am 12.12.2026"
        );
        assert!(replace_all(line, "{E-Mail}", "<mail>").contains("mail <mail> am"));
        assert!(replace_all(line, "{Datum}", "<d>").contains("am <d>"));
    }

    #[test]
    fn supports_digit_counts_choices_and_optional_blocks() {
        assert_eq!(replace_all("1 22 333 4444", "{Zahl:3}", "x"), "1 22 x x4");
        assert_eq!(replace_all("1 22 333", "{Zahl:2-3}", "x"), "1 x x");
        assert_eq!(
            replace_all("WARN x WARNING y", "{Eins von:WARN|WARNING}", "!"),
            "! x ! y"
        );
        assert_eq!(
            replace_all("vlan 10, vlan", "vlan{Leerzeichen?}{Zahl?}", "V"),
            "V, V"
        );
    }

    #[test]
    fn matches_anything_lazily_and_greedily_at_the_end() {
        assert_eq!(
            replace_all("key: a: b", "{Irgendwas}: {Irgendwas}", "{1}|{2}"),
            "key|a: b"
        );
    }

    #[test]
    fn removes_blank_lines_and_trailing_spaces() {
        assert_eq!(
            replace_all("a\n\n  \nb  \n", "{Leere Zeile}", ""),
            "a\nb  \n"
        );
        assert_eq!(
            replace_all("a  \nb\t\n", "{Leerzeichen}{Zeilenende}", ""),
            "a\nb\n"
        );
    }

    #[test]
    fn reports_an_empty_choice_list() {
        assert!(compile_simple("{Eins von:}").is_err());
    }

    #[test]
    fn flags_line_spanning_blocks() {
        assert!(compiled("a{Zeilenumbruch}b").multiline);
        assert!(!compiled("a{Zahl}").multiline);
    }

    #[test]
    fn accepts_english_names() {
        assert_eq!(compile_simple("{number}"), compile_simple("{Zahl}"));
    }

    #[test]
    fn calculates_and_keeps_leading_zeros() {
        assert_eq!(
            replace_all("vlan 20 vlan 007", "vlan {Zahl}", "vlan {1+10}"),
            "vlan 30 vlan 017"
        );
        assert_eq!(replace_all("x 5", "x {Zahl}", "x {1-10}"), "x -5");
    }

    #[test]
    fn numbers_replacements() {
        let pieces = parse_replacement("item{Nr:10}", 0);
        let out: Vec<String> = (0..2)
            .map(|i| expand_replacement(&pieces, &[Some("x")], i, false))
            .collect();
        assert_eq!(out, ["item10", "item11"]);
    }

    #[test]
    fn leaves_unknown_references_as_text() {
        assert_eq!(
            parse_replacement("{3} {x}", 2),
            [ReplacePiece::Text {
                text: "{3} {x}".to_owned(),
                span: 0..7
            }]
        );
    }

    #[test]
    fn types_line_breaks_and_tabs_as_blocks() {
        let pieces = parse_replacement("a{Zeilenumbruch}b{tab}", 0);
        assert_eq!(expand_replacement(&pieces, &[Some("")], 0, false), "a\nb\t");
    }

    #[test]
    fn preserves_case() {
        assert_eq!(match_case("Fehler", "warnung"), "Warnung");
        assert_eq!(match_case("FEHLER", "warnung"), "WARNUNG");
        assert_eq!(match_case("fehler", "Warnung"), "warnung");
        assert_eq!(match_case("iPhone", "handy"), "handy");
    }

    #[test]
    fn converts_to_dollar_syntax_only_without_arithmetic() {
        assert_eq!(
            dollar_template(&parse_replacement("Gi{1}$", 1)).as_deref(),
            Some("Gi${1}$$")
        );
        assert_eq!(dollar_template(&parse_replacement("{1+1}", 1)), None);
        assert_eq!(dollar_template(&parse_replacement("{Nr}", 1)), None);
    }

    #[test]
    fn expands_dollar_references_like_javascript() {
        let groups = [Some("2026-12"), Some("2026"), None];
        assert_eq!(
            expand_dollars("$1|$2|$&|$$|$7|$x", &groups),
            "2026||2026-12|$|$7|$x"
        );
    }

    #[test]
    fn describes_a_pattern_in_words() {
        assert_eq!(
            describe_simple("Gi{Zahl}/{Zahl?}"),
            "Findet „Gi“, dann eine Zahl (1), dann „/“, dann eine Zahl (darf fehlen) (2)."
        );
    }

    #[test]
    fn turns_a_marked_example_into_a_pattern() {
        assert_eq!(
            pattern_from_example("ip address 192.0.2.10 255.255.255.0"),
            "ip address {IP} {IP}"
        );
        assert_eq!(pattern_from_example("vlan 20"), "vlan {Zahl}");
        assert_eq!(identity_replacement("vlan {Zahl}{Zeilenende}"), "vlan {1}");
    }

    #[test]
    fn translates_common_regular_expressions() {
        assert_eq!(
            regex_to_simple(r"^interface (\w+)(\d+)$"),
            Some(RegexAsSimple {
                pattern: "{Zeilenanfang}interface {Wort}{Zahl}{Zeilenende}".to_owned(),
                groups: vec![1, 2],
            })
        );
        assert_eq!(
            regex_to_simple(r"\d+\.(\d+)"),
            Some(RegexAsSimple {
                pattern: "{Zahl}.{Zahl}".to_owned(),
                groups: vec![2]
            })
        );
        assert_eq!(
            regex_to_simple("(INFO|WARN) (.*)")
                .map(|simple| simple.pattern)
                .as_deref(),
            Some("{Eins von:INFO|WARN} {Irgendwas}")
        );
        assert_eq!(regex_to_simple("(?<=x)a"), None);
        assert_eq!(regex_to_simple("[abc]"), None);
        assert_eq!(
            regex_replacement_to_simple("$1-$$-${1}-$&", &[2]),
            "{2}-$-{2}-{0}"
        );
    }

    #[test]
    fn explains_near_misses() {
        let lines = ["Description Uplink", "description  Drucker"];
        assert_eq!(
            near_misses("description Uplink", &lines, true, 3)[0].reason,
            "Groß- und Kleinschreibung ist anders"
        );
        assert_eq!(
            near_misses("description Drucker", &lines, false, 3)[0].line,
            2
        );
        assert_eq!(near_misses("description Kasse", &lines, false, 3), []);
    }

    #[test]
    fn whole_word_and_plain_searches() {
        let search = compile_search("a.c", false, false, true).unwrap().unwrap();
        let text = "a.c xa.c a.c";
        let starts: Vec<usize> = search
            .captures(text, 0, text.len(), "")
            .iter()
            .map(|c| c.get(0).unwrap().start())
            .collect();
        assert_eq!(starts, [0, 9]);
        assert!(compile_search("(?<=x)a", true, false, false).is_err());
        assert!(compile_search("", true, false, false).unwrap().is_none());
    }
}
