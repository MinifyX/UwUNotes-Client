//! Plugins → Befehl ausführen: a shell command the user wrote, run in the
//! folder of the current file, with its output streamed back.
//!
//! It goes through the platform shell on purpose — `sh -c` on macOS and Linux,
//! `cmd /C` or PowerShell on Windows — because what the user types *is* a shell
//! command, pipes and all. What must never become shell syntax is what the
//! editor fills in for them: a file name or a selection. [`quote`] makes every
//! placeholder a single literal word for the shell it is going to.
//!
//! - [`quote`] — placeholders, and quoting them for `sh`, `cmd` and PowerShell
//! - [`output`] — UTF-8 across read boundaries, and a cap on what is kept
//! - [`process`] — starting the shell without a window, stopping it with
//!   everything it started
//!
//! What this crate deliberately does not do: decide which command to run or
//! keep a list of them. That is the page's, and it is the user's.

pub mod output;
pub mod process;
pub mod quote;

pub use output::{Chunk, Stream, Tail, Utf8Carry, OUTPUT_LIMIT};
pub use process::{run, Finished, Killer};
pub use quote::{expand, quote, Placeholders, QuoteError, Shell};
