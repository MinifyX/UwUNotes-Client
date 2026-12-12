//! The editor's text logic without any UI: everything here takes text and
//! returns text (or a parse result), so the Tauri app and the native app run
//! the same code and one set of tests covers both.

pub mod cisco;
pub mod columns;
pub mod convert;
pub mod json;
pub mod multi_replace;
pub mod npp_import;
pub mod simple_pattern;
pub mod xml;
