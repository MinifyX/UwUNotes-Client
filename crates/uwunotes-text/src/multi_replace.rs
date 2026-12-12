//! Mehrfach-Ersetzen: a list of "find → replace with" rows applied in one go,
//! like Notepad++'s MultiReplace.
//!
//! Rows run top to bottom, each on the result of the one before — so `a → b`
//! followed by `b → c` turns an `a` into a `c`, the way a list of edits reads.
//!
//! The matching is the find bar's: [`compile_rule`] goes through
//! [`compile_search`], so a row without `regex` is an Einfach pattern (blocks
//! like `{Zahl}`, plain text otherwise) and a row with `regex` a regular
//! expression with `$1` replacements.
//!
//! Offsets are byte offsets into the `&str`.

use std::ops::Range;

use serde::Serialize;
use serde_json::Value;

use crate::simple_pattern::{compile_search, Search};

/// How many changes one run may carry before it refuses, as in the find bar.
pub const REPLACE_CAP: usize = 200_000;
/// Rows taken from one imported file.
const MAX_RULES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub enabled: bool,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            enabled: true,
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            whole_word: false,
            regex: false,
        }
    }
}

/// The one place a row becomes a search. `Ok(None)` for an empty row.
pub fn compile_rule(rule: &Rule) -> Result<Option<Search>, String> {
    compile_search(&rule.find, rule.regex, rule.case_sensitive, rule.whole_word)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRun {
    /// The text after every row. When capped, the text before the row that hit the cap.
    pub text: String,
    /// Matches per row; `None` for a row that is off, empty or unusable.
    pub counts: Vec<Option<usize>>,
    pub total: usize,
    /// More than [`REPLACE_CAP`] changes: nothing may be applied.
    pub capped: bool,
}

/// Runs the rows over `ranges` (sorted, not overlapping) of `text`. Rows with
/// an unusable pattern count as `None`; callers check [`rule_errors`] before
/// applying. `word_chars` are the language's extra word characters for
/// whole-word rows.
pub fn run_rules(text: &str, rules: &[Rule], ranges: &[Range<usize>], word_chars: &str) -> RuleRun {
    let mut current = text.to_owned();
    let mut ranges = ranges.to_vec();
    let mut counts = Vec::new();
    let mut total = 0;

    for rule in rules {
        let search = if rule.enabled {
            compile_rule(rule).ok().flatten()
        } else {
            None
        };
        let Some(search) = search else {
            counts.push(None);
            continue;
        };
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        let mut capped = false;
        'ranges: for range in &ranges {
            for caps in search.captures(&current, range.start, range.end, word_chars) {
                if total + changes.len() >= REPLACE_CAP {
                    capped = true;
                    break 'ranges;
                }
                let insert = search.expand(&rule.replace, &caps, changes.len(), false);
                changes.push((caps.get(0).unwrap().range(), insert));
            }
        }
        counts.push(Some(changes.len()));
        if capped {
            return RuleRun {
                text: current,
                counts,
                total,
                capped: true,
            };
        }
        total += changes.len();
        if changes.is_empty() {
            continue;
        }
        // Ranges grow and shrink with the rows, so a later row still sees
        // exactly what an earlier one left in the selection.
        for range in &mut ranges {
            *range = map_pos(range.start, false, &changes)..map_pos(range.end, true, &changes);
        }
        current = apply(&current, &changes);
    }
    RuleRun {
        text: current,
        counts,
        total,
        capped: false,
    }
}

