//! Turning two byte pipes into text the page can show, and not too much of it.

use std::collections::VecDeque;

use serde::Serialize;

/// How much output is kept: the last five megabytes. A command that prints a
/// gigabyte has the tail on screen, which is where the error usually is.
pub const OUTPUT_LIMIT: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chunk {
    pub stream: Stream,
    pub text: String,
}

/// Decodes UTF-8 that arrives in pieces. A read can end in the middle of a
/// character; those bytes wait for the next read instead of becoming two
/// replacement characters. Anything that is not UTF-8 at all is replaced.
#[derive(Debug, Default)]
pub struct Utf8Carry {
    pending: Vec<u8>,
}

impl Utf8Carry {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let keep = match std::str::from_utf8(&self.pending) {
            Ok(_) => 0,
            // An incomplete sequence at the very end: hold it back.
            Err(error) if error.error_len().is_none() => self.pending.len() - error.valid_up_to(),
            Err(_) => incomplete_tail(&self.pending),
        };
        let tail = self.pending.split_off(self.pending.len() - keep);
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending = tail;
        text
    }

    /// Whatever is still held back, once the pipe is closed.
    pub fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

/// The length of a started-but-unfinished sequence at the end, if any.
fn incomplete_tail(bytes: &[u8]) -> usize {
    for back in 1..=3.min(bytes.len()) {
        let byte = bytes[bytes.len() - back];
        if byte & 0xC0 != 0x80 {
            let needed = match byte {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => return 0,
            };
            return if needed > back { back } else { 0 };
        }
    }
    0
}

/// Output waiting to be sent, capped at a byte budget. When it overflows the
/// oldest text goes and [`Tail::take`] reports that something was dropped.
#[derive(Debug)]
pub struct Tail {
    limit: usize,
    size: usize,
    chunks: VecDeque<Chunk>,
    dropped: bool,
}

impl Tail {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            size: 0,
            chunks: VecDeque::new(),
            dropped: false,
        }
    }

    pub fn push(&mut self, stream: Stream, text: &str) {
        if text.is_empty() {
            return;
        }
        self.size += text.len();
        match self.chunks.back_mut() {
            Some(last) if last.stream == stream => last.text.push_str(text),
            _ => self.chunks.push_back(Chunk {
                stream,
                text: text.to_owned(),
            }),
        }
        while self.size > self.limit {
            let excess = self.size - self.limit;
            let Some(first) = self.chunks.front_mut() else {
                break;
            };
            self.dropped = true;
            if first.text.len() <= excess {
                self.size -= first.text.len();
                self.chunks.pop_front();
            } else {
                let mut cut = excess;
                while !first.text.is_char_boundary(cut) {
                    cut += 1;
                }
                first.text.drain(..cut);
                self.size -= cut;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty() && !self.dropped
    }

    /// Everything waiting, and whether older output was dropped since the
    /// last take.
    pub fn take(&mut self) -> (Vec<Chunk>, bool) {
        self.size = 0;
        let dropped = std::mem::take(&mut self.dropped);
        (self.chunks.drain(..).collect(), dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_split_across_reads_arrives_whole() {
        let bytes = "Grüße €".as_bytes();
        let mut carry = Utf8Carry::default();
        let mut text = String::new();
        for byte in bytes {
            text.push_str(&carry.push(std::slice::from_ref(byte)));
        }
        text.push_str(&carry.finish());
        assert_eq!(text, "Grüße €");
    }

    #[test]
    fn invalid_bytes_are_replaced_but_a_split_tail_still_waits() {
        let mut carry = Utf8Carry::default();
        assert_eq!(carry.push(b"a\xFFb\xE2\x82"), "a\u{FFFD}b");
        assert_eq!(carry.push(b"\xAC"), "€");
        assert_eq!(carry.push(b"\xE2"), "");
        assert_eq!(carry.finish(), "\u{FFFD}");
    }

    #[test]
    fn the_tail_keeps_the_newest_text_and_says_it_dropped() {
        let mut tail = Tail::new(10);
        tail.push(Stream::Stdout, "12345");
        tail.push(Stream::Stdout, "6789");
        tail.push(Stream::Stderr, "abcdef");
        let (chunks, dropped) = tail.take();
        assert!(dropped);
        assert_eq!(
            chunks,
            vec![
                Chunk {
                    stream: Stream::Stdout,
                    text: "6789".into()
                },
                Chunk {
                    stream: Stream::Stderr,
                    text: "abcdef".into()
                },
            ]
        );
        assert!(tail.is_empty());
    }

    #[test]
    fn the_tail_never_cuts_inside_a_character() {
        let mut tail = Tail::new(3);
        tail.push(Stream::Stdout, "aäb");
        tail.push(Stream::Stdout, "c");
        let (chunks, _) = tail.take();
        assert_eq!(chunks[0].text, "bc");
    }
}
