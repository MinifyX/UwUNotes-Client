//! The integration tests, one binary for all of them: every test file is a
//! module here, so the crate and its dependencies are linked once.

#[path = "../support/file_server.rs"]
mod file_server;

mod files;
