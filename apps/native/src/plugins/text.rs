//! The plugins' own text helpers, without any UI: where a selection's lines
//! start and end, the smallest edit between two texts, the rows of a block
//! selection, a hex row, the patch the compare view shows, and which words the
//! spell checker looks at. Everything that formats, converts or replaces is in
//! `uwunotes-text`, shared with the Tauri app.

use std::ops::Range;

/// `range` grown to whole lines: from the start of its first line to the end
/// of its last (without that line's line break). A selection that ends right
/// after a line break does not take the next line along.
pub fn line_span(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let mut end = range.end.max(range.start);
    if end > range.start && text[..end].ends_with('\n') {
        end -= 1;
    }
    let end = text[end..].find('\n').map_or(text.len(), |at| end + at);
    start..end.max(start)
}

/// The part of `old` that has to change to make it `new`, and what goes there:
/// common start and end are left alone, so the undo step, the cursor and the
/// scroll position only notice what really changed.
pub fn minimal_edit<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((at, _), _)| at);
    // Snap to a char boundary both texts share (the zip above stops on one in `old`).
    let mut prefix = prefix.min(new.len());
    while !new.is_char_boundary(prefix) || !old.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
    let suffix = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    (prefix..old.len() - suffix, &new[prefix..new.len() - suffix])
}

/// Byte offset of every line start in `text`.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
}

/// From the start of line irst to the end of line last (without its line break).
fn lines_between(text: &str, starts: &[usize], first: usize, last: usize) -> Range<usize> {
    let end = starts.get(last + 1).map_or(text.len(), |next| next - 1);
    starts[first]..end
}

fn line_of(starts: &[usize], offset: usize) -> usize {
    starts.partition_point(|&start| start <= offset) - 1
}

/// Character column of `offset` in its line.
fn column_of(text: &str, starts: &[usize], offset: usize) -> usize {
    text[starts[line_of(starts, offset)]..offset].chars().count()
}

/// Byte offset of character column `column` in the line starting at `start`,
/// or the line's end when it is shorter.
fn offset_at_column(text: &str, start: usize, column: usize) -> usize {
    let line = &text[start..text[start..].find('\n').map_or(text.len(), |at| start + at)];
    line.char_indices().nth(column).map_or(start + line.len(), |(at, _)| start + at)
}

/// The rows a block selection covers: the byte span of those whole lines,
/// and for each line the text inside the block. Several selections (the
/// editor's column mode) give one key each; a single selection over several
/// lines is read as the rectangle between its two corners, which is what a
/// block selection looks like when the editor has no column mode. `None` for a
/// selection on one line or none at all.
pub fn block_rows(text: &str, selections: &[Range<usize>]) -> Option<(Range<usize>, Vec<String>)> {
    let starts = line_starts(text);
    if selections.len() > 1 {
        let first = line_of(&starts, selections.iter().map(|s| s.start).min()?);
        let last = line_of(&starts, selections.iter().map(|s| s.end).max()?);
        let mut keys = vec![String::new(); last - first + 1];
        for selection in selections {
            keys[line_of(&starts, selection.start) - first] = text[selection.clone()].to_owned();
        }
        return Some((lines_between(text, &starts, first, last), keys));
    }
    let selection = selections.first()?;
    let (first, last) = (line_of(&starts, selection.start), line_of(&starts, selection.end));
    if first == last {
        return None;
    }
    let (a, b) = (column_of(text, &starts, selection.start), column_of(text, &starts, selection.end));
    let (left, right) = (a.min(b), a.max(b));
    let keys = (first..=last)
        .map(|line| {
            let from = offset_at_column(text, starts[line], left);
            let to = offset_at_column(text, starts[line], right);
            text[from..to].to_owned()
        })
        .collect();
    Some((lines_between(text, &starts, first, last), keys))
}

/// Where a number goes for each row of a block selection: one place per
/// selection in column mode, else the left edge of the rectangle on every line
/// the selection touches. In order from the top.
pub fn block_insert_points(text: &str, selections: &[Range<usize>]) -> Vec<Range<usize>> {
    if selections.len() > 1 {
        let mut points = selections.to_vec();
        points.sort_by_key(|s| s.start);
        return points;
    }
    let Some(selection) = selections.first() else { return Vec::new() };
    let starts = line_starts(text);
    let (first, last) = (line_of(&starts, selection.start), line_of(&starts, selection.end));
    let column = column_of(text, &starts, selection.start).min(column_of(text, &starts, selection.end));
    (first..=last)
        .map(|line| {
            let at = offset_at_column(text, starts[line], column);
            at..at
        })
        .collect()
}

