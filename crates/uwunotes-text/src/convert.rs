//! "Umwandeln": URL encoding and HTML entities, there and back. Same results
//! as the browser functions the web version used (`encodeURIComponent`,
//! `decodeURIComponent`, a detached `<textarea>`).

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

/// Everything but what `encodeURIComponent` leaves alone: `A–Z a–z 0–9 - _ . ! ~ * ' ( )`.
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn url_encode(text: &str) -> String {
    utf8_percent_encode(text, URI_COMPONENT).to_string()
}

/// `+` counts as a space (form encoding). `None` when a `%` is not followed by
/// two hex digits or the bytes are not UTF-8, where the browser would throw.
pub fn url_decode(text: &str) -> Option<String> {
    let text = text.replace('+', " ");
    let bytes = text.as_bytes();
    let malformed = bytes.iter().enumerate().any(|(at, &byte)| {
        byte == b'%'
            && !bytes
                .get(at + 1..at + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    });
    if malformed {
        return None;
    }
    percent_decode_str(&text).decode_utf8().ok().map(Into::into)
}

pub fn html_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Every named HTML5 entity plus decimal and hex ones. Unknown names stay as written.
pub fn html_decode(text: &str) -> String {
    html_escape::decode_html_entities(text).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_round_trip_like_the_browser() {
        let text = "a b&c=ä/ü?x=1#!*'()~";
        assert_eq!(
            url_encode(text),
            "a%20b%26c%3D%C3%A4%2F%C3%BC%3Fx%3D1%23!*'()~"
        );
        assert_eq!(url_decode(&url_encode(text)).as_deref(), Some(text));
        assert_eq!(url_decode("a+b%20c").as_deref(), Some("a b c"));
        assert_eq!(url_decode("100%"), None);
        assert_eq!(url_decode("%zz"), None);
        assert_eq!(url_decode("%C3"), None);
    }

    #[test]
    fn html_entities_round_trip() {
        let text = r#"<img src=x onerror="alert(1)"> & 'q'"#;
        assert_eq!(html_decode(&html_encode(text)), text);
        assert_eq!(html_decode("&auml;&#x1F600;&lt;b&gt;"), "ä😀<b>");
    }
}
