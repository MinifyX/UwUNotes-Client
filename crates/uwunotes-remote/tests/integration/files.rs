//! Reading and saving whole documents against a real SSH server in this
//! process, serving a temporary folder over SFTP (as UwUSSH's own tests do).

use crate::file_server::FileServer;
use russh::keys::{Algorithm, HashAlg, PrivateKey};
use russh::server::{self, Auth, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use uwunotes_fs::Eol;
use uwunotes_remote::files::{self, RemoteStamp, RemoteWriteMeta};
use uwussh_core::{Elevation, FileSession, SessionManager, SshAuth, SshTarget};
use zeroize::Zeroizing;

const USER: &str = "uwu";
const PASSWORD: &str = "nyu";

struct TestServer {
    files: Arc<PathBuf>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl server::Server for TestServer {
    type Handler = Self;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        Self {
            files: Arc::clone(&self.files),
            channels: HashMap::new(),
        }
    }
}

impl server::Handler for TestServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == PASSWORD {
            Auth::Accept
        } else {
            Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            }
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match (name, self.channels.remove(&channel)) {
            ("sftp", Some(open)) => {
                session.channel_success(channel)?;
                let files = FileServer::new(PathBuf::clone(&self.files));
                russh_sftp::server::run(open.into_stream(), files).await;
            }
            _ => session.channel_failure(channel)?,
        }
        Ok(())
    }
}

/// A server with `/home/uwu` in a temporary folder, and an open file session.
struct Running {
    root: tempfile::TempDir,
    files: Arc<FileSession>,
    _manager: SessionManager,
}

impl Running {
    fn home(&self) -> PathBuf {
        self.root.path().join("home/uwu")
    }
}

async fn start() -> Running {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("home/uwu/conf.d")).unwrap();
    let host_key = PrivateKey::random(&mut rand_core_russh::rng(), Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut server = TestServer {
        files: Arc::new(root.path().to_path_buf()),
        channels: HashMap::new(),
    };
    tokio::spawn(async move {
        let _ = server.run_on_socket(config, &listener).await;
    });

    let manager = SessionManager::new();
    let target = SshTarget {
        address: "127.0.0.1".into(),
        port,
        username: USER.into(),
        auth: SshAuth::Password(Some(Zeroizing::new(PASSWORD.into()))),
        trusted_fingerprint: Some(
            host_key
                .public_key()
                .fingerprint(HashAlg::Sha256)
                .to_string(),
        ),
    };
    let (id, _) = manager
        .open_files("test", target, Elevation::User)
        .await
        .unwrap();
    let files = manager.files(id).unwrap();
    Running {
        root,
        files,
        _manager: manager,
    }
}

fn meta(path: &str, expected: Option<RemoteStamp>) -> RemoteWriteMeta {
    RemoteWriteMeta {
        host_id: uuid::Uuid::nil(),
        path: path.into(),
        sudo: false,
        encoding: "UTF-8".into(),
        bom: false,
        eol: Eol::Lf,
        expected,
        allow_unmappable: false,
    }
}