/// Replaces each range (sorted, not overlapping) with its text.
pub fn replace_ranges(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, insert) in edits {
        out.push_str(&text[at..range.start]);
        out.push_str(insert);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// One row of the hex view: offset, sixteen bytes in two groups, the
/// printable ASCII of them.
pub fn hex_row(offset: u64, bytes: &[u8]) -> (String, String, String) {
    let mut hex = String::with_capacity(16 * 3 + 1);
    for ix in 0..16 {
        if ix == 8 {
            hex.push(' ');
        }
        match bytes.get(ix) {
            Some(byte) => hex.push_str(&format!("{byte:02X} ")),
            None => hex.push_str("   "),
        }
    }
    let ascii = bytes.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '·' }).collect();
    (format!("{offset:08X}"), hex.trim_end().to_owned(), ascii)
}

/// A unified patch from `old` to `new`, the form the compare view reads.
/// `None` when they are the same.
pub fn unified_patch(old: &str, new: &str, old_name: &str, new_name: &str) -> Option<String> {
    let diff = similar::TextDiff::from_lines(old, new);
    if diff.ratio() == 1.0 && old == new {
        return None;
    }
    let mut patch = diff.unified_diff();
    let patch = patch.context_radius(3).missing_newline_hint(false).header(old_name, new_name).to_string();
    (!patch.trim().is_empty()).then_some(patch)
}

/// How many separate places differ.
pub fn change_count(old: &str, new: &str) -> usize {
    similar::TextDiff::from_lines(old, new).grouped_ops(0).len()
}

// ---- spelling -------------------------------------------------------------

/// The words in `text` the spell checker should look at, as byte ranges.
/// Skips what a checker only gets wrong: anything in a chunk with a digit,
/// `_`, `@`, a slash or a dot inside a word (URLs, paths, mail addresses,
/// versions, `z.B.`), single letters, ALL-CAPS and camelCase names. The same
/// rules as the Tauri app's `spell-words.ts`.
pub fn words_in(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut chunk_start = None;
    for (at, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        match (c.is_whitespace(), chunk_start) {
            (false, None) => chunk_start = Some(at),
            (true, Some(start)) => {
                chunk_words(text, start..at, &mut words);
                chunk_start = None;
            }
            _ => {}
        }
    }
    words
}

fn not_prose(chunk: &str) -> bool {
    let mut previous_dot = false;
    for c in chunk.chars() {
        if c.is_ascii_digit() || matches!(c, '_' | '@' | '\\' | '/') {
            return true;
        }
        if previous_dot && c.is_alphabetic() {
            return true;
        }
        previous_dot = c == '.';
    }
    false
}

