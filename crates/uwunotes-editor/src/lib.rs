//! The editor of native UwUNotes.
//!
//! Most of the editing — the rope, cursors, undo, Alt-click cursors, block
//! selection with the mouse, folding, tree-sitter colouring — comes from the
//! gpui-component editor. This crate adds what Notepad++ users expect on top:
//!
//! - [`cisco`]: a Cisco IOS grammar, so configs get colours and fold by section,
//! - [`select`]: "select next / all occurrences" for multi-editing,
//! - [`column`]: block (column) selection from the keyboard,
//! - [`large`]: a line cache for the read-only large-file view,
//!
//! all as plain Rust, tested without a window. The `gpui` feature wires them into
//! the GPUI editor ([`view`]): actions, key bindings, languages, the large-file view.

pub mod cisco;
pub mod column;
pub mod large;
pub mod select;
#[cfg(feature = "gpui")]
pub mod view;

use std::path::Path;

/// The language name to give the editor for a file. Plain extensions go through
/// as they are, because gpui-component maps them itself (`rs` → Rust); Cisco
/// configs are recognised by extension or by `looks_like_cisco`, which the app
/// gets from `uwunotes_text::detect_cisco_ios` for the file's first lines.
pub fn language_for(path: Option<&Path>, looks_like_cisco: bool) -> String {
    let extension = path
        .and_then(|path| path.extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    match extension {
        Some(extension) if cisco::EXTENSIONS.contains(&extension.as_str()) => cisco::NAME.into(),
        _ if looks_like_cisco => cisco::NAME.into(),
        Some(extension) => extension,
        None => "text".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_by_extension_and_content() {
        assert_eq!(language_for(Some(Path::new("a/R1.IOS")), false), "cisco");
        assert_eq!(language_for(Some(Path::new("sw01.txt")), true), "cisco");
        assert_eq!(language_for(Some(Path::new("main.rs")), false), "rs");
        assert_eq!(language_for(None, false), "text");
    }
}
