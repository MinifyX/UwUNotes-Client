//! Column tools in the spirit of Notepad++'s Columns++: line up delimited text,
//! sort lines by the part a block selection covers, number a block and add it
//! up.
//!
//! Ported from the TypeScript plugin. Only the text logic lives here; reading
//! the selection and writing changes back is the editor's job.
//!
//! Widths are `char` counts. The TypeScript counted UTF-16 units, so astral
//! characters now count once, but CJK and emoji columns still drift.
//! shortcut: no wcwidth table, add one if that matters.

use regex::Regex;
use std::cmp::Ordering;
use std::sync::LazyLock;

/// German plugin metadata and command titles, as plain data for the host UI.
pub const PLUGIN_NAME: &str = "Spalten-Werkzeuge";
pub const PLUGIN_DESCRIPTION: &str = "Richtet Spalten an Tab, Komma, Semikolon, Pipe oder Leerzeichen aus, sortiert Zeilen nach der Blockauswahl, fügt Zahlenreihen ein und summiert markierte Zahlen.";
/// `(command id, title)`.
pub const COMMANDS: &[(&str, &str)] = &[
    ("column-tools.align", "Spalten ausrichten…"),
    ("column-tools.unalign", "Ausrichtung entfernen…"),
    (
        "column-tools.sort-text-ascending",
        "Nach Blockauswahl sortieren (A–Z)",
    ),
    (
        "column-tools.sort-text-descending",
        "Nach Blockauswahl sortieren (Z–A)",
    ),
    (
        "column-tools.sort-number-ascending",
        "Nach Blockauswahl sortieren (Zahlen aufsteigend)",
    ),
    (
        "column-tools.sort-number-descending",
        "Nach Blockauswahl sortieren (Zahlen absteigend)",
    ),
    ("column-tools.sequence", "Zahlenreihe einfügen…"),
    ("column-tools.sum", "Zahlen in der Auswahl summieren"),
];

/// What separates the cells of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Tab,
    Comma,
    Semicolon,
    Pipe,
    /// Two or more spaces, or a tab: spaces are padding, never data.
    Spaces,
}

impl Delimiter {
    /// Order of the choices in the question dialog.
    pub const ALL: [Delimiter; 5] = [
        Delimiter::Tab,
        Delimiter::Semicolon,
        Delimiter::Comma,
        Delimiter::Pipe,
        Delimiter::Spaces,
    ];

    /// German button label.
    pub fn label(self) -> &'static str {
        match self {
            Delimiter::Tab => "Tab",
            Delimiter::Semicolon => "Semikolon",
            Delimiter::Comma => "Komma",
            Delimiter::Pipe => "Pipe |",
            Delimiter::Spaces => "Mehrere Leerzeichen",
        }
    }

    /// The character that is split on; `None` for [`Delimiter::Spaces`].
    fn char(self) -> Option<char> {
        match self {
            Delimiter::Tab => Some('\t'),
            Delimiter::Comma => Some(','),
            Delimiter::Semicolon => Some(';'),
            Delimiter::Pipe => Some('|'),
            Delimiter::Spaces => None,
        }
    }
}

static SPACE_GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" {2,}|\t+").expect("static"));
// ASCII classes on purpose: the TS `\w` and `\d` are ASCII, Rust's are Unicode.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_.,'])([+-]?[0-9][0-9.,']*[0-9]|[+-]?[0-9])").expect("static")
});
static SEQUENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*([+-]?[0-9]+)(?:\s*[\s,;]\s*([+-]?[0-9]+))?\s*$").expect("static")
});

/// Splits a line into cells.
///
/// Quote-aware, so `"Berlin, Mitte"` stays one CSV cell. A quote opens only at
/// the start of a cell (or as the second half of `""`), so an inch mark or a
/// stray quote in a log line does not swallow the rest of it. With
/// [`Delimiter::Spaces`] the indentation stays part of the first cell.
pub fn split_cells(line: &str, delimiter: Delimiter) -> Vec<String> {
    let Some(sep) = delimiter.char() else {
        let rest = line.trim_start();
        let indent = &line[..line.len() - rest.len()];
        let rest = rest.trim_end();
        if rest.is_empty() {
            return vec![line.to_owned()];
        }
        let mut cells: Vec<String> = SPACE_GAP.split(rest).map(str::to_owned).collect();
        cells[0].insert_str(0, indent);
        return cells;
    };
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' && (quoted || cell.trim().is_empty() || cell.ends_with('"')) {
            quoted = !quoted;
        }
        if c == sep && !quoted {
            cells.push(std::mem::take(&mut cell));
        } else {
            cell.push(c);
        }
    }
    cells.push(cell);
    cells
}

