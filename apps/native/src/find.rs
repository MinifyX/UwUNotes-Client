//! The search itself, without any window: what a query matches in a text, the
//! rows of the result list, the replacement of one match or all of them, and
//! the request that find in files sends to `uwunotes-search`.
//!
//! "Einfach" is the default: plain text, `{Zahl}` and the other blocks, and in
//! the replacement `{1}`, `{1+10}` and `{Nr}`. "Regex" is the second tab. Both
//! become a [`uwunotes_text::simple_pattern::Search`], so an open tab and a
//! file on disk are searched by the same engine.
//!
//! Offsets are byte offsets into the text, which is what the editor's selection
//! speaks as well.

use std::ops::Range;

use uwunotes_fs::SearchRequest;
use uwunotes_text::simple_pattern::{self, Search};

/// Find in files stops here: a list of more lines than this is not read by
/// anyone, and the walk would only keep the window busy.
pub const MAX_FILE_MATCHES: usize = 5_000;
/// Same limit as the Tauri version: bigger files are logs and dumps, which are
/// opened and searched as a tab instead.
pub const MAX_FILE_SIZE: u64 = 4_000_000;
/// A result row is one line of a list, not the whole line of a minified file.
const PREVIEW_CHARS: usize = 240;
/// How much of a long line stays in front of the match.
const PREVIEW_LEAD_CHARS: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// The second tab. Off: Einfach.
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl Query {
    /// `Ok(None)` while the field is empty, `Err` with a sentence for the user.
    pub fn compile(&self) -> Result<Option<Search>, String> {
        simple_pattern::compile_search(&self.text, self.regex, self.case_sensitive, self.whole_word)
    }

    /// The pattern read aloud ("Findet „Gi“, dann eine Zahl (1) …"), for an
    /// Einfach query that has blocks; plain text needs no explanation.
    pub fn describe(&self) -> Option<String> {
        (!self.regex && simple_pattern::has_blocks(&self.text)).then(|| simple_pattern::describe_simple(&self.text))
    }

    /// The request for find in files. Einfach blocks become the regular
    /// expression they stand for; a block that spans lines cannot work there,
    /// since files are searched line by line.
    pub fn files_request(&self, id: &str, root: &str, include: &str, exclude: &str) -> Result<SearchRequest, String> {
        let (query, regex) = if self.regex {
            (self.text.clone(), true)
        } else {
            match simple_pattern::compile_simple(&self.text)? {
                Some(compiled) if compiled.multiline => {
                    return Err("Zeilenumbruch und leere Zeile gehen nur in geöffneten Dateien, nicht in „In Dateien suchen“.".into())
                }
                Some(compiled) => (compiled.source, true),
                None => (self.text.clone(), false),
            }
        };
        Ok(SearchRequest {
            id: id.to_owned(),
            query,
            regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            root: root.to_owned(),
            include: include.to_owned(),
            exclude: exclude.to_owned(),
            respect_ignore_files: true,
            include_hidden: false,
            max_matches: MAX_FILE_MATCHES,
            max_file_size: MAX_FILE_SIZE,
        })
    }
}

/// Every match in `text`, in order. Empty matches count: `{Zeilenanfang}`
/// matches once per line, and replacing it with `{Nr}. ` numbers the lines.
pub fn find_all(text: &str, search: &Search) -> Vec<Range<usize>> {
    search
        .captures(text, 0, text.len(), "")
        .iter()
        .map(|caps| caps.get(0).expect("group 0 is the match").range())
        .collect()
}