/// Nothing but the file itself in the folder: no temporary file left over.
fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reads_lists_and_refuses_what_is_no_document() {
    let server = start().await;
    std::fs::write(server.home().join("hosts"), "192.0.2.1 db.test\r\n").unwrap();
    let (cp1252, _, _) = encoding_rs::WINDOWS_1252
        .encode("Grüße aus der Datei, die schon älter ist und Umlaute hat: äöü ÄÖÜ ß.\n");
    std::fs::write(server.home().join("alt.txt"), &cp1252).unwrap();

    let listing = files::list(&server.files, "").await.unwrap();
    assert_eq!(listing.path, "/home/uwu");
    let names: Vec<_> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["conf.d", "alt.txt", "hosts"], "folders first");

    let loaded = files::read(&server.files, "/home/uwu/conf.d/../hosts", None)
        .await
        .unwrap();
    assert_eq!(loaded.file.path, "/home/uwu/hosts", "the canonical path");
    assert_eq!(loaded.file.text, "192.0.2.1 db.test\n");
    assert_eq!(loaded.file.eol, Eol::Crlf);
    assert_eq!(loaded.remote.size, 19);
    assert_eq!(loaded.remote.sha256.len(), 64);

    let alt = files::read(&server.files, "alt.txt", None).await.unwrap();
    assert_eq!(alt.file.encoding, "windows-1252");
    assert!(alt.file.text.starts_with("Grüße"));

    let dir = files::read(&server.files, "/home/uwu/conf.d", None)
        .await
        .unwrap_err();
    assert_eq!(dir.kind, "isDirectory");
    let gone = files::read(&server.files, "/home/uwu/nope", None)
        .await
        .unwrap_err();
    assert_eq!(gone.kind, "notFound");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_past_the_limit_is_too_large() {
    let server = start().await;
    let big = std::fs::File::create(server.home().join("big.log")).unwrap();
    big.set_len(uwunotes_fs::MAX_FILE_BYTES + 1).unwrap();
    let error = files::read(&server.files, "/home/uwu/big.log", None)
        .await
        .unwrap_err();
    assert_eq!(error.kind, "tooLarge");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saving_replaces_the_file_keeps_its_mode_and_leaves_nothing_behind() {
    let server = start().await;
    let path = server.home().join("app.conf");
    std::fs::write(&path, "port = 80\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    }

    let loaded = files::read(&server.files, "/home/uwu/app.conf", None)
        .await
        .unwrap();
    let saved = files::write(
        &server.files,
        &meta("/home/uwu/app.conf", Some(loaded.remote.clone())),
        "port = 8080\n",
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "port = 8080\n");
    assert_eq!(saved.stamp.size, 12);
    assert_ne!(saved.stamp.sha256, loaded.remote.sha256);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode, 0o640);
    }
    assert_eq!(names_in(&server.home()), ["app.conf", "conf.d"]);

    // A new file, and the stamp of a save is good for the next one.
    let fresh = files::write(
        &server.files,
        &meta("/home/uwu/conf.d/new.conf", None),
        "a\n",
    )
    .await
    .unwrap();
    files::write(
        &server.files,
        &meta("/home/uwu/conf.d/new.conf", Some(fresh.stamp)),
        "b\n",
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(server.home().join("conf.d/new.conf")).unwrap(),
        "b\n"
    );
    assert_eq!(names_in(&server.home().join("conf.d")), ["new.conf"]);

    // What the encoding cannot hold is refused before anything is written.
    let mut latin = meta("/home/uwu/app.conf", None);
    latin.encoding = "windows-1252".into();
    let error = files::write(&server.files, &latin, "→\n")
        .await
        .unwrap_err();
    assert_eq!(error.kind, "unmappable");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "port = 8080\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rival_edit_is_a_conflict_but_a_touch_is_not() {
    let server = start().await;
    let path = server.home().join("motd");
    std::fs::write(&path, "hello\n").unwrap();
    let loaded = files::read(&server.files, "/home/uwu/motd", None)
        .await
        .unwrap();

    // Same contents, other time: only touched.
    let mut touched = loaded.remote.clone();
    touched.mtime_ms += 5_000;
    files::write(
        &server.files,
        &meta("/home/uwu/motd", Some(touched)),
        "mine\n",
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine\n");

    // Someone else wrote in between: nothing is written.
    std::fs::write(&path, "theirs, longer\n").unwrap();
    let error = files::write(
        &server.files,
        &meta("/home/uwu/motd", Some(loaded.remote.clone())),
        "mine again\n",
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind, "changed");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs, longer\n");

    // Overwriting on purpose, and a file that went away is no conflict.
    files::write(&server.files, &meta("/home/uwu/motd", None), "mine\n")
        .await
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    files::write(
        &server.files,
        &meta("/home/uwu/motd", Some(loaded.remote)),
        "back\n",
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "back\n");
}