fn join_cells(cells: &[String], delimiter: Delimiter) -> String {
    cells.join(&delimiter.char().map_or("  ".into(), String::from))
}

/// Pads every cell but the last to its column's width, so the delimiters line
/// up. Lines without the delimiter (blank lines, a title) stay as they are and
/// do not widen anything.
pub fn align_columns<S: AsRef<str>>(lines: &[S], delimiter: Delimiter) -> Vec<String> {
    let rows: Vec<Option<Vec<String>>> = lines
        .iter()
        .map(|line| {
            let cells = split_cells(line.as_ref(), delimiter);
            (cells.len() > 1).then(|| cells.iter().map(|c| c.trim_end().to_owned()).collect())
        })
        .collect();
    let mut widths: Vec<usize> = Vec::new();
    for row in rows.iter().flatten() {
        // The last cell is never padded, so it does not widen its column either.
        for (i, cell) in row[..row.len() - 1].iter().enumerate() {
            if widths.len() <= i {
                widths.resize(i + 1, 0);
            }
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    rows.into_iter()
        .zip(lines)
        .map(|(row, line)| match row {
            None => line.as_ref().to_owned(),
            Some(mut row) => {
                let last = row.len() - 1;
                for (i, cell) in row[..last].iter_mut().enumerate() {
                    let pad = widths[i] - cell.chars().count();
                    cell.extend(std::iter::repeat_n(' ', pad));
                }
                join_cells(&row, delimiter)
            }
        })
        .collect()
}

/// The inverse of [`align_columns`]: takes the padding back out (and any
/// trailing spaces in a cell with it).
pub fn unalign_columns<S: AsRef<str>>(lines: &[S], delimiter: Delimiter) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let cells = split_cells(line.as_ref(), delimiter);
            if cells.len() > 1 {
                let trimmed: Vec<String> = cells.iter().map(|c| c.trim_end().to_owned()).collect();
                join_cells(&trimmed, delimiter)
            } else {
                line.as_ref().to_owned()
            }
        })
        .collect()
}

/// The delimiter on the most lines, so Enter in the question is usually right.
/// Falls back to [`Delimiter::Spaces`].
pub fn guess_delimiter<S: AsRef<str>>(lines: &[S]) -> Delimiter {
    let mut best = (Delimiter::Spaces, 0);
    for candidate in [
        Delimiter::Tab,
        Delimiter::Semicolon,
        Delimiter::Pipe,
        Delimiter::Comma,
    ] {
        let sep = candidate.char().expect("not Spaces");
        let count = lines.iter().filter(|l| l.as_ref().contains(sep)).count();
        if count > best.1 {
            best = (candidate, count);
        }
    }
    best.0
}

