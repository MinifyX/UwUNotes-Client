//! Signing in to UwULock, signing out, and reading the servers.
//!
//! The work is `uwussh_sync::lock`'s, as in UwUSSH (apps/desktop/src-tauri/src/
//! lock.rs and sync.rs there). Notes introduces itself with UwUSSH's client
//! id — the UwULock Server hands out the space `ssh` to that id only — but
//! with its own device name. All of it blocks: call it from a blocking thread.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use uwussh_store::{Joining, LockEnrolment, Store, VaultStatus};
use uwussh_sync::lock::{self, Lock, LockDevice, SignIn, SignedIn, TwoFactorAnswer};
use uwussh_vault::KdfParams;
use zeroize::Zeroizing;

use crate::error::{RemoteError, RemoteResult};
use crate::{guard, now_ms, seal, Remote};

/// How long a server list counts as fresh before `hosts` syncs again.
const FRESH_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub available: bool,
    pub signed_in: bool,
    pub server_url: Option<String>,
    pub email: Option<String>,
    /// The UwULock session ended: the list is not updated any more, the
    /// servers still connect.
    pub session_ended: bool,
    pub last_sync_ms: Option<u64>,
    pub sync_error: Option<String>,
}

impl RemoteStatus {
    /// What a build without servers (the Mac App Store's) answers.
    pub fn unavailable() -> Self {
        Self {
            available: false,
            signed_in: false,
            server_url: None,
            email: None,
            session_ended: false,
            last_sync_ms: None,
            sync_error: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoFactorInput {
    pub provider: u8,
    pub code: String,
    pub remember: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SignInOutcome {
    SignedIn,
    TwoFactor {
        methods: Vec<lock::TwoFactorMethod>,
        message: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHost {
    pub id: Uuid,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub group: Option<String>,
    pub os: Option<String>,
}

fn device(store: &Store) -> RemoteResult<LockDevice> {
    // `this_system` for the platform's device type, then Notes' own name:
    // the account's device list tells it apart from UwUSSH.
    let mut device = LockDevice::this_system(store.lock_device_identifier()?);
    device.name = "UwUNotes".into();
    Ok(device)
}

fn sealed(token: &Zeroizing<String>) -> RemoteResult<Vec<u8>> {
    seal::protect_lock(token.as_bytes())
        .map_err(|error| RemoteError::other(format!("the operating system: {error}")))
}

/// Keep a new refresh token, sealed, as soon as the server hands it out.
fn keeper(store: &Arc<Store>) -> impl Fn(&str) + Send + Sync + 'static {
    let store = Arc::clone(store);
    move |token: &str| match seal::protect_lock(token.as_bytes()) {
        Ok(sealed) => {
            if let Err(error) = store.keep_lock_refresh_token(&sealed) {
                tracing::warn!(%error, "could not keep the new UwULock refresh token");
            }
        }
        Err(error) => tracing::warn!(%error, "could not seal the new UwULock refresh token"),
    }
}

impl Remote {
    pub fn status(&self) -> RemoteResult<RemoteStatus> {
        let state = self.store()?.lock_state()?;
        let last = guard(&self.last_sync).clone();
        Ok(RemoteStatus {
            available: true,
            signed_in: state.active,
            session_ended: state.active && !state.signed_in,
            server_url: state.server_url,
            email: state.email,
            last_sync_ms: last.as_ref().map(|(at, _)| *at),
            sync_error: last.and_then(|(_, error)| error),
        })
    }

    /// Sign in and read the servers. The vault is remembered on this device
    /// right away, sealed: Notes never asks for the master password at start.
    pub fn sign_in(
        &self,
        server_url: &str,
        email: &str,
        password: &Zeroizing<String>,
        two_factor: Option<TwoFactorInput>,
    ) -> RemoteResult<SignInOutcome> {
        let mut two_factor = two_factor;
        // The second round only after the store was started afresh.
        for _ in 0..2 {
            let store = self.store()?;
            let remembered = match &two_factor {
                None => lock::remember_token(&store, server_url, email, seal::unprotect_lock)?,
                Some(_) => None,
            };
            let request = SignIn {
                server_url,
                email,
                password,
                two_factor: two_factor.take().map(|input| TwoFactorAnswer {
                    provider: input.provider,
                    code: input.code,
                    remember: input.remember,
                }),
                remember_token: remembered.as_deref().map(String::as_str),
                known: lock::known(&store, server_url, email)?,
                accept_space: None,
            };
            match lock::sign_in(&request, device(&store)?)? {
                lock::SignInOutcome::SignedIn(signed) => {
                    self.join(&store, *signed, password.as_bytes())?;
                    return Ok(SignInOutcome::SignedIn);
                }
                lock::SignInOutcome::TwoFactor { methods, message } => {
                    return Ok(SignInOutcome::TwoFactor { methods, message });
                }
                lock::SignInOutcome::SpaceChanged { remember_token, .. } => {
                    // Notes keeps nothing of its own in the store: start over
                    // with an empty one and take the account's space as it is
                    // now, never moving old servers into it.
                    tracing::info!("the account's ssh space changed; starting the store afresh");
                    // Our connection must be closed before its files go:
                    // Windows refuses to delete a file that is still open.
                    drop(store);
                    self.forget_store()?;
                    if let (Some(token), Ok(server)) =
                        (remember_token, lock::normalize_server(server_url))
                    {
                        self.store()?
                            .keep_lock_remember_token(&server, email, &sealed(&token)?)?;
                    }
                }
            }
        }
        Err(RemoteError::new(
            "account",
            "the account's space keeps changing; try again later",
        ))
    }

    fn join(&self, store: &Arc<Store>, signed: SignedIn, password: &[u8]) -> RemoteResult<()> {
        let refresh = signed.refresh_token.as_ref().map(sealed).transpose()?;
        let remember = signed.remember_token.as_ref().map(sealed).transpose()?;
        let kdf = signed.kdf_to_keep();
        store.join_space(
            uwussh_store::Space {
                id: signed.space.id,
                key: signed.space.key.clone(),
            },
            password,
            KdfParams::RECOMMENDED,
            Joining::SignIn,
            &LockEnrolment {
                server_url: &signed.server_url,
                email: &signed.email,
                protected_refresh_token: refresh,
                protected_remember_token: remember,
                kdf: &kdf,
            },
        )?;
        if let Err(error) = store.remember_vault(seal::protect) {
            // Not fatal now; after a restart the sign-in form comes back.
            tracing::warn!(%error, "could not remember the vault on this device");
        }
        *guard(&self.lock) = Some(Arc::new(signed.lock.keeping(keeper(store))));
        self.sync(store);
        Ok(())
    }

    pub fn send_email_code(
        &self,
        server_url: &str,
        email: &str,
        password: &Zeroizing<String>,
    ) -> RemoteResult<()> {
        let store = self.store()?;
        let known = lock::known(&store, server_url, email)?;
        lock::send_email_code(server_url, email, password, &known, device(&store)?)?;
        Ok(())
    }

    /// Forget the account here: connections, typed passwords and the store
    /// with its servers and tokens. UwULock and UwUSSH keep everything.
    pub fn sign_out(&self) -> RemoteResult<()> {
        self.disconnect_all();
        guard(&self.typed).clear();
        guard(&self.typed_sudo).clear();
        *guard(&self.last_sync) = None;
        self.forget_store()
    }

    fn forget_store(&self) -> RemoteResult<()> {
        *guard(&self.lock) = None;
        *guard(&self.store) = None;
        let db = self.db_path();
        for suffix in ["", "-wal", "-shm"] {
            let mut file = db.as_os_str().to_owned();
            file.push(suffix);
            match std::fs::remove_file(&file) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(RemoteError::other(format!(
                        "could not remove {}: {error}",
                        std::path::Path::new(&file).display()
                    )))
                }
            }
        }
        Ok(())
    }

    /// The vault open, from what this device remembered: the servers'
    /// passwords and keys need it, and so does a sync.
    pub(crate) fn unlocked(&self) -> RemoteResult<Arc<Store>> {
        let store = self.store()?;
        if !store.lock_state()?.active {
            return Err(RemoteError::sign_in_required());
        }
        if store.vault_status()? != VaultStatus::Unlocked
            && !store.unlock_remembered_vault(seal::unprotect)?
        {
            return Err(RemoteError::sign_in_required());
        }
        Ok(store)
    }

    /// UwULock, signed in: the kept connection, or one made from the sealed
    /// refresh token.
    fn connection(&self, store: &Arc<Store>) -> RemoteResult<Arc<Lock>> {
        if let Some(lock) = guard(&self.lock).clone() {
            return Ok(lock);
        }
        let state = store.lock_state()?;
        let (true, Some(url), Some(space)) = (state.active, state.server_url, state.space_id)
        else {
            return Err(RemoteError::sign_in_required());
        };
        let refresh = store
            .lock_refresh_token(seal::unprotect_lock)?
            .ok_or_else(RemoteError::sign_in_required)?;
        let lock = Arc::new(
            Lock::connect(&url, device(store)?)
                .map_err(RemoteError::from)?
                .with_space(space)
                .with_refresh_token(refresh)
                .keeping(keeper(store)),
        );
        *guard(&self.lock) = Some(Arc::clone(&lock));
        Ok(lock)
    }

    /// One sync; how it went lands in the status, never as an error: the
    /// servers already here still work.
    fn sync(&self, store: &Arc<Store>) {
        let outcome = self.connection(store).and_then(|lock| {
            uwussh_sync::sync_once(store, lock.as_ref())
                .map(|_| ())
                .map_err(|error| {
                    if matches!(
                        error,
                        uwussh_sync::SyncError::Transport(uwussh_sync::TransportError::SignIn(_))
                    ) {
                        // The session is over; the master password brings it back.
                        if let Err(error) = store.end_lock_session() {
                            tracing::warn!(%error, "could not forget the UwULock session");
                        }
                        *guard(&self.lock) = None;
                    }
                    RemoteError::from(error)
                })
        });
        if let Err(error) = &outcome {
            tracing::info!(kind = error.kind, "syncing the servers failed");
        }
        *guard(&self.last_sync) = Some((now_ms(), outcome.err().map(|error| error.message)));
    }

    /// The servers, synced first when asked or when the list is older than
    /// five minutes. Sorted by group, then name.
    pub fn hosts(&self, refresh: bool) -> RemoteResult<Vec<RemoteHost>> {
        let store = self.unlocked()?;
        let stale = guard(&self.last_sync)
            .as_ref()
            .is_none_or(|(at, _)| now_ms().saturating_sub(*at) > FRESH_MS);
        if (refresh || stale) && store.lock_state()?.signed_in {
            self.sync(&store);
        }
        let mut hosts: Vec<RemoteHost> = store
            .list_hosts()?
            .into_iter()
            .map(|host| RemoteHost {
                id: host.id,
                name: host.name,
                address: host.address,
                port: host.port,
                username: host.username,
                group: host.group_path,
                os: host.os,
            })
            .collect();
        hosts.sort_by_cached_key(|host| {
            (
                host.group.as_deref().map(str::to_lowercase),
                host.name.to_lowercase(),
            )
        });
        Ok(hosts)
    }
}
