//! Column (block) selection from the keyboard: Alt+Shift+arrows in Notepad++.
//!
//! The GPUI editor already draws a block with Alt+drag; this is the keyboard
//! half. The view keeps a [`Block`] while the keys are held and turns it into
//! one selection per line with [`Block::ranges`]; typing then edits every line
//! at once through the editor's ordinary multi-cursor editing.
//!
//! Columns count characters. shortcut: a tab counts as one column, so a block
//! over tab-indented lines is ragged; measure with the tab size if that bites.

use std::ops::Range;

/// A line and a character column in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

/// A block from the corner where it started to the corner that moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub anchor: Point,
    pub head: Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
}

impl Block {
    /// A block that starts as a bare cursor at `offset`.
    pub fn at(text: &str, offset: usize) -> Self {
        let point = point_of(text, offset);
        Self {
            anchor: point,
            head: point,
        }
    }

    /// Moves the head one step. It may go past the end of a short line (the
    /// block keeps its width there) but not above the first line or below the
    /// last.
    pub fn step(mut self, text: &str, step: Step) -> Self {
        let last_line = text.split('\n').count() - 1;
        let head = &mut self.head;
        match step {
            Step::Up => head.line = head.line.saturating_sub(1),
            Step::Down => head.line = (head.line + 1).min(last_line),
            Step::Left => head.column = head.column.saturating_sub(1),
            Step::Right => head.column += 1,
        }
        self
    }

    /// One selection per line, top to bottom, each cut to its line's length.
    /// A line shorter than the block's left edge gets a cursor at its end, so
    /// typing still reaches it.
    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let (top, bottom) = order(self.anchor.line, self.head.line);
        let (left, right) = order(self.anchor.column, self.head.column);
        lines(text)
            .skip(top)
            .take(bottom - top + 1)
            .map(|(start, line)| {
                let at = |column: usize| {
                    start
                        + line
                            .char_indices()
                            .nth(column)
                            .map_or(line.len(), |(byte, _)| byte)
                };
                at(left)..at(right)
            })
            .collect()
    }
}

/// The line and character column of a byte offset.
pub fn point_of(text: &str, offset: usize) -> Point {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    Point {
        line: before.matches('\n').count(),
        column: before[line_start..].chars().count(),
    }
}

/// Each line's start offset and its text without the line break.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    text.split('\n').map(move |line| {
        let at = start;
        start += line.len() + 1;
        (at, line.strip_suffix('\r').unwrap_or(line))
    })
}

fn order(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "alpha\r\nbe\ngamma ü\n";

    #[test]
    fn block_down_and_right_cuts_short_lines() {
        let mut block = Block::at(TEXT, 1);
        for step in [
            Step::Down,
            Step::Down,
            Step::Right,
            Step::Right,
            Step::Right,
        ] {
            block = block.step(TEXT, step);
        }
        // "lph" on line 0, "e" on line 1 (it ends at column 2), "amm" on line 2.
        let ranges = block.ranges(TEXT);
        let picked: Vec<&str> = ranges.iter().map(|r| &TEXT[r.clone()]).collect();
        assert_eq!(picked, ["lph", "e", "amm"]);
    }

    #[test]
    fn short_line_left_of_block_gets_cursor_at_end() {
        let block = Block {
            anchor: Point { line: 0, column: 4 },
            head: Point { line: 1, column: 5 },
        };
        assert_eq!(block.ranges(TEXT), vec![4..5, 9..9]);
    }

    #[test]
    fn stops_at_first_and_last_line_and_counts_chars() {
        let block = Block::at(TEXT, 0)
            .step(TEXT, Step::Up)
            .step(TEXT, Step::Left);
        assert_eq!(block.head, Point { line: 0, column: 0 });
        let mut block = Block::at(TEXT, 0);
        for _ in 0..9 {
            block = block.step(TEXT, Step::Down);
        }
        assert_eq!(block.head.line, 3);
        assert_eq!(point_of(TEXT, TEXT.len() - 1), Point { line: 2, column: 7 });
    }
}