/// Reads "1.234,5", "1,234.5", "1'234.5", "3,5" and "3.5" as numbers; with one
/// separator kind used once it is the decimal mark. Groups after a thousands
/// separator must have three digits, so IPs and dates are not numbers.
pub fn parse_number(token: &str) -> Option<f64> {
    let text = token.replace('\'', "");
    let last_dot = text.rfind('.');
    let last_comma = text.rfind(',');
    let decimal = match (last_dot, last_comma) {
        (Some(d), Some(c)) => Some(if d > c { '.' } else { ',' }),
        (Some(d), None) => (text.find('.') == Some(d)).then_some('.'),
        (None, Some(c)) => (text.find(',') == Some(c)).then_some(','),
        (None, None) => None,
    };
    let cut = decimal.and_then(|d| text.rfind(d));
    let whole = &text[..cut.unwrap_or(text.len())];
    let fraction = cut.map(|c| &text[c + 1..]);
    let mut groups = whole.split(['.', ',']);
    let first = groups.next()?;
    let rest: Vec<&str> = groups.collect();
    if rest.iter().any(|g| g.len() != 3) {
        return None;
    }
    if fraction.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let mut clean = first.to_owned();
    clean.extend(rest);
    if let Some(f) = fraction {
        clean.push('.');
        clean.push_str(f);
    }
    clean.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Every number in the text, in order.
pub fn numbers_in(text: &str) -> Vec<f64> {
    NUMBER
        .captures_iter(text)
        .filter_map(|m| parse_number(&m[1]))
        .collect()
}

/// Sum, average and count of the numbers in the given selection texts.
#[derive(Debug, Clone, PartialEq)]
pub struct Totals {
    pub sum: f64,
    pub average: f64,
    pub count: usize,
}

/// `None` when the selection holds no number. Showing it (the TS rounds to ten
/// fraction digits in the user's locale) is left to the host.
pub fn totals<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<Totals> {
    let values: Vec<f64> = texts.into_iter().flat_map(numbers_in).collect();
    let count = values.len();
    let sum: f64 = values.iter().sum();
    (count > 0).then_some(Totals {
        sum,
        average: sum / count as f64,
        count,
    })
}

/// Natural, mostly case-insensitive order, standing in for the TS
/// `Intl.Collator(numeric: true)`: digit runs compare by value and sort before
/// text, a lowercase letter sorts before its uppercase twin.
/// shortcut: no locale collation (accents sort by code point), use ICU if that matters.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    fn runs(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.to_lowercase().chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, run)) if *d == digit => run.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (ra, rb) = (runs(a), runs(b));
    for ((da, xa), (db, xb)) in ra.iter().zip(&rb) {
        let ord = match (da, db) {
            (true, true) => {
                let (xa, xb) = (xa.trim_start_matches('0'), xb.trim_start_matches('0'));
                xa.len().cmp(&xb.len()).then_with(|| xa.cmp(xb))
            }
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => xa.cmp(xb),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    let swap = |c: char| {
        if c.is_lowercase() {
            c.to_uppercase().next().unwrap_or(c)
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    ra.len()
        .cmp(&rb.len())
        .then_with(|| a.chars().map(swap).cmp(b.chars().map(swap)))
}

/// Stable sort of `lines` by `keys` (a missing key counts as empty). Numeric
/// keys use their first number; a key without one goes to the end in both
/// directions, where it is easy to find.
pub fn sort_by_keys<S: AsRef<str>, K: AsRef<str>>(
    lines: &[S],
    keys: &[K],
    numeric: bool,
    descending: bool,
) -> Vec<String> {
    struct Row<'a> {
        line: &'a str,
        key: &'a str,
        value: Option<f64>,
    }
    let mut rows: Vec<Row> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let key = keys.get(i).map_or("", AsRef::as_ref);
            let value = if numeric {
                numbers_in(key).first().copied()
            } else {
                None
            };
            Row {
                line: line.as_ref(),
                key,
                value,
            }
        })
        .collect();
    let flip = |ord: Ordering| if descending { ord.reverse() } else { ord };
    rows.sort_by(|l, r| {
        if !numeric {
            return flip(natural_cmp(l.key.trim(), r.key.trim()));
        }
        match (l.value, r.value) {
            (Some(a), Some(b)) => flip(a.partial_cmp(&b).unwrap_or(Ordering::Equal)),
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (None, None) => Ordering::Equal,
        }
    });
    rows.into_iter().map(|r| r.line.to_owned()).collect()
}

/// A start, a step and the zero-padded width of the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sequence {
    pub start: i64,
    pub step: i64,
    pub width: usize,
}

/// Parses "1", "001 5" or "10, -2": a start and an optional step. Leading
/// zeros on the start set the width, the way a numbered list in a file is
/// written.
pub fn parse_sequence(input: &str) -> Option<Sequence> {
    /// 2^53 - 1: beyond it the TS sums went wrong; kept so both apps agree.
    const MAX_SAFE: i64 = (1 << 53) - 1;
    let m = SEQUENCE.captures(input)?;
    let start_text = &m[1];
    let digits = start_text.trim_start_matches(['+', '-']);
    let start: i64 = start_text.parse().ok()?;
    let step: i64 = m.get(2).map_or(Some(1), |s| s.as_str().parse().ok())?;
    if start.abs() > MAX_SAFE || step.abs() > MAX_SAFE || digits.len() > 15 {
        return None;
    }
    Some(Sequence {
        start,
        step,
        width: if digits.starts_with('0') {
            digits.len()
        } else {
            0
        },
    })
}