/// The match to go to from `cursor`: the first that starts after it (or at it,
/// for a caret that is not on a match yet), the last before it going back.
/// Wraps around, as Notepad++ does with "Wrap around" on.
pub fn next_match(matches: &[Range<usize>], selection: &Range<usize>, backwards: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    if backwards {
        let before = matches.partition_point(|m| m.start < selection.start);
        Some(if before == 0 { matches.len() - 1 } else { before - 1 })
    } else {
        // A selection that is a match moves on; a bare caret takes the match
        // it stands at.
        let from = if selection.is_empty() { selection.start } else { selection.start + 1 };
        let ix = matches.partition_point(|m| m.start < from);
        Some(if ix == matches.len() { 0 } else { ix })
    }
}

/// One row of the result list: where, and the line with the match marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// 1-based.
    pub line: usize,
    /// 1-based, in characters.
    pub column: usize,
    /// Which match on this line it is, from 0: going back to a hit searches the
    /// line again, so a hit survives edits elsewhere in the file.
    pub ordinal: usize,
    pub preview: String,
    /// Byte range of the match in `preview`.
    pub mark: Range<usize>,
}

/// The rows for `matches` in `text`, the line numbers counted once.
pub fn hits(text: &str, matches: &[Range<usize>]) -> Vec<Hit> {
    let mut hits = Vec::with_capacity(matches.len());
    let mut line = 1;
    let mut line_start = 0;
    let mut scanned = 0;
    let mut previous_line = 0;
    let mut ordinal = 0;
    for range in matches {
        for (offset, _) in text[scanned..range.start].match_indices('\n') {
            line += 1;
            line_start = scanned + offset + 1;
        }
        scanned = range.start;
        ordinal = if line == previous_line { ordinal + 1 } else { 0 };
        previous_line = line;
        let line_end = text[line_start..].find('\n').map_or(text.len(), |at| line_start + at);
        let line_text = text[line_start..line_end].trim_end_matches('\r');
        let start = range.start - line_start;
        // A match across a line break is shown up to the end of its first line.
        let end = (range.end - line_start).min(line_text.len()).max(start.min(line_text.len()));
        let (preview, mark) = preview(line_text, start.min(line_text.len())..end);
        hits.push(Hit { line, column: line_text[..start.min(line_text.len())].chars().count() + 1, ordinal, preview, mark });
    }
    hits
}

/// `line` cut to a list row around `mark`, tabs as spaces, the mark moved along.
pub fn preview(line: &str, mark: Range<usize>) -> (String, Range<usize>) {
    let lead_start = line[..mark.start]
        .char_indices()
        .rev()
        .nth(PREVIEW_LEAD_CHARS - 1)
        .map_or(0, |(at, _)| at);
    let mut out = String::new();
    if lead_start > 0 {
        out.push('…');
    }
    let shift = out.len() as isize - lead_start as isize;
    let mut end = line.len();
    for (count, (at, _)) in line[lead_start..].char_indices().enumerate() {
        if count == PREVIEW_CHARS {
            end = lead_start + at;
            break;
        }
    }
    out.push_str(&line[lead_start..end]);
    if end < line.len() {
        out.push('…');
    }
    let clamp = |at: usize| ((at as isize + shift).max(0) as usize).min(out.len());
    let mark = clamp(mark.start)..clamp(mark.end.min(end));
    // Tabs are one character either way, so the mark stays where it was.
    (out.replace('\t', " "), mark)
}

