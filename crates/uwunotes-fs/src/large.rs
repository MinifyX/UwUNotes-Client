//! Large files: logs and dumps that are too big for the editor.
//!
//! Nothing here holds the file in memory. Opening one builds a sparse index —
//! the byte offset of every 1024th line start — a slice at a time, so the page
//! can show the first screen while the rest is still being counted and tell the
//! user how far it got. The page then asks for the handful of lines it shows,
//! and searching walks the file on disk.
//!
//! The same "index a bit more" call also follows a growing log (`tail -f`):
//! bytes past the indexed end are simply counted next time. A file that got
//! shorter was truncated or rotated, and is counted again from the start.
//!
//! What this module deliberately does not do: write. A large file is read-only.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use encoding_rs::{Encoding, UTF_8};
use serde::{Deserialize, Serialize};

use crate::encoding;
use crate::error::{FsError, FsResult};
use crate::listing::display_path;
use crate::read::{is_regular_file, stamp_from_metadata, FileStamp};

/// One checkpoint per this many lines. 50 million lines cost 400 KB of index.
const LINES_PER_CHECKPOINT: u64 = 1024;
/// How much one [`LargeFile::index_more`] call reads: a fraction of a second on
/// a disk, so progress reaches the page often.
const INDEX_STEP: u64 = 64 * 1024 * 1024;
/// How much of the start is looked at to guess the encoding.
const SNIFF_BYTES: usize = 64 * 1024;
/// A line on screen is cut here. A minified dump on one line would otherwise
/// send fifty megabytes for one row.
pub const MAX_LINE_BYTES: usize = 16 * 1024;
/// A line is searched up to here; past it the rest of the line is skipped.
const MAX_SEARCH_LINE_BYTES: usize = 4 * 1024 * 1024;

/// The index of one large file. Cheap to clone, so a long search can work on a
/// copy while the live one keeps counting a growing log.
#[derive(Debug, Clone)]
pub struct LargeFile {
    path: PathBuf,
    encoding: &'static Encoding,
    /// The encoding could not be read line by line (UTF-16); shown as UTF-8.
    lossy: bool,
    /// Where line `n * LINES_PER_CHECKPOINT` starts.
    checkpoints: Vec<u64>,
    newlines: u64,
    /// Bytes counted so far.
    indexed: u64,
    /// Where the line after the last counted newline starts.
    last_line_start: u64,
    stamp: FileStamp,
}

/// What the page knows about a large file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeInfo {
    pub path: String,
    pub encoding: String,
    pub lossy: bool,
    /// Lines counted so far; the file may have more while `complete` is false.
    pub lines: u64,
    pub indexed: u64,
    pub complete: bool,
    pub stamp: FileStamp,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeLine {
    pub text: String,
    /// The line went on past [`MAX_LINE_BYTES`].
    pub cut: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeQuery {
    pub text: String,
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
}

/// A match. Columns count UTF-16 units, which is what the page's strings index by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeHit {
    pub line: u64,
    pub start: usize,
    pub end: usize,
    /// The search went past the end (or the start) and came round again.
    pub wrapped: bool,
}

impl LargeFile {
    /// Opens the file and guesses its encoding. Nothing is counted yet.
    pub fn open(path: &Path) -> FsResult<Self> {
        let (mut file, metadata) = open_regular(path)?;
        let mut head = Vec::with_capacity(SNIFF_BYTES);
        (&mut file)
            .take(SNIFF_BYTES as u64)
            .read_to_end(&mut head)
            .map_err(|error| FsError::from_io(&error, path))?;
        // Cut at the last line end, so a character split by the sniff window
        // does not make valid UTF-8 look like a legacy code page.
        let sniff = match head.iter().rposition(|byte| *byte == b'\n') {
            Some(end) if head.len() as u64 == SNIFF_BYTES as u64 => &head[..=end],
            _ => &head[..],
        };
        let detected = encoding::detect(sniff);
        let bom = encoding::bom_encoding(&head).map_or(0, |(_, length)| length as u64);
        // shortcut: UTF-16 is split on `\n` bytes like everything else, so it is
        // shown as lossy UTF-8; teach the line splitter two-byte units if a
        // large UTF-16 log ever turns up.
        let (encoding, lossy) = if detected.encoding.is_ascii_compatible() {
            (detected.encoding, false)
        } else {
            (UTF_8, true)
        };
        Ok(Self {
            path: path.to_path_buf(),
            encoding,
            lossy,
            checkpoints: vec![bom],
            newlines: 0,
            indexed: bom,
            last_line_start: bom,
            stamp: stamp_from_metadata(&metadata),
        })
    }

