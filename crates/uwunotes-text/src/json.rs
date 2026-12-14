//! JSON reformatting without a JSON library.
//!
//! A parse into numbers and maps loses things a text editor must keep: a
//! number like `12345678901234567890` comes back rounded, `1.0` as `1`, and
//! the second of two equal keys silently wins. This parser keeps every number
//! and string exactly as written and every key in order, so formatting a file
//! changes only its whitespace.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonNode {
    Object(Vec<(String, JsonNode)>),
    Array(Vec<JsonNode>),
    /// A string (with its quotes), number, `true`, `false` or `null`, exactly as written.
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// German, like the rest of the UI text; the app translates it.
    pub message: &'static str,
    /// Byte offset into the text where it went wrong.
    pub offset: usize,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (Byte {})", self.message, self.offset)
    }
}

impl std::error::Error for JsonError {}

/// Deep enough for anything real, shallow enough not to blow the stack.
const MAX_DEPTH: usize = 2_000;

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn fail<T>(&self, message: &'static str) -> Result<T, JsonError> {
        Err(JsonError {
            message,
            offset: self.pos,
        })
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip(&mut self) {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.pos += 1,
                _ if self.text[self.pos..].starts_with('\u{feff}') => self.pos += 3,
                _ => return,
            }
        }
    }

    /// A string token with its quotes, or `None` (position unchanged).
    fn string(&mut self) -> Option<&'a str> {
        let bytes = self.text.as_bytes();
        let start = self.pos;
        if bytes.get(start) != Some(&b'"') {
            return None;
        }
        let mut at = start + 1;
        loop {
            match *bytes.get(at)? {
                b'"' => break,
                b'\\' => {
                    at += 1;
                    match *bytes.get(at)? {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => at += 1,
                        b'u' => {
                            let hex = bytes.get(at + 1..at + 5)?;
                            if !hex.iter().all(u8::is_ascii_hexdigit) {
                                return None;
                            }
                            at += 5;
                        }
                        _ => return None,
                    }
                }
                0..=0x1f => return None,
                _ => at += 1,
            }
        }
        self.pos = at + 1;
        Some(&self.text[start..self.pos])
    }

    /// `-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?`, or `None` (position unchanged).
    fn number(&mut self) -> Option<&'a str> {
        let bytes = self.text.as_bytes();
        let start = self.pos;
        let digits = |at: usize| {
            bytes[at..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count()
        };
        let mut at = start;
        if bytes.get(at) == Some(&b'-') {
            at += 1;
        }
        match bytes.get(at) {
            Some(b'0') => at += 1,
            Some(b'1'..=b'9') => at += digits(at),
            _ => return None,
        }
        if bytes.get(at) == Some(&b'.') && digits(at + 1) > 0 {
            at += 1 + digits(at + 1);
        }
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
            let exponent = digits(at + 1 + sign);
            if exponent > 0 {
                at += 1 + sign + exponent;
            }
        }
        self.pos = at;
        Some(&self.text[start..at])
    }

    fn value(&mut self, depth: usize) -> Result<JsonNode, JsonError> {
        if depth > MAX_DEPTH {
            return self.fail("Zu tief verschachtelt");
        }
        self.skip();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                let mut entries = Vec::new();
                self.skip();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(JsonNode::Object(entries));
                }
                loop {
                    self.skip();
                    let Some(key) = self.string() else {
                        return self.fail("Schlüssel in Anführungszeichen erwartet");
                    };
                    self.skip();
                    if self.peek() != Some(b':') {
                        return self.fail("„:“ erwartet");
                    }
                    self.pos += 1;
                    entries.push((key.to_owned(), self.value(depth + 1)?));
                    self.skip();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(JsonNode::Object(entries));
                        }
                        _ => return self.fail("„,“ oder „}“ erwartet"),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(JsonNode::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.skip();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(JsonNode::Array(items));
                        }
                        _ => return self.fail("„,“ oder „]“ erwartet"),
                    }
                }
            }
            _ => {
                let rest = &self.text[self.pos..];
                if let Some(word) = ["true", "false", "null"]
                    .into_iter()
                    .find(|w| rest.starts_with(w))
                {
                    self.pos += word.len();
                    return Ok(JsonNode::Raw(word.to_owned()));
                }
                match self.string().or_else(|| self.number()) {
                    Some(raw) => Ok(JsonNode::Raw(raw.to_owned())),
                    None if rest.is_empty() => self.fail("Unerwartetes Ende"),
                    None => self.fail("Wert erwartet"),
                }
            }
        }
    }
}

pub fn parse_json(text: &str) -> Result<JsonNode, JsonError> {
    let mut parser = Parser { text, pos: 0 };
    let root = parser.value(0)?;
    parser.skip();
    if parser.pos < text.len() {
        return parser.fail("Text nach dem Ende des JSON");
    }
    Ok(root)
}