/// `count` numbers `start`, `start + step`, ... as text, zero-padded to
/// `width` (the sign is added in front of the padding).
pub fn sequence(start: i64, step: i64, width: usize, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| {
            let value = start.saturating_add(step.saturating_mul(i as i64));
            let digits = format!("{:0>width$}", value.unsigned_abs());
            if value < 0 {
                format!("-{digits}")
            } else {
                digits
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::Delimiter::*;
    use super::*;

    fn strings(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn pads_csv_cells_keeps_quoted_delimiters_and_lines_without_one() {
        let lines = ["name,city,n", "\"Doe, Jane\",Berlin,1", "", "Bob,X,12"];
        let aligned = align_columns(&lines, Comma);
        assert_eq!(
            aligned,
            strings(&[
                "name       ,city  ,n",
                "\"Doe, Jane\",Berlin,1",
                "",
                "Bob        ,X     ,12",
            ])
        );
        assert_eq!(unalign_columns(&aligned, Comma), strings(&lines));
    }

    #[test]
    fn only_opens_a_quote_at_the_start_of_a_cell() {
        assert_eq!(
            split_cells("5\" pipe,x,\"a\"\"b,c\"", Comma),
            strings(&["5\" pipe", "x", "\"a\"\"b,c\""])
        );
    }

    #[test]
    fn splits_on_two_or_more_spaces_keeping_indentation_and_single_spaces() {
        let lines = [
            "Interface  IP-Address  Status",
            "Gi0/0 192.0.2.1  administratively down",
            "  Lo0   198.51.100.7    up",
        ];
        assert_eq!(
            split_cells(lines[1], Spaces),
            strings(&["Gi0/0 192.0.2.1", "administratively down"])
        );
        assert_eq!(
            align_columns(&lines, Spaces),
            strings(&[
                "Interface        IP-Address    Status",
                "Gi0/0 192.0.2.1  administratively down",
                "  Lo0            198.51.100.7  up",
            ])
        );
    }

    #[test]
    fn align_is_idempotent_and_guesses_the_delimiter_used_on_most_lines() {
        let lines = ["a\tbb\tc", "aaa\tb\tc"];
        let once = align_columns(&lines, Tab);
        assert_eq!(align_columns(&once, Tab), once);
        assert_eq!(guess_delimiter(&lines), Tab);
        assert_eq!(guess_delimiter(&["a;b,c", "d;e"]), Semicolon);
        assert_eq!(guess_delimiter(&["a  b"]), Spaces);
    }

    #[test]
    fn reads_german_english_and_swiss_notation() {
        assert_eq!(parse_number("1.234,5"), Some(1234.5));
        assert_eq!(parse_number("1,234.5"), Some(1234.5));
        assert_eq!(parse_number("1'234.5"), Some(1234.5));
        assert_eq!(parse_number("3,5"), Some(3.5));
        assert_eq!(parse_number("-2"), Some(-2.0));
        assert_eq!(parse_number("1.234.567"), Some(1_234_567.0));
        assert_eq!(parse_number("192.0.2.1"), None);
    }

    #[test]
    fn finds_every_number_in_text_skipping_ips() {
        assert_eq!(
            numbers_in("3 Stück à 2,50 €, total -1.5 from 192.0.2.1 ok"),
            vec![3.0, 2.5, -1.5]
        );
    }

    #[test]
    fn builds_sequences_with_step_and_leading_zeros() {
        let seq = |start, step, width| Some(Sequence { start, step, width });
        assert_eq!(parse_sequence("001 5"), seq(1, 5, 3));
        assert_eq!(parse_sequence("10, -2"), seq(10, -2, 0));
        assert_eq!(parse_sequence("1"), seq(1, 1, 0));
        assert_eq!(parse_sequence("a"), None);
        assert_eq!(parse_sequence("99999999999999999999"), None);
        assert_eq!(sequence(1, 5, 3, 3), ["001", "006", "011"]);
        assert_eq!(sequence(1, -1, 2, 3), ["01", "00", "-01"]);
    }

    #[test]
    fn sorts_numerically_with_keys_without_a_number_at_the_end() {
        let lines = ["c 10", "a 9", "b -", "d 100"];
        let keys = ["10", "9", "-", "100"];
        assert_eq!(
            sort_by_keys(&lines, &keys, true, false),
            ["a 9", "c 10", "d 100", "b -"]
        );
        assert_eq!(
            sort_by_keys(&lines, &keys, true, true),
            ["d 100", "c 10", "a 9", "b -"]
        );
    }

    #[test]
    fn sorts_as_text_in_natural_order() {
        let lines = ["c 10", "a 9", "b -", "d 100"];
        assert_eq!(
            sort_by_keys(&lines, &["c", "a", "b", "d"], false, true),
            ["d 100", "c 10", "b -", "a 9"]
        );
        assert_eq!(
            sort_by_keys(&["x2", "x10"], &["x10", "x2"], false, false),
            ["x10", "x2"]
        );
    }

    // The TS command tests, minus the editor: what the commands compute.
    #[test]
    fn sorts_lines_by_the_part_a_block_selection_covers() {
        let lines = ["a 3", "b 1", "c 2"];
        let keys = ["3", "1", "2"];
        assert_eq!(
            sort_by_keys(&lines, &keys, true, false),
            ["b 1", "c 2", "a 3"]
        );
    }

    #[test]
    fn aligns_a_whole_document() {
        assert_eq!(align_columns(&["a,b", "ccc,d"], Comma), ["a  ,b", "ccc,d"]);
    }

    #[test]
    fn numbers_every_cursor_with_the_width_of_the_start() {
        let s = parse_sequence("08 1").unwrap();
        assert_eq!(sequence(s.start, s.step, s.width, 3), ["08", "09", "10"]);
    }

    #[test]
    fn adds_up_the_numbers_in_the_selection() {
        let t = totals(["1,5 x 2,5"]).unwrap();
        assert_eq!((t.sum, t.average, t.count), (4.0, 2.0, 2));
        assert_eq!(totals(["no digits"]), None);
    }
}
