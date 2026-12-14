//! The Cisco IOS grammar: tree-sitter parser compiled from grammar/cisco, plus
//! the highlight query. Nesting by indentation becomes `section` nodes, which
//! the editor turns into fold ranges like any other tree-sitter syntax.

use tree_sitter_language::LanguageFn;

extern "C" {
    fn tree_sitter_cisco() -> *const ();
}

/// Name the editor registers the grammar under.
pub const NAME: &str = "cisco";

/// The parser, as tree-sitter wants it.
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_cisco) };

pub const HIGHLIGHTS: &str = include_str!("../queries/cisco/highlights.scm");

pub fn language() -> tree_sitter::Language {
    LANGUAGE.into()
}

/// File extensions that are Cisco configs by name alone. `.cfg`, `.conf` and
/// `.txt` are too common for that: the app asks `uwunotes_text::detect_cisco_ios`
/// about their content and passes the answer to [`crate::language_for`].
pub const EXTENSIONS: &[&str] = &["ios", "cisco", "nxos"];

#[cfg(test)]
mod tests {
    use super::*;
    use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator};

    const CONFIG: &str = include_str!("../tests/fixtures/router.ios");

    fn parse(text: &str) -> tree_sitter::Tree {
        let mut parser = Parser::new();
        parser.set_language(&language()).unwrap();
        parser.parse(text, None).unwrap()
    }

    #[test]
    fn parses_a_config_without_errors() {
        let tree = parse(CONFIG);
        let root = tree.root_node();
        assert!(!root.has_error(), "{}", root.to_sexp());
    }

    #[test]
    fn sections_nest_by_indentation() {
        let tree = parse(CONFIG);
        let sexp = tree.root_node().to_sexp();
        // interface: one section with the sub-interface name as an interface token.
        assert!(
            sexp.contains("(section (command (word) (interface))"),
            "{sexp}"
        );
        // router bgp → address-family → network: three levels.
        assert!(
            sexp.contains("(section1 (command (word) (word)) (command"),
            "{sexp}"
        );
        assert!(sexp.contains("(negation)"), "{sexp}");
    }

    #[test]
    fn tokens_are_classified() {
        let tree = parse(CONFIG);
        let kinds = |needle: &str| {
            let at = CONFIG.find(needle).unwrap();
            tree.root_node()
                .descendant_for_byte_range(at, at + needle.len())
                .unwrap()
                .kind()
        };
        assert_eq!(kinds("192.0.2.10"), "ipv4");
        assert_eq!(kinds("2001:db8::1/64"), "ipv6");
        assert_eq!(kinds("0011.2233.4455"), "mac");
        assert_eq!(kinds("Gi1/0/1"), "interface");
        assert_eq!(kinds("65000"), "number");
        assert_eq!(kinds("100M"), "word");
        assert_eq!(kinds("notify"), "word");
        assert_eq!(kinds("\"core\""), "string");
    }

    #[test]
    fn highlight_query_compiles_and_colours() {
        let query = Query::new(&language(), HIGHLIGHTS).unwrap();
        let tree = parse(CONFIG);
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), CONFIG.as_bytes());
        let mut seen = std::collections::HashSet::new();
        while let Some(m) = matches.next() {
            for capture in m.captures() {
                seen.insert(query.capture_names()[capture.index as usize]);
            }
        }
        for name in [
            "comment", "title", "keyword", "number", "type", "string", "function",
        ] {
            assert!(seen.contains(name), "no @{name} in {seen:?}");
        }
    }

    #[test]
    fn missing_final_newline_and_crlf_still_parse() {
        let tree = parse("interface Lo0\r\n ip address 192.0.2.1 255.255.255.255\r\n!\r\nend");
        assert_eq!(tree.root_node().child(0).unwrap().kind(), "section");
    }
}
