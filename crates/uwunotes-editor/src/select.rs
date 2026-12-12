//! "Select next occurrence" and "select all occurrences": the multi-editing
//! that Notepad++ calls Multi-select Next / Multi-select All.
//!
//! Selections are byte ranges into the text, in the order the editor keeps
//! them; the last one is the newest. Both functions return the whole new list,
//! which the view hands to `EditorState::set_selections`.

use std::ops::Range;

/// The next step of "select next occurrence":
///
/// - the newest selection is a bare cursor: it grows to the word around it,
/// - otherwise the next match of the newest selection's text after it is
///   added, going round the end once and skipping matches already selected.
///
/// With nothing left to add the list comes back unchanged.
pub fn select_next(text: &str, selections: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = selections.to_vec();
    let Some(newest) = out.last().cloned() else {
        return out;
    };
    if newest.is_empty() {
        let word = word_at(text, newest.start);
        if !word.is_empty() {
            *out.last_mut().unwrap() = word;
        }
        return out;
    }
    let needle = &text[newest.clone()];
    let after = text[newest.end..]
        .match_indices(needle)
        .map(|(at, _)| newest.end + at);
    let before = text[..newest.end].match_indices(needle).map(|(at, _)| at);
    let next = after
        .chain(before)
        .map(|start| start..start + needle.len())
        .find(|candidate| !out.iter().any(|taken| overlaps(taken, candidate)));
    if let Some(next) = next {
        out.push(next);
    }
    out
}

/// Every match of the newest selection's text (the word at the cursor, if it
/// is a bare cursor), in text order. The newest selection stays the last one,
/// so the view keeps scrolling to where the user was.
pub fn select_all(text: &str, selections: &[Range<usize>]) -> Vec<Range<usize>> {
    let Some(mut newest) = selections.last().cloned() else {
        return Vec::new();
    };
    if newest.is_empty() {
        newest = word_at(text, newest.start);
        if newest.is_empty() {
            return selections.to_vec();
        }
    }
    let needle = &text[newest.clone()];
    let mut out: Vec<Range<usize>> = text
        .match_indices(needle)
        .map(|(at, _)| at..at + needle.len())
        .filter(|found| *found != newest)
        .collect();
    out.push(newest);
    out
}

/// The word around `offset`: letters, digits and `_`, like a double-click. An
/// empty range at `offset` when there is none.
pub fn word_at(text: &str, offset: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let offset = floor_char_boundary(text, offset);
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(offset, |(at, _)| at);
    let end = text[offset..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(at, _)| offset + at);
    start..end
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "foo bar foo baz foo";

    #[test]
    fn cursor_grows_to_word_then_adds_matches_round_the_end() {
        let s = select_next(TEXT, &[9..9]);
        assert_eq!(s, vec![8..11]);
        let s = select_next(TEXT, &s);
        assert_eq!(s, vec![8..11, 16..19]);
        let s = select_next(TEXT, &s);
        assert_eq!(s, vec![8..11, 16..19, 0..3]);
        // All taken: nothing changes.
        assert_eq!(select_next(TEXT, &s), s);
    }

    #[test]
    fn select_all_keeps_newest_last() {
        assert_eq!(select_all(TEXT, &[9..9]), vec![0..3, 16..19, 8..11]);
        assert_eq!(select_all(TEXT, &[4..7]), vec![4..7]);
    }

    #[test]
    fn no_word_at_cursor_changes_nothing() {
        assert_eq!(select_next("a  b", &[2..2]), vec![2..2]);
        assert_eq!(select_all("a  b", &[2..2]), vec![2..2]);
        assert_eq!(select_next("", &[]), Vec::<Range<usize>>::new());
    }

    #[test]
    fn words_are_unicode_and_offsets_stay_on_boundaries() {
        let text = "grüße grüße";
        assert_eq!(word_at(text, 3), 0..7);
        assert_eq!(select_next(text, &[0..7]), vec![0..7, 8..15]);
    }
}