    /// Counts up to [`INDEX_STEP`] more bytes. Called until `complete`, and
    /// after that again whenever the page wants to know whether the log grew.
    pub fn index_more(&mut self) -> FsResult<LargeInfo> {
        let (mut file, metadata) = open_regular(&self.path)?;
        let size = metadata.len();
        if size < self.indexed {
            // Truncated or rotated: the old offsets point into a different file.
            *self = Self::open(&self.path)?;
            return self.index_more();
        }
        self.stamp = stamp_from_metadata(&metadata);

        let end = size.min(self.indexed + INDEX_STEP);
        file.seek(SeekFrom::Start(self.indexed))
            .map_err(|error| FsError::from_io(&error, &self.path))?;
        let mut reader = BufReader::with_capacity(1024 * 1024, file.take(end - self.indexed));
        loop {
            let buffer = reader
                .fill_buf()
                .map_err(|error| FsError::from_io(&error, &self.path))?;
            if buffer.is_empty() {
                break;
            }
            for newline in memchr::memchr_iter(b'\n', buffer) {
                self.newlines += 1;
                self.last_line_start = self.indexed + newline as u64 + 1;
                if self.newlines.is_multiple_of(LINES_PER_CHECKPOINT) {
                    self.checkpoints.push(self.last_line_start);
                }
            }
            let length = buffer.len();
            self.indexed += length as u64;
            reader.consume(length);
        }
        Ok(self.info())
    }

    pub fn info(&self) -> LargeInfo {
        LargeInfo {
            path: display_path(&self.path),
            encoding: self.encoding.name().to_owned(),
            lossy: self.lossy,
            lines: self.lines(),
            indexed: self.indexed,
            complete: self.indexed >= self.stamp.size,
            stamp: self.stamp,
        }
    }

    /// Lines counted so far, the unfinished last one included.
    pub fn lines(&self) -> u64 {
        self.newlines + u64::from(self.indexed > self.last_line_start)
    }

    /// Up to `count` lines from `first`, within what has been counted.
    pub fn read_lines(&self, first: u64, count: usize) -> FsResult<Vec<LargeLine>> {
        let mut cursor = self.cursor_at(first)?;
        let mut lines = Vec::with_capacity(count);
        while lines.len() < count {
            let Some((bytes, cut)) = cursor.next_line(MAX_LINE_BYTES)? else {
                break;
            };
            lines.push(LargeLine {
                text: self.decode(&bytes),
                cut,
            });
        }
        Ok(lines)
    }

    /// The next match after (or, `backward`, before) column `column` of line
    /// `line`, going round the end once. `None` when there is none at all or
    /// `cancelled` was set.
    pub fn find(
        &self,
        query: &LargeQuery,
        line: u64,
        column: usize,
        backward: bool,
        cancelled: &AtomicBool,
    ) -> FsResult<Option<LargeHit>> {
        let pattern = build_pattern(query)?;
        let total = self.lines();
        if total == 0 {
            return Ok(None);
        }
        let line = line.min(total - 1);
        if backward {
            if let Some(hit) = self.find_backward(&pattern, 0, line, Some(column), cancelled)? {
                return Ok(Some(hit));
            }
            let hit = self.find_backward(&pattern, line, total - 1, None, cancelled)?;
            Ok(hit.map(|hit| LargeHit {
                wrapped: true,
                ..hit
            }))
        } else {
            if let Some(hit) = self.find_forward(&pattern, line, total, Some(column), cancelled)? {
                return Ok(Some(hit));
            }
            let hit = self.find_forward(&pattern, 0, line + 1, None, cancelled)?;
            Ok(hit.map(|hit| LargeHit {
                wrapped: true,
                ..hit
            }))
        }
    }

    /// The first match in lines `from..to`; on line `from` only at or after `column`.
    fn find_forward(
        &self,
        pattern: &regex::Regex,
        from: u64,
        to: u64,
        column: Option<usize>,
        cancelled: &AtomicBool,
    ) -> FsResult<Option<LargeHit>> {
        let mut cursor = self.cursor_at(from)?;
        for number in from..to {
            if number % LINES_PER_CHECKPOINT == 0 && cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let Some((bytes, _)) = cursor.next_line(MAX_SEARCH_LINE_BYTES)? else {
                break;
            };
            let text = self.decode(&bytes);
            let skip = if number == from {
                column.unwrap_or(0)
            } else {
                0
            };
            let found = pattern
                .find_iter(&text)
                .map(|found| span(&text, found))
                .find(|(start, _)| *start >= skip);
            if let Some((start, end)) = found {
                return Ok(Some(hit(number, start, end)));
            }
        }
        Ok(None)
    }

