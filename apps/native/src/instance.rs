//! One UwUNotes at a time: a second start hands its files to the first and ends.
//!
//! The first instance listens on a loopback port and writes the port and a
//! random token into a file only this user can read. A later start reads that
//! file, sends `{token, paths}` and waits for "ok" before it exits, so a file
//! is never lost between the two. Plain TCP instead of a named pipe or a Unix
//! socket: one code path on every system and nothing beyond `std`. The token
//! keeps other users on the same machine from opening files in this window.
//!
//! When anything here fails, the new start simply becomes a window of its own:
//! two windows are a nuisance, a start that hangs or quits is a bug.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const FILE: &str = "instance.json";
/// A message is a list of paths; a megabyte is thousands of them.
const MAX_MESSAGE: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Record {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    paths: Vec<PathBuf>,
}

/// Hands `paths` to a running instance and returns `true`, or starts listening
/// for later starts and returns `false`. Paths that arrive are sent to `inbox`.
pub fn claim(directory: &Path, paths: &[PathBuf], inbox: async_channel::Sender<Vec<PathBuf>>) -> bool {
    if let Some(record) = read_record(directory) {
        if forward(&record, paths).is_ok() {
            return true;
        }
    }
    if let Err(error) = listen(directory, inbox) {
        eprintln!("uwunotes: no single instance: {error}");
    }
    false
}

fn read_record(directory: &Path) -> Option<Record> {
    let text = std::fs::read_to_string(directory.join(FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn forward(record: &Record, paths: &[PathBuf]) -> std::io::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, record.port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(300))?;
    // A port left behind by a crash may now belong to some other program:
    // whatever it is will not answer "ok", and this start opens its own window.
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let message = Message { token: record.token.clone(), paths: paths.to_vec() };
    serde_json::to_writer(&mut stream, &message)?;
    stream.write_all(b"\n")?;
    let mut answer = String::new();
    BufReader::new(stream.take(16)).read_line(&mut answer)?;
    if answer.trim() == "ok" {
        Ok(())
    } else {
        Err(std::io::Error::other("the port belongs to something else"))
    }
}

fn listen(directory: &Path, inbox: async_channel::Sender<Vec<PathBuf>>) -> std::io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let record = Record { port: listener.local_addr()?.port(), token: token() };
    write_private(&directory.join(FILE), &serde_json::to_vec(&record)?)?;
    let token = record.token;
    std::thread::Builder::new().name("uwunotes-instance".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Some(paths) = receive(stream, &token) {
                if inbox.send_blocking(paths).is_err() {
                    return; // the window is gone
                }
            }
        }
    })?;
    Ok(())
}

fn receive(stream: TcpStream, token: &str) -> Option<Vec<PathBuf>> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_MESSAGE)).read_line(&mut line).ok()?;
    let message: Message = serde_json::from_str(&line).ok()?;
    if message.token != token {
        return None;
    }
    (&stream).write_all(b"ok\n").ok()?;
    Some(message.paths)
}

/// 128 bits from the operating system's random source: `RandomState` seeds its
/// keys from it, and every `RandomState` gets fresh ones.
fn token() -> String {
    let half = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", half(), half())
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // The data folder is readable by others on many Linux systems; the token
    // must not be. On Windows the folder under %APPDATA% is the user's alone.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_hands_its_files_to_the_first() {
        let directory = tempfile::tempdir().unwrap();
        let (sender, inbox) = async_channel::unbounded();
        assert!(!claim(directory.path(), &[], sender.clone()), "nobody is running yet");

        let files = vec![PathBuf::from("/notes/a.txt"), PathBuf::from("/notes/b.md")];
        assert!(claim(directory.path(), &files, sender), "the first one takes them");
        assert_eq!(inbox.recv_blocking().unwrap(), files);
    }

    #[test]
    fn a_wrong_token_is_ignored() {
        let directory = tempfile::tempdir().unwrap();
        let (sender, inbox) = async_channel::unbounded();
        claim(directory.path(), &[], sender);
        let mut record = read_record(directory.path()).unwrap();
        record.token = "guessed".into();
        assert!(forward(&record, &[PathBuf::from("/etc/passwd")]).is_err());
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn a_stale_record_starts_a_new_instance() {
        let directory = tempfile::tempdir().unwrap();
        // A port nothing listens on any more.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let stale = Record { port, token: "old".into() };
        write_private(&directory.path().join(FILE), &serde_json::to_vec(&stale).unwrap()).unwrap();
        let (sender, _inbox) = async_channel::unbounded();
        assert!(!claim(directory.path(), &[PathBuf::from("/a")], sender));
        assert_ne!(read_record(directory.path()).unwrap().token, "old");
    }
}