fn apply(text: &str, changes: &[(Range<usize>, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, insert) in changes {
        out += &text[at..range.start];
        out += insert;
        at = range.end;
    }
    out + &text[at..]
}

/// Where `pos` lands after `changes`; at an insertion `after` picks its far
/// side, inside a replaced span its end (else its start).
fn map_pos(pos: usize, after: bool, changes: &[(Range<usize>, String)]) -> usize {
    let mut mapped = pos;
    for (range, insert) in changes {
        let empty_here = range.start == pos && range.end == pos;
        if range.end < pos || (range.end == pos && (!empty_here || after)) {
            mapped = mapped + insert.len() - range.len();
        } else if range.start < pos {
            let start = mapped - (pos - range.start);
            return if after { start + insert.len() } else { start };
        } else {
            break;
        }
    }
    mapped
}

/// Why each row cannot be used, or `None`. Off and empty rows are fine.
pub fn rule_errors(rules: &[Rule]) -> Vec<Option<String>> {
    rules
        .iter()
        .map(|rule| {
            if rule.enabled {
                compile_rule(rule).err()
            } else {
                None
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub counts: Vec<Option<usize>>,
    pub total: usize,
    pub capped: bool,
    /// Documents with at least one match.
    pub docs: usize,
}

/// Matches per row across several documents' runs, for the dialog to show
/// before anything changes.
pub fn preview_rules(rule_count: usize, runs: &[RuleRun]) -> Preview {
    let mut preview = Preview {
        counts: vec![None; rule_count],
        total: 0,
        capped: false,
        docs: 0,
    };
    for run in runs {
        for (sum, count) in preview.counts.iter_mut().zip(&run.counts) {
            if let Some(count) = count {
                *sum = Some(sum.unwrap_or(0) + count);
            }
        }
        preview.total += run.total;
        preview.capped |= run.capped;
        preview.docs += usize::from(run.total > 0);
    }
    preview
}

/* ── Import and export ─────────────────────────────────── */

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Enabled,
    Find,
    Replace,
    CaseSensitive,
    WholeWord,
    Regex,
}

/// Header names read from CSV, Notepad++'s MultiReplace names included.
fn csv_column(name: &str) -> Option<Column> {
    Some(match name.trim().to_lowercase().as_str() {
        "enabled" | "selected" => Column::Enabled,
        "find" => Column::Find,
        "replace" => Column::Replace,
        "casesensitive" | "matchcase" => Column::CaseSensitive,
        "wholeword" => Column::WholeWord,
        "regex" => Column::Regex,
        _ => return None,
    })
}

pub fn rules_to_json(rules: &[Rule]) -> String {
    serde_json::to_string_pretty(rules).expect("rules are plain data") + "\n"
}

fn csv_field(value: &str) -> String {
    if value.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

pub fn rules_to_csv(rules: &[Rule]) -> String {
    let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
    let mut out = "enabled,find,replace,caseSensitive,wholeWord,regex\r\n".to_owned();
    for rule in rules {
        let row = [
            flag(rule.enabled),
            csv_field(&rule.find),
            csv_field(&rule.replace),
            flag(rule.case_sensitive),
            flag(rule.whole_word),
            flag(rule.regex),
        ];
        out += &row.join(",");
        out += "\r\n";
    }
    out
}

/// RFC 4180: quoted fields may hold commas, quotes (doubled) and line breaks.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            _ if quoted => field.push(c),
            ',' => row.push(std::mem::take(&mut field)),
            '\n' | '\r' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|cells| cells.iter().any(|cell| !cell.is_empty()));
    rows
}

/// One row from an imported file, or `None` when it is not one. Treated as
/// hostile: only a string `find` is required, everything else falls back.
fn sanitize_rule(raw: &Value) -> Option<Rule> {
    let record = raw.as_object()?;
    let is = |key: &str, value: bool| record.get(key) == Some(&Value::Bool(value));
    Some(Rule {
        enabled: !is("enabled", false),
        find: record.get("find")?.as_str()?.to_owned(),
        replace: record
            .get("replace")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        case_sensitive: is("caseSensitive", true),
        whole_word: is("wholeWord", true),
        regex: is("regex", true),
    })
}

/// Rows from an imported file: a JSON array of rows (or `{ "rules": [...] }`),
/// else CSV with a header line. `Err` holds a sentence when it is neither.
pub fn parse_rules(text: &str) -> Result<Vec<Rule>, String> {
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(text).trim();
    let none = || "In der Datei steht keine Ersetzung.".to_owned();
    if trimmed.starts_with(['[', '{']) {
        let parsed: Value = serde_json::from_str(trimmed)
            .map_err(|_| "Die Datei ist kein gültiges JSON.".to_owned())?;
        let list = if parsed.is_object() {
            parsed.get("rules")
        } else {
            Some(&parsed)
        };
        let rules: Vec<Rule> = list
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .take(MAX_RULES)
                    .filter_map(sanitize_rule)
                    .collect()
            })
            .unwrap_or_default();
        return if rules.is_empty() {
            Err(none())
        } else {
            Ok(rules)
        };
    }

    let rows = parse_csv(trimmed);
    let Some((header, body)) = rows.split_first() else {
        return Err("Der CSV-Datei fehlt die Spalte „find“.".to_owned());
    };
    let columns: Vec<Option<Column>> = header.iter().map(|name| csv_column(name)).collect();
    if !columns.contains(&Some(Column::Find)) {
        return Err("Der CSV-Datei fehlt die Spalte „find“.".to_owned());
    }
    let flag = |value: &str| {
        ["1", "true", "ja", "yes", "x"].contains(&value.trim().to_lowercase().as_str())
    };
    let rules: Vec<Rule> = body
        .iter()
        .take(MAX_RULES)
        .map(|cells| {
            let mut rule = Rule::default();
            for (column, cell) in columns.iter().zip(
                cells
                    .iter()
                    .map(String::as_str)
                    .chain(std::iter::repeat("")),
            ) {
                match column {
                    Some(Column::Find) => rule.find = cell.to_owned(),
                    Some(Column::Replace) => rule.replace = cell.to_owned(),
                    Some(Column::Enabled) => rule.enabled = flag(cell),
                    Some(Column::CaseSensitive) => rule.case_sensitive = flag(cell),
                    Some(Column::WholeWord) => rule.whole_word = flag(cell),
                    Some(Column::Regex) => rule.regex = flag(cell),
                    None => {}
                }
            }
            rule
        })
        .collect();
    if rules.is_empty() {
        Err(none())
    } else {
        Ok(rules)
    }
}