    /// The last match in lines `from..=to`; on line `to` only before `column`.
    /// Walks the checkpoint blocks backwards, each one forwards.
    fn find_backward(
        &self,
        pattern: &regex::Regex,
        from: u64,
        to: u64,
        column: Option<usize>,
        cancelled: &AtomicBool,
    ) -> FsResult<Option<LargeHit>> {
        let mut block = to / LINES_PER_CHECKPOINT;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let start = (block * LINES_PER_CHECKPOINT).max(from);
            let stop = ((block + 1) * LINES_PER_CHECKPOINT - 1).min(to);
            let mut cursor = self.cursor_at(start)?;
            let mut last = None;
            for number in start..=stop {
                let Some((bytes, _)) = cursor.next_line(MAX_SEARCH_LINE_BYTES)? else {
                    break;
                };
                let text = self.decode(&bytes);
                let limit = if number == to { column } else { None };
                let found = pattern
                    .find_iter(&text)
                    .map(|found| span(&text, found))
                    .filter(|(start, _)| limit.is_none_or(|limit| *start < limit))
                    .last();
                if let Some((start, end)) = found {
                    last = Some(hit(number, start, end));
                }
            }
            if last.is_some() {
                return Ok(last);
            }
            if start <= from || block == 0 {
                return Ok(None);
            }
            block -= 1;
        }
    }

    fn cursor_at(&self, line: u64) -> FsResult<Cursor<'_>> {
        let checkpoint = (line / LINES_PER_CHECKPOINT) as usize;
        let start = self
            .checkpoints
            .get(checkpoint)
            .copied()
            .unwrap_or(self.indexed);
        let (mut file, _) = open_regular(&self.path)?;
        file.seek(SeekFrom::Start(start))
            .map_err(|error| FsError::from_io(&error, &self.path))?;
        let mut cursor = Cursor {
            path: &self.path,
            reader: BufReader::with_capacity(256 * 1024, file),
            position: start,
            end: self.indexed,
        };
        for _ in 0..line % LINES_PER_CHECKPOINT {
            if cursor.next_line(0)?.is_none() {
                break;
            }
        }
        Ok(cursor)
    }

    fn decode(&self, bytes: &[u8]) -> String {
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        self.encoding
            .decode_without_bom_handling(bytes)
            .0
            .into_owned()
    }
}

/// Reads lines forward from an offset, never past what has been counted.
struct Cursor<'a> {
    path: &'a Path,
    reader: BufReader<File>,
    position: u64,
    end: u64,
}

impl Cursor<'_> {
    /// The next line without its `\n`, keeping at most `keep` bytes of it, and
    /// whether it was longer. `None` at the end.
    fn next_line(&mut self, keep: usize) -> FsResult<Option<(Vec<u8>, bool)>> {
        if self.position >= self.end {
            return Ok(None);
        }
        let mut line = Vec::new();
        let mut cut = false;
        loop {
            let buffer = self
                .reader
                .fill_buf()
                .map_err(|error| FsError::from_io(&error, self.path))?;
            let left = (self.end - self.position) as usize;
            let buffer = &buffer[..buffer.len().min(left)];
            if buffer.is_empty() {
                return Ok(Some((line, cut)));
            }
            let (taken, done) = match memchr::memchr(b'\n', buffer) {
                Some(newline) => (newline, true),
                None => (buffer.len(), false),
            };
            let room = keep.saturating_sub(line.len());
            line.extend_from_slice(&buffer[..taken.min(room)]);
            cut |= taken > room;
            let consumed = taken + usize::from(done);
            self.reader.consume(consumed);
            self.position += consumed as u64;
            if done {
                return Ok(Some((line, cut)));
            }
        }
    }
}