/// `indent` empty = everything on one line.
pub fn print_json(node: &JsonNode, indent: &str, sort_keys: bool) -> String {
    fn newline(out: &mut String, indent: &str, depth: usize) {
        if !indent.is_empty() {
            out.push('\n');
            out.push_str(&indent.repeat(depth));
        }
    }
    fn walk(out: &mut String, node: &JsonNode, indent: &str, sort_keys: bool, depth: usize) {
        let children: Vec<(Option<&str>, &JsonNode)> = match node {
            JsonNode::Raw(text) => {
                out.push_str(text);
                return;
            }
            JsonNode::Object(entries) => {
                let mut children: Vec<_> =
                    entries.iter().map(|(k, v)| (Some(k.as_str()), v)).collect();
                if sort_keys {
                    // Stable, so duplicate keys keep their order.
                    children.sort_by(|a, b| a.0.cmp(&b.0));
                }
                children
            }
            JsonNode::Array(items) => items.iter().map(|item| (None, item)).collect(),
        };
        let (open, close) = if matches!(node, JsonNode::Object(_)) {
            ('{', '}')
        } else {
            ('[', ']')
        };
        out.push(open);
        if children.is_empty() {
            out.push(close);
            return;
        }
        for (index, (key, child)) in children.into_iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            newline(out, indent, depth + 1);
            if let Some(key) = key {
                out.push_str(key);
                out.push_str(if indent.is_empty() { ":" } else { ": " });
            }
            walk(out, child, indent, sort_keys, depth + 1);
        }
        newline(out, indent, depth);
        out.push(close);
    }
    let mut out = String::new();
    walk(&mut out, node, indent, sort_keys, 0);
    out
}

/// Line and column (both from 1, column in characters) of a byte offset, for an error message.
pub fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
    let mut end = offset.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let before = &text[..end];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, column)
}

/// The text as a JSON string literal, quotes included (what `JSON.stringify` does).
pub fn escape_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The value of a JSON string literal; text without surrounding quotes is
/// treated as the inside of one. `None` when it is not a valid JSON string.
pub fn unescape_json_string(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let quoted = if trimmed.starts_with('"') {
        trimmed.to_owned()
    } else {
        format!("\"{text}\"")
    };
    let mut parser = Parser {
        text: &quoted,
        pos: 0,
    };
    let literal = parser.string()?;
    if parser.pos != quoted.len() {
        return None;
    }
    // Decoded as UTF-16 units, like JavaScript, so a surrogate pair written
    // as two `\u` escapes becomes one character; a lone one becomes U+FFFD.
    let inner = &literal[1..literal.len() - 1];
    let mut units: Vec<u16> = Vec::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        let unescaped = match c {
            '\\' => match chars.next()? {
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => {
                    // The parser already checked the four hex digits.
                    let hex = chars.as_str().get(..4)?;
                    units.push(u16::from_str_radix(hex, 16).ok()?);
                    chars = chars.as_str()[4..].chars();
                    continue;
                }
                other => other,
            },
            c => c,
        };
        units.extend(unescaped.encode_utf16(&mut [0; 2]).iter());
    }
    Some(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_numbers_and_strings_exactly_as_written() {
        let text = r#"{"big":12345678901234567890,"f":1.0,"e":1E+3,"s":"a\u00e4\n","n":null}"#;
        let pretty = print_json(&parse_json(text).unwrap(), "  ", false);
        assert_eq!(
            pretty,
            "{\n  \"big\": 12345678901234567890,\n  \"f\": 1.0,\n  \"e\": 1E+3,\n  \"s\": \"a\\u00e4\\n\",\n  \"n\": null\n}"
        );
        assert_eq!(print_json(&parse_json(&pretty).unwrap(), "", false), text);
    }

    #[test]
    fn keeps_duplicate_keys_and_sorts_on_request() {
        let node = parse_json(r#"{"b":1,"a":[],"b":2,"c":{}}"#).unwrap();
        assert_eq!(
            print_json(&node, "", false),
            r#"{"b":1,"a":[],"b":2,"c":{}}"#
        );
        assert_eq!(
            print_json(&node, "", true),
            r#"{"a":[],"b":1,"b":2,"c":{}}"#
        );
    }

    #[test]
    fn says_where_it_broke() {
        for (bad, offset) in [
            (r#"{"a":1,}"#, 7),
            ("[1 2]", 3),
            (r#"{"a":tru}"#, 5),
            ("", 0),
            ("{} x", 3),
        ] {
            assert_eq!(parse_json(bad).unwrap_err().offset, offset, "{bad}");
        }
        assert_eq!(line_and_column("{\n  \"ä\": x}", 9), (2, 7));
    }

    #[test]
    fn survives_deep_nesting_without_a_stack_overflow() {
        assert_eq!(
            parse_json(&"[".repeat(100_000)).unwrap_err().message,
            "Zu tief verschachtelt"
        );
    }

    #[test]
    fn escapes_and_unescapes_strings() {
        let text = "a \"b\"\n\tä\u{1}";
        let escaped = escape_json_string(text);
        assert_eq!(escaped, "\"a \\\"b\\\"\\n\\tä\\u0001\"");
        assert_eq!(unescape_json_string(&escaped).as_deref(), Some(text));
        assert_eq!(unescape_json_string(r"xä😀").as_deref(), Some("xä😀"));
        assert_eq!(unescape_json_string("\"unterminated"), None);
        assert_eq!(unescape_json_string(r"bad \q"), None);
    }
}