fn is_mark(c: char) -> bool {
    // Combining marks: enough of \p{M} for the scripts the dictionaries cover.
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

fn chunk_words(text: &str, chunk: Range<usize>, words: &mut Vec<Range<usize>>) {
    let piece = &text[chunk.clone()];
    if not_prose(piece) {
        return;
    }
    let chars: Vec<(usize, char)> = piece.char_indices().collect();
    let mut ix = 0;
    while ix < chars.len() {
        if !chars[ix].1.is_alphabetic() {
            ix += 1;
            continue;
        }
        let start = ix;
        let mut end = ix + 1;
        loop {
            while end < chars.len() && (chars[end].1.is_alphabetic() || is_mark(chars[end].1)) {
                end += 1;
            }
            // An apostrophe between letters belongs to the word: don't, geht's.
            if end + 1 < chars.len() && matches!(chars[end].1, '\'' | '’') && chars[end + 1].1.is_alphabetic() {
                end += 1;
                continue;
            }
            break;
        }
        let from = chunk.start + chars[start].0;
        let to = chunk.start + chars.get(end).map_or(piece.len(), |(at, _)| *at);
        let word = &text[from..to];
        let mut letters = word.chars();
        letters.next();
        let short = word.chars().count() < 2;
        if !short && !letters.any(char::is_uppercase) {
            words.push(from..to);
        }
        ix = end;
    }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// Whether `word` is a German compound of known words, `Rechtschreibprüfung`
/// as `Recht` + `schreib` + `Prüfung`: the dictionary's own compounding
/// misses many of them, and German without compounds is mostly red.
///
/// shortcut: any split into known parts of 3+ letters passes, so a typo that
/// happens to split into words does too (as in the Tauri app).
pub fn is_compound(word: &str, correct: &dyn Fn(&str) -> bool) -> bool {
    fn walk(word: &[char], correct: &dyn Fn(&str) -> bool, depth: usize) -> bool {
        if depth > 4 || word.len() < if depth > 0 { 3 } else { 6 } {
            return false;
        }
        let known = |part: &[char]| {
            let part: String = part.iter().collect();
            correct(&part) || (depth > 0 && correct(&capitalize(&part)))
        };
        if depth > 0 && known(word) {
            return true;
        }
        (3..=word.len().saturating_sub(3)).any(|cut| known(&word[..cut]) && walk(&word[cut..], correct, depth + 1))
    }
    let chars: Vec<char> = word.chars().collect();
    walk(&chars, correct, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_grows_to_whole_lines() {
        let text = "eins\nzwei\ndrei";
        assert_eq!(&text[line_span(text, 6..7)], "zwei");
        assert_eq!(&text[line_span(text, 2..7)], "eins\nzwei");
        // Ending right after a line break does not take the next line.
        assert_eq!(&text[line_span(text, 0..5)], "eins");
        assert_eq!(&text[line_span(text, 0..0)], "eins");
    }

    #[test]
    fn the_edit_is_only_what_changed() {
        assert_eq!(minimal_edit("a b c", "a X c"), (2..3, "X"));
        assert_eq!(minimal_edit("abc", "abc"), (3..3, ""));
        assert_eq!(minimal_edit("{\"a\":1}", "{\n  \"a\": 1\n}"), (1..6, "\n  \"a\": 1\n"));
        // Never splits a character.
        let (range, insert) = minimal_edit("Grüße", "Größe");
        assert_eq!(replace_ranges("Grüße", &[(range, insert.to_owned())]), "Größe");
        let (range, insert) = minimal_edit("äa", "öa");
        assert_eq!(replace_ranges("äa", &[(range, insert.to_owned())]), "öa");
    }

    #[test]
    fn a_rectangle_reads_one_key_per_line() {
        let text = "b 2 x\na 10 y\nc 1 z";
        // From column 2 on line 1 to column 4 on line 3.
        let start = 2;
        let end = text.rfind('z').unwrap();
        let (span, keys) = block_rows(text, &[start..end]).unwrap();
        assert_eq!(&text[span], text);
        assert_eq!(keys, ["2 ", "10", "1 "]);
        assert!(block_rows(text, &[0..3]).is_none());
    }

    #[test]
    fn column_mode_selections_are_keys_too() {
        let text = "x 3\ny 1\nz 2";
        let selections = [2..3, 6..7, 10..11];
        let (span, keys) = block_rows(text, &selections).unwrap();
        assert_eq!(&text[span], text);
        assert_eq!(keys, ["3", "1", "2"]);
        assert_eq!(block_insert_points(text, &[1..9]), [1..1, 5..5, 9..9]);
    }

    #[test]
    fn hex_rows_pad_the_last_line() {
        let (offset, hex, ascii) = hex_row(16, b"Hi\n");
        assert_eq!(offset, "00000010");
        assert_eq!(hex, "48 69 0A");
        assert_eq!(ascii, "Hi·");
        let (_, hex, _) = hex_row(0, &[0; 16]);
        assert_eq!(hex.len(), 16 * 3);
    }

    #[test]
    fn the_patch_names_both_sides() {
        assert!(unified_patch("a\n", "a\n", "x", "y").is_none());
        let patch = unified_patch("a\nb\n", "a\nc\n", "Datei", "Tab").unwrap();
        assert!(patch.starts_with("--- Datei\n+++ Tab\n@@"));
        assert!(patch.contains("-b\n+c\n"));
        assert_eq!(change_count("a\nb\nc\nd\n", "x\nb\nc\ny\n"), 2);
    }

    #[test]
    fn only_prose_is_spell_checked() {
        let text = "Ein Satz mit https://example.com, z.B. und camelCase, NATO, x, geht's v1.2";
        let words: Vec<&str> = words_in(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(words, ["Ein", "Satz", "mit", "und", "geht's"]);
        let text = "Straße füße";
        let words: Vec<&str> = words_in(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(words, ["Straße", "füße"]);
    }

    #[test]
    fn german_compounds_pass_by_their_parts() {
        let known = ["Recht", "schreiben", "schreib", "Prüfung", "Haus", "Tür"];
        let correct = |w: &str| known.contains(&w);
        assert!(is_compound("Rechtschreibprüfung", &correct));
        assert!(is_compound("Haustür", &correct));
        assert!(!is_compound("Hausxyz", &correct));
        assert!(!is_compound("Haus", &correct));
    }
}