fn open_regular(path: &Path) -> FsResult<(File, std::fs::Metadata)> {
    let file = File::open(path).map_err(|error| FsError::from_io(&error, path))?;
    let metadata = file
        .metadata()
        .map_err(|error| FsError::from_io(&error, path))?;
    if metadata.is_dir() {
        return Err(FsError::IsDirectory {
            path: path.to_path_buf(),
        });
    }
    if !is_regular_file(&file) {
        return Err(FsError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    Ok((file, metadata))
}

fn build_pattern(query: &LargeQuery) -> FsResult<regex::Regex> {
    let body = if query.regex {
        query.text.clone()
    } else {
        regex::escape(&query.text)
    };
    let body = if query.whole_word {
        format!(r"\b(?:{body})\b")
    } else {
        body
    };
    regex::RegexBuilder::new(&body)
        .case_insensitive(!query.case_sensitive)
        .size_limit(1 << 22)
        .build()
        .map_err(|error| FsError::InvalidRegex {
            message: error.to_string(),
        })
}

/// A match's byte range as UTF-16 columns.
fn span(text: &str, found: regex::Match<'_>) -> (usize, usize) {
    let start = text[..found.start()].encode_utf16().count();
    (start, start + found.as_str().encode_utf16().count())
}

fn hit(line: u64, start: usize, end: usize) -> LargeHit {
    LargeHit {
        line,
        start,
        end,
        wrapped: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indexed(content: &[u8]) -> (tempfile::TempDir, LargeFile) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.log");
        std::fs::write(&path, content).unwrap();
        let mut file = LargeFile::open(&path).unwrap();
        while !file.index_more().unwrap().complete {}
        (dir, file)
    }

    fn query(text: &str) -> LargeQuery {
        LargeQuery {
            text: text.into(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
        }
    }

    fn numbered(lines: u64) -> Vec<u8> {
        (0..lines)
            .map(|n| format!("line {n}\r\n"))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn counts_and_reads_lines_across_checkpoints() {
        let (_dir, file) = indexed(&numbered(5000));
        assert_eq!(file.lines(), 5000);
        let lines = file.read_lines(2047, 3).unwrap();
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["line 2047", "line 2048", "line 2049"]);
        assert!(file.read_lines(4999, 10).unwrap().len() == 1);
    }

    #[test]
    fn unfinished_last_line_counts_and_long_lines_are_cut() {
        let mut content = b"a\n".to_vec();
        content.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES + 10));
        let (_dir, file) = indexed(&content);
        assert_eq!(file.lines(), 2);
        let last = &file.read_lines(1, 1).unwrap()[0];
        assert!(last.cut);
        assert_eq!(last.text.len(), MAX_LINE_BYTES);
    }

    #[test]
    fn finds_forward_backward_and_wraps() {
        let (_dir, file) = indexed(&numbered(3000));
        let stop = AtomicBool::new(false);
        let q = query("line 2500");
        let hit = file.find(&q, 10, 0, false, &stop).unwrap().unwrap();
        assert_eq!(
            (hit.line, hit.start, hit.end, hit.wrapped),
            (2500, 0, 9, false)
        );
        let wrapped = file.find(&q, 2600, 0, false, &stop).unwrap().unwrap();
        assert!(wrapped.wrapped && wrapped.line == 2500);
        let back = file
            .find(&query("line 12"), 1300, 0, true, &stop)
            .unwrap()
            .unwrap();
        assert_eq!(back.line, 1299);
        let none = file.find(&query("nope"), 0, 0, false, &stop).unwrap();
        assert!(none.is_none());
    }

    #[test]
    fn regex_case_and_utf16_columns() {
        let (_dir, file) = indexed("ä ERROR 42\nok\n".as_bytes());
        let stop = AtomicBool::new(false);
        let q = LargeQuery {
            text: r"error \d+".into(),
            regex: true,
            case_sensitive: false,
            whole_word: false,
        };
        let hit = file.find(&q, 0, 0, false, &stop).unwrap().unwrap();
        assert_eq!((hit.start, hit.end), (2, 10));
        let bad = LargeQuery {
            text: "(".into(),
            ..q
        };
        assert!(matches!(
            file.find(&bad, 0, 0, false, &stop),
            Err(FsError::InvalidRegex { .. })
        ));
    }

    #[test]
    fn follows_a_growing_log_and_restarts_after_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.log");
        std::fs::write(&path, "one\ntwo\n").unwrap();
        let mut file = LargeFile::open(&path).unwrap();
        assert_eq!(file.index_more().unwrap().lines, 2);
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        assert_eq!(file.index_more().unwrap().lines, 3);
        std::fs::write(&path, "new\n").unwrap();
        assert_eq!(file.index_more().unwrap().lines, 1);
        assert_eq!(file.read_lines(0, 5).unwrap()[0].text, "new");
    }

    #[test]
    fn legacy_encoding_is_decoded() {
        let mut content = b"Gr\xfc\xdfe\n".repeat(50);
        content.extend_from_slice(b"Stra\xdfe\n");
        let (_dir, file) = indexed(&content);
        assert_eq!(file.read_lines(50, 1).unwrap()[0].text, "Straße");
    }
}
