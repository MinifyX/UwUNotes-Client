//! XML pretty-printing on tokens, not on a DOM.
//!
//! A DOM round trip rewrites what it does not care about: attribute quotes,
//! entity spellings, the order of namespace declarations, the XML declaration.
//! Splitting the text into tags and text and only re-indenting between them
//! keeps every byte of a tag as it was. Text that is not just whitespace stays
//! where it is, so `<a>text</a>` stays on one line.

use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Open,
    Close,
    Empty,
    Other,
    Text,
}

/// Comments, CDATA, doctype and PIs first, so a `>` inside them does not end a tag.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<![^>]*>|<\?[\s\S]*?\?>|</[^>]+>|<(?:"[^"]*"|'[^']*'|[^'">])+>|[^<]+"#,
    )
    .expect("valid pattern")
});

fn tokenize(text: &str) -> Vec<(Kind, &str)> {
    TOKEN
        .find_iter(text)
        .map(|found| {
            let value = found.as_str();
            let kind = if !value.starts_with('<') {
                Kind::Text
            } else if value.starts_with("</") {
                Kind::Close
            } else if value.starts_with("<!") || value.starts_with("<?") {
                Kind::Other
            } else if value.ends_with("/>") {
                Kind::Empty
            } else {
                Kind::Open
            };
            (kind, value)
        })
        .collect()
}

/// `indent` empty = minify: whitespace-only text between tags is dropped.
pub fn format_xml(text: &str, indent: &str) -> String {
    let tokens: Vec<_> = tokenize(text)
        .into_iter()
        .filter(|(kind, value)| *kind != Kind::Text || !value.trim().is_empty())
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut depth: usize = 0;
    let line = |out: &mut String, depth: usize, value: &str| {
        if !indent.is_empty() && !out.is_empty() {
            out.push('\n');
            out.push_str(&indent.repeat(depth));
        }
        out.push_str(value);
    };

    let mut index = 0;
    while let Some(&(kind, value)) = tokens.get(index) {
        let next = tokens.get(index + 1).copied();
        let after = tokens.get(index + 2).copied();
        match (kind, next, after) {
            // `<name>text</name>` stays one line.
            (Kind::Open, Some((Kind::Text, inner)), Some((Kind::Close, close))) => {
                line(&mut out, depth, &format!("{value}{}{close}", inner.trim()));
                index += 2;
            }
            (Kind::Open, Some((Kind::Close, close)), _) => {
                line(&mut out, depth, &format!("{value}{close}"));
                index += 1;
            }
            (Kind::Close, ..) => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth, value);
            }
            (Kind::Text, ..) => line(&mut out, depth, value.trim()),
            _ => {
                line(&mut out, depth, value);
                if kind == Kind::Open {
                    depth += 1;
                }
            }
        }
        index += 1;
    }
    out
}

/// `None` when well-formed, otherwise the parser's complaint (English, from roxmltree).
pub fn xml_problem(text: &str) -> Option<String> {
    roxmltree::Document::parse(text)
        .err()
        .map(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_keeps_tags_byte_for_byte_and_short_text_inline() {
        let text = r#"<?xml version="1.0"?><root a='1' b="x > y"><item>one</item><empty/><!-- c > d --><list><x/></list><e></e></root>"#;
        assert_eq!(
            format_xml(text, "  "),
            "<?xml version=\"1.0\"?>\n<root a='1' b=\"x > y\">\n  <item>one</item>\n  <empty/>\n  <!-- c > d -->\n  <list>\n    <x/>\n  </list>\n  <e></e>\n</root>"
        );
        assert_eq!(format_xml(&format_xml(text, "  "), ""), text);
    }

    #[test]
    fn reports_xml_that_is_not_well_formed() {
        assert!(xml_problem("<a><b></a>").is_some());
        assert!(xml_problem("<a><b/></a>").is_none());
    }

    #[test]
    fn stray_close_tags_do_not_underflow() {
        assert_eq!(format_xml("</a></b><c/>", "  "), "</a>\n</b>\n<c/>");
    }
}
