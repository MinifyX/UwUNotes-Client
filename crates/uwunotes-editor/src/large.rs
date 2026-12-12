//! The large-file view's side of `uwunotes_fs::large`: when a file is one,
//! and a page cache so drawing a screen does not read the disk every frame.
//!
//! The view draws only the rows on screen (a uniform list). Each frame asks
//! [`LineCache::rows`] for them; a page around them is read once and kept
//! until the view scrolls out of it or the index grows (a followed log).

use std::ops::Range;

use uwunotes_fs::large::{LargeFile, LargeLine};
use uwunotes_fs::FsResult;

/// Settings default, as in the Tauri app: from 20 MB on a file opens read-only.
pub const DEFAULT_LARGE_FILE_MB: u64 = 20;

pub fn is_large(bytes: u64, large_file_mb: u64) -> bool {
    bytes >= large_file_mb * 1024 * 1024
}

/// Rows read around the requested ones, so scrolling a few lines stays in memory.
const PAGE: u64 = 512;

#[derive(Default)]
pub struct LineCache {
    first: u64,
    lines: Vec<LargeLine>,
    /// Lines the index had when the page was read; a page read while the
    /// file was still being counted may be short.
    known: u64,
}

impl LineCache {
    /// Rows `range` (cut to what the index knows), read from disk only when
    /// they are not in the cached page.
    pub fn rows(&mut self, file: &LargeFile, range: Range<u64>) -> FsResult<&[LargeLine]> {
        let total = file.lines();
        let range = range.start.min(total)..range.end.min(total);
        let cached = self.first..self.first + self.lines.len() as u64;
        let stale = self.known != total || range.start < cached.start || range.end > cached.end;
        if stale {
            let first = range.start.saturating_sub(PAGE / 2);
            let count = (range.end - first).max(PAGE) as usize;
            self.lines = file.read_lines(first, count)?;
            self.first = first;
            self.known = total;
        }
        let from = (range.start - self.first) as usize;
        let to = ((range.end - self.first) as usize).min(self.lines.len());
        Ok(&self.lines[from.min(to)..to])
    }

    /// Forget the page, e.g. after the file was truncated and counted anew.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// `uwunotes_fs::large::LargeHit` columns count UTF-16 units (the web page
/// indexed strings that way); the GPUI view needs byte offsets into the line.
pub fn utf16_to_byte(line: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, c) in line.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += c.len_utf16();
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn threshold() {
        assert!(!is_large(20 * 1024 * 1024 - 1, DEFAULT_LARGE_FILE_MB));
        assert!(is_large(20 * 1024 * 1024, DEFAULT_LARGE_FILE_MB));
    }

    #[test]
    fn utf16_columns_to_bytes() {
        assert_eq!(utf16_to_byte("a😀b", 3), 5);
        assert_eq!(utf16_to_byte("äb", 1), 2);
        assert_eq!(utf16_to_byte("ab", 9), 2);
    }

    #[test]
    fn cache_reads_pages_and_follows_growth() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.log");
        let mut out = std::fs::File::create(&path).unwrap();
        for n in 0..2000 {
            writeln!(out, "line {n}").unwrap();
        }
        out.flush().unwrap();

        let mut file = LargeFile::open(&path).unwrap();
        while !file.index_more().unwrap().complete {}
        let mut cache = LineCache::default();

        let rows = cache.rows(&file, 1000..1003).unwrap();
        assert_eq!(
            rows.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["line 1000", "line 1001", "line 1002"]
        );
        // Past the end is cut, not an error.
        assert_eq!(cache.rows(&file, 1998..2100).unwrap().len(), 2);

        writeln!(out, "line 2000").unwrap();
        out.flush().unwrap();
        file.index_more().unwrap();
        let rows = cache.rows(&file, 1999..2001).unwrap();
        assert_eq!(rows.last().unwrap().text, "line 2000");
    }
}
