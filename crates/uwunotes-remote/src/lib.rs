//! Files on servers: open one over SFTP, edit it, save it back.
//!
//! The servers are UwUSSH's: Notes signs in to UwULock itself, the way UwUSSH
//! does, and reads the suite space `ssh` into a store of its own
//! (`<config>/remote/servers.db`). Connecting, SFTP and sudo are UwUSSH's
//! engine (`uwussh-core`); this crate adds the sign-in around it, a cache of
//! one connection per server (and one more as root), and reading and saving a
//! whole document (`files`). The contract with the page is
//! docs/remote-files.md.
//!
//! [`Remote`] is the state. The calls that touch the store or UwULock block
//! (SQLite, `reqwest::blocking`) and belong on a blocking thread; the SFTP
//! calls are async.

mod account;
mod connect;
pub mod error;
pub mod files;
pub mod seal;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use uuid::Uuid;
use uwussh_core::{ObservedHostKey, SessionId, SessionManager};
use uwussh_store::Store;
use uwussh_sync::lock::Lock;
use zeroize::Zeroizing;

pub use account::{RemoteHost, RemoteStatus, SignInOutcome, TwoFactorInput};
pub use error::{RemoteError, RemoteResult};
pub use files::{
    RemoteEntry, RemoteListing, RemoteLoaded, RemoteSaved, RemoteStamp, RemoteWriteMeta,
};
pub use uwussh_core::EntryKind;
pub use uwussh_sync::lock::TwoFactorMethod;

/// Everything Notes keeps about servers while it runs.
pub struct Remote {
    dir: PathBuf,
    /// Opened on first use; `None` again after signing out.
    store: Mutex<Option<Arc<Store>>>,
    /// The UwULock session, kept between syncs: its refresh token must not be
    /// used twice.
    lock: Mutex<Option<Arc<Lock>>>,
    sessions: SessionManager,
    /// The open SFTP session per server, as the login user and as root.
    conns: Mutex<HashMap<(Uuid, bool), SessionId>>,
    /// What a server presented in the last attempt, for trusting exactly that
    /// key from the dialog.
    presented: Mutex<HashMap<(String, u16), (ObservedHostKey, Instant)>>,
    /// Passwords and passphrases typed for a server, for this run only.
    typed: Mutex<HashMap<Uuid, Zeroizing<String>>>,
    typed_sudo: Mutex<HashMap<Uuid, Zeroizing<String>>>,
    /// When the last sync ran (ms since the epoch) and how it failed.
    last_sync: Mutex<Option<(u64, Option<String>)>>,
}

impl Remote {
    /// `dir` is the app's config folder; the store goes into `remote/` there.
    pub fn new(config_directory: &Path) -> Self {
        Self {
            dir: config_directory.join("remote"),
            store: Mutex::new(None),
            lock: Mutex::new(None),
            sessions: SessionManager::new(),
            conns: Mutex::new(HashMap::new()),
            presented: Mutex::new(HashMap::new()),
            typed: Mutex::new(HashMap::new()),
            typed_sudo: Mutex::new(HashMap::new()),
            last_sync: Mutex::new(None),
        }
    }

    fn db_path(&self) -> PathBuf {
        self.dir.join("servers.db")
    }

    /// The store, opened on first use.
    fn store(&self) -> RemoteResult<Arc<Store>> {
        let mut slot = guard(&self.store);
        if let Some(store) = slot.as_ref() {
            return Ok(Arc::clone(store));
        }
        let store = Arc::new(Store::open(&self.db_path())?);
        *slot = Some(Arc::clone(&store));
        Ok(store)
    }
}

/// A poisoned lock only means another command panicked half-way; what it
/// guards is plain data and still usable.
fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}