#[cfg(test)]
// One range is the common case here, not a typo for a list of indices.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn rule(find: &str, replace: &str) -> Rule {
        Rule {
            find: find.to_owned(),
            replace: replace.to_owned(),
            ..Rule::default()
        }
    }

    fn run(text: &str, rules: &[Rule]) -> RuleRun {
        run_rules(text, rules, &[0..text.len()], "")
    }

    #[test]
    fn applies_rows_top_to_bottom_each_on_the_result_of_the_one_before() {
        let result = run("a b a", &[rule("a", "b"), rule("b", "c")]);
        assert_eq!(result.text, "c c c");
        assert_eq!(result.counts, [Some(2), Some(3)]);
        assert_eq!(result.total, 5);
    }

    #[test]
    fn treats_text_as_plain_by_default_and_honours_the_per_row_options() {
        assert_eq!(run("a.c abc", &[rule("a.c", "X")]).text, "X abc");
        assert_eq!(
            run(
                "a.c abc",
                &[Rule {
                    regex: true,
                    ..rule("a.c", "X")
                }]
            )
            .text,
            "X X"
        );
        assert_eq!(
            run(
                "Cat cat",
                &[Rule {
                    case_sensitive: true,
                    ..rule("cat", "dog")
                }]
            )
            .text,
            "Cat dog"
        );
        assert_eq!(
            run(
                "cat cats",
                &[Rule {
                    whole_word: true,
                    ..rule("cat", "dog")
                }]
            )
            .text,
            "dog cats"
        );
        let dates = Rule {
            regex: true,
            ..rule(r"(\d+)-(\d+)-(\d+)", "$3.$2.$1")
        };
        assert_eq!(run("2026-12-12", &[dates]).text, "12.12.2026");
    }

    #[test]
    fn understands_simple_patterns() {
        assert_eq!(
            run("vlan 20 vlan 007", &[rule("vlan {Zahl}", "vlan {1+10}")]).text,
            "vlan 30 vlan 017"
        );
        assert_eq!(
            run("a\nb", &[rule("{Zeilenanfang}", "{Nr}. ")]).text,
            "1. a\n2. b"
        );
    }

    #[test]
    fn skips_rows_that_are_off_or_empty() {
        let result = run(
            "aaa",
            &[
                Rule {
                    enabled: false,
                    ..rule("a", "b")
                },
                rule("", "x"),
            ],
        );
        assert_eq!(result.text, "aaa");
        assert_eq!(result.counts, [None, None]);
    }

    #[test]
    fn keeps_the_language_word_characters_for_later_rows() {
        let rules = [
            rule("b", "c"),
            rule("x", "y"),
            Rule {
                whole_word: true,
                ..rule("a", "b")
            },
        ];
        assert_eq!(run_rules("a-b a", &rules, &[0..5], "-").text, "a-c b");
    }

    #[test]
    fn stays_inside_the_given_ranges_even_as_earlier_rows_change_their_length() {
        // Only "a a" in the middle is in range; the first row makes it longer.
        let result = run_rules(
            "a [a a] a",
            &[rule("a", "xx"), rule("xx", "y")],
            &[3..6],
            "",
        );
        assert_eq!(result.text, "a [y y] a");
    }

    #[test]
    fn reports_unusable_patterns_instead_of_failing() {
        assert!(rule_errors(&[
            Rule {
                regex: true,
                ..rule("(", "")
            },
            rule("(", "")
        ])[0]
            .is_some());
        assert_eq!(rule_errors(&[rule("(", "")]), [None]);
    }

    #[test]
    fn previews_counts_across_documents() {
        let rules = [rule("example.com", "example.org")];
        let runs: Vec<RuleRun> = ["host example.com", "example.com example.com", "none"]
            .iter()
            .map(|text| run(text, &rules))
            .collect();
        let preview = preview_rules(rules.len(), &runs);
        assert_eq!(
            (preview.total, preview.docs, preview.counts),
            (3, 2, vec![Some(3)])
        );
    }

    fn sample() -> Vec<Rule> {
        vec![
            Rule {
                case_sensitive: true,
                ..rule("a,\"b\"", "line\nbreak")
            },
            Rule {
                enabled: false,
                regex: true,
                whole_word: true,
                ..rule("x", "")
            },
        ]
    }

    #[test]
    fn round_trips_through_json_and_csv() {
        let rules = sample();
        assert_eq!(parse_rules(&rules_to_json(&rules)), Ok(rules.clone()));
        assert_eq!(parse_rules(&rules_to_csv(&rules)), Ok(rules));
    }

    #[test]
    fn writes_json_fields_in_the_typescript_order() {
        assert!(
            rules_to_json(&[rule("a", "b")]).contains("\"enabled\": true,\n    \"find\": \"a\"")
        );
    }

    #[test]
    fn reads_notepad_plus_plus_multireplace_column_names() {
        let csv = "Selected,Find,Replace,WholeWord,MatchCase,Regex\n1,foo,bar,0,1,0\n";
        assert_eq!(
            parse_rules(csv),
            Ok(vec![Rule {
                case_sensitive: true,
                ..rule("foo", "bar")
            }])
        );
    }

    #[test]
    fn parses_quoted_csv_fields() {
        assert_eq!(
            parse_csv("a,\"b,\"\"c\"\"\"\r\n\"x\ny\",z"),
            [["a", "b,\"c\""], ["x\ny", "z"]]
        );
    }

    #[test]
    fn refuses_files_that_hold_no_rows() {
        assert!(parse_rules("{ \"rules\": 3 }").is_err());
        assert!(parse_rules("name,value\n1,2").is_err());
        assert!(parse_rules("[oops").is_err());
    }
}