/// Byte range of match `ordinal` on line `line` (1-based) of `text`, or the
/// start of the line when the line no longer has that many: the text changed
/// since the search, and the line is the best there is.
pub fn locate(text: &str, search: Option<&Search>, line: usize, ordinal: usize) -> Range<usize> {
    let mut start = 0;
    for _ in 1..line {
        match text[start..].find('\n') {
            Some(at) => start += at + 1,
            None => return text.len()..text.len(),
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
    search
        .and_then(|search| search.captures(text, start, end, "").into_iter().nth(ordinal))
        .map_or(start..start, |caps| caps.get(0).expect("group 0 is the match").range())
}

/// What the match at `range` turns into; `index` counts for `{Nr}`. `None`
/// when `range` is not a match (any more).
pub fn replacement_for(text: &str, search: &Search, range: &Range<usize>, template: &str, index: usize, preserve_case: bool) -> Option<String> {
    let caps = search.captures(text, range.start, text.len(), "").into_iter().next()?;
    (caps.get(0)?.range() == *range).then(|| search.expand(template, &caps, index, preserve_case))
}

/// Every match replaced, `{Nr}` counting from the first. Returns the new text
/// and how many were replaced.
pub fn replace_all(text: &str, search: &Search, template: &str, preserve_case: bool) -> (String, usize) {
    let all = search.captures(text, 0, text.len(), "");
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (index, caps) in all.iter().enumerate() {
        let whole = caps.get(0).expect("group 0 is the match");
        out.push_str(&text[at..whole.start()]);
        out.push_str(&search.expand(template, caps, index, preserve_case));
        at = whole.end();
    }
    out.push_str(&text[at..]);
    (out, all.len())
}

/// The preview under the replace field: the first match at or after `from`
/// and what it would become, both cut to one short line.
pub fn replace_preview(text: &str, search: &Search, template: &str, from: usize, preserve_case: bool) -> Option<(String, String)> {
    let all = search.captures(text, 0, text.len(), "");
    let index = all.iter().position(|caps| caps.get(0).unwrap().start() >= from).unwrap_or(0);
    let caps = all.get(index)?;
    let short = |s: &str| {
        let s = s.replace('\n', "⏎").replace('\t', "→");
        if s.chars().count() > 60 {
            format!("{}…", s.chars().take(60).collect::<String>())
        } else {
            s
        }
    };
    Some((short(&caps[0]), short(&search.expand(template, caps, index, preserve_case))))
}

/// The text of a UTF-16 range of `preview`: `uwunotes-fs` measures in UTF-16
/// units, a leftover of the web version.
pub fn utf16_to_bytes(preview: &str, start: usize, end: usize) -> Range<usize> {
    let mut units = 0;
    let (mut from, mut to) = (preview.len(), preview.len());
    for (at, c) in preview.char_indices() {
        if units == start {
            from = at;
        }
        if units == end {
            to = at;
            break;
        }
        units += c.len_utf16();
    }
    from.min(to)..to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn einfach(text: &str) -> Search {
        Query { text: text.into(), ..Default::default() }.compile().unwrap().unwrap()
    }

    #[test]
    fn plain_text_is_not_a_regex() {
        let text = "a.b axb a.b";
        assert_eq!(find_all(text, &einfach("a.b")), vec![0..3, 8..11]);
    }

    #[test]
    fn blocks_capture_and_the_replacement_calculates() {
        let text = "GigabitEthernet1/0/7\nGigabitEthernet2/0/10";
        let search = einfach("GigabitEthernet{Zahl}/0/{Zahl}");
        assert_eq!(find_all(text, &search).len(), 2);
        let (out, count) = replace_all(text, &search, "Gi{1}/0/{2+10} #{Nr}", false);
        assert_eq!(count, 2);
        assert_eq!(out, "Gi1/0/17 #1\nGi2/0/20 #2");
    }

    #[test]
    fn regex_is_the_second_tab() {
        let query = Query { text: r"\d+".into(), regex: true, ..Default::default() };
        let search = query.compile().unwrap().unwrap();
        assert_eq!(find_all("a1 b22", &search), vec![1..2, 4..6]);
        assert_eq!(replace_all("a1 b22", &search, "<$&>", false).0, "a<1> b<22>");
    }

    #[test]
    fn a_broken_regex_says_so() {
        let query = Query { text: "(".into(), regex: true, ..Default::default() };
        assert!(query.compile().unwrap_err().contains("regulärer Ausdruck"));
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let matches = vec![2..4, 10..12, 20..22];
        assert_eq!(next_match(&matches, &(0..0), false), Some(0));
        assert_eq!(next_match(&matches, &(2..2), false), Some(0));
        assert_eq!(next_match(&matches, &(2..4), false), Some(1));
        assert_eq!(next_match(&matches, &(20..22), false), Some(0));
        assert_eq!(next_match(&matches, &(10..12), true), Some(0));
        assert_eq!(next_match(&matches, &(2..4), true), Some(2));
        assert_eq!(next_match(&[], &(0..0), false), None);
    }

    #[test]
    fn hits_count_lines_and_matches_per_line() {
        let text = "eins zwei\r\nzwei zwei\n\n  zwei";
        let search = einfach("zwei");
        let rows = hits(text, &find_all(text, &search));
        let shape: Vec<_> = rows.iter().map(|h| (h.line, h.column, h.ordinal)).collect();
        assert_eq!(shape, vec![(1, 6, 0), (2, 1, 0), (2, 6, 1), (4, 3, 0)]);
        assert_eq!(&rows[0].preview[rows[0].mark.clone()], "zwei");
        assert_eq!(rows[1].preview, "zwei zwei");
    }

    #[test]
    fn locate_finds_the_same_match_again() {
        let text = "x\nab ab ab\ny";
        let search = einfach("ab");
        assert_eq!(locate(text, Some(&search), 2, 2), 8..10);
        // Gone since: the start of the line.
        assert_eq!(locate(text, Some(&search), 3, 0), 11..11);
        assert_eq!(locate(text, None, 2, 0), 2..2);
        assert_eq!(locate(text, None, 9, 0), text.len()..text.len());
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let line = format!("{}MATCH{}", "a".repeat(500), "b".repeat(500));
        let (preview, mark) = preview(&line, 500..505);
        assert_eq!(&preview[mark], "MATCH");
        assert!(preview.starts_with('…') && preview.ends_with('…'));
        assert!(preview.chars().count() <= PREVIEW_CHARS + 2);
    }

    #[test]
    fn umlauts_keep_their_marks() {
        let text = "Größe groß: groß";
        let search = einfach("groß");
        let rows = hits(text, &find_all(text, &search));
        assert_eq!(rows.len(), 2);
        assert_eq!(&rows[1].preview[rows[1].mark.clone()], "groß");
        assert_eq!((rows[0].column, rows[1].column), (7, 13));
    }

    #[test]
    fn the_preview_shows_what_a_match_becomes() {
        let text = "Port 1\nPort 2";
        let search = einfach("Port {Zahl}");
        assert_eq!(replace_preview(text, &search, "Gi{1+10}", 3, false), Some(("Port 2".into(), "Gi12".into())));
    }

    #[test]
    fn replacing_one_checks_it_is_still_a_match() {
        let text = "a1 a2";
        let search = einfach("a{Zahl}");
        assert_eq!(replacement_for(text, &search, &(3..5), "b{1}", 0, false).as_deref(), Some("b2"));
        assert_eq!(replacement_for(text, &search, &(2..5), "b{1}", 0, false), None);
    }

    #[test]
    fn files_get_blocks_as_a_regex_and_refuse_line_breaks() {
        let query = Query { text: "Vlan{Zahl}".into(), ..Default::default() };
        let request = query.files_request("x", "C:/", "", "").unwrap();
        assert!(request.regex);
        let plain = Query { text: "a.b".into(), ..Default::default() }.files_request("x", "C:/", "", "").unwrap();
        assert!(!plain.regex);
        let multi = Query { text: "a{Zeilenumbruch}b".into(), ..Default::default() };
        assert!(multi.files_request("x", "C:/", "", "").is_err());
    }

    #[test]
    fn utf16_offsets_become_bytes() {
        assert_eq!(utf16_to_bytes("äb😀c", 1, 2), 2..3);
        assert_eq!(utf16_to_bytes("äb😀c", 2, 4), 3..7);
        assert_eq!(utf16_to_bytes("ab", 1, 2), 1..2);
    }
}
