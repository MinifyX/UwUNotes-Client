//! Connecting to a server, and deciding about its host key.
//!
//! As in UwUSSH (apps/desktop/src-tauri/src/hosts.rs and files.rs there):
//! most failures are the next question for the user — trust this key? what is
//! the password? — and the page asks it and calls again with the answer. The
//! host key is always checked inside the engine before anything is sent; a
//! changed key is refused here and can only be replaced in UwUSSH.

use std::sync::Arc;
use std::time::{Duration, Instant};

use uuid::Uuid;
use uwussh_core::{Elevation, FileSession, FilesError, SftpError, SshAuth, SshError, SshTarget};
use uwussh_store::{CredentialSource, HostRecord, Revealed, RevealedKey};
use zeroize::Zeroizing;

use crate::error::{RemoteError, RemoteResult};
use crate::files::{self, RemoteListing, RemoteLoaded, RemoteSaved, RemoteWriteMeta};
use crate::{guard, Remote};

/// How long a key the server presented can be trusted from the dialog.
const PRESENTED_KEY_TTL: Duration = Duration::from_secs(10 * 60);

fn key_for(address: &str, port: u16) -> (String, u16) {
    (address.trim().to_ascii_lowercase(), port)
}

fn attempt(host: Uuid, sudo: bool) -> String {
    if sudo {
        format!("{host}-root")
    } else {
        host.to_string()
    }
}

fn as_secret(bytes: Revealed) -> RemoteResult<Zeroizing<String>> {
    String::from_utf8(bytes.to_vec())
        .map(Zeroizing::new)
        .map_err(|_| RemoteError::other("a stored secret is not valid text"))
}

struct Prepared {
    host: HostRecord,
    target: SshTarget,
    elevation: Elevation,
}

impl Remote {
    /// Keep what the user typed for a server, for this run: the login
    /// password or key passphrase, and sudo's password.
    pub fn answer(
        &self,
        host: Uuid,
        secret: Option<Zeroizing<String>>,
        sudo_password: Option<Zeroizing<String>>,
    ) {
        if let Some(secret) = secret {
            guard(&self.typed).insert(host, secret);
        }
        if let Some(password) = sudo_password {
            guard(&self.typed_sudo).insert(host, password);
        }
    }

    /// The host, its target and how to open files. A vault secret is revealed
    /// only here, just before connecting.
    fn prepare(&self, id: Uuid, sudo: bool) -> RemoteResult<Prepared> {
        let store = self.unlocked()?;
        let host = store.get_host(id)?.ok_or_else(RemoteError::host_gone)?;
        let trusted_fingerprint = store
            .known_host(&host.address, host.port)?
            .map(|known| known.fingerprint);
        let secret = guard(&self.typed).get(&id).cloned();

        let (auth, login_password) = match store.host_credential_source(id)? {
            CredentialSource::AskPassword => (SshAuth::Password(secret.clone()), secret),
            CredentialSource::KeyFile { path } => (
                SshAuth::Key {
                    path,
                    passphrase: secret,
                },
                None,
            ),
            // What the user typed after a rejection wins over the vault.
            CredentialSource::VaultPassword => {
                let password = match secret {
                    Some(typed) => typed,
                    None => as_secret(store.reveal_host_password(id)?)?,
                };
                (SshAuth::Password(Some(password.clone())), Some(password))
            }
            CredentialSource::VaultKey => {
                let RevealedKey {
                    private_key,
                    passphrase,
                } = store.reveal_host_key(id)?;
                (
                    SshAuth::KeyContents {
                        private_key: as_secret(private_key)?,
                        passphrase: match secret {
                            Some(typed) => Some(typed),
                            None => passphrase.map(as_secret).transpose()?,
                        },
                    },
                    None,
                )
            }
        };

        // sudo's password, as UwUSSH picks it: typed for sudo, the host's
        // stored password, or the one the login used.
        let elevation = if sudo {
            let typed = guard(&self.typed_sudo).get(&id).cloned();
            let stored = match typed {
                Some(_) => None,
                None if host.has_password => Some(as_secret(store.reveal_host_password(id)?)?),
                None => None,
            };
            Elevation::Root {
                sudo_password: typed.or(stored).or(login_password),
            }
        } else {
            Elevation::User
        };

        let target = SshTarget {
            address: host.address.clone(),
            port: host.port,
            username: host.username.clone(),
            auth,
            trusted_fingerprint,
        };
        Ok(Prepared {
            host,
            target,
            elevation,
        })
    }

    /// The open SFTP session for a server, connecting when there is none (or
    /// it closed). The second value is the home folder of a new connection.
    pub async fn files(
        &self,
        host: Uuid,
        sudo: bool,
    ) -> RemoteResult<(Arc<FileSession>, Option<String>)> {
        let cached = guard(&self.conns).get(&(host, sudo)).copied();
        if let Some(id) = cached {
            if let Ok(files) = self.sessions.files(id) {
                return Ok((files, None));
            }
            guard(&self.conns).remove(&(host, sudo));
        }

        let Prepared {
            host: record,
            target,
            elevation,
        } = self.prepare(host, sudo)?;
        let key_login = matches!(
            target.auth,
            SshAuth::Key { .. } | SshAuth::KeyContents { .. }
        );
        match self
            .sessions
            .open_files(&attempt(host, sudo), target, elevation)
            .await
        {
            Ok((id, home)) => {
                guard(&self.conns).insert((host, sudo), id);
                let files = self
                    .sessions
                    .files(id)
                    .map_err(|error| RemoteError::new("connection", error.to_string()))?;
                Ok((files, home))
            }
            Err(FilesError::Ssh(error)) => {
                self.note_presented_key(&record, &error);
                if matches!(
                    error,
                    SshError::AuthRejected { .. } | SshError::PassphraseRejected { .. }
                ) {
                    // Asked again, never tried again on its own.
                    guard(&self.typed).remove(&host);
                }
                // A refused key is no question: no answer would change it.
                if key_login && matches!(error, SshError::AuthRejected { .. }) {
                    return Err(RemoteError::new("keyRejected", error.to_string()));
                }
                Err(error.into())
            }
            Err(FilesError::Sftp(error)) => {
                if matches!(error, SftpError::SudoPasswordRejected) {
                    guard(&self.typed_sudo).remove(&host);
                }
                Err(error.into())
            }
        }
    }

    fn note_presented_key(&self, host: &HostRecord, error: &SshError) {
        if let SshError::UnknownHostKey { observed } | SshError::HostKeyChanged { observed, .. } =
            error
        {
            guard(&self.presented).insert(
                key_for(&host.address, host.port),
                (observed.clone(), Instant::now()),
            );
        }
    }

    /// Trust the key this server presented in the last ten minutes, and only
    /// for a server that has no trusted key yet: replacing one is UwUSSH's
    /// business, after its warning. Blocks (store).
    pub fn trust_host_key(&self, host: Uuid, fingerprint: &str) -> RemoteResult<()> {
        let store = self.unlocked()?;
        let host = store.get_host(host)?.ok_or_else(RemoteError::host_gone)?;
        let slot = key_for(&host.address, host.port);
        let presented = guard(&self.presented)
            .get(&slot)
            .filter(|(_, seen)| seen.elapsed() < PRESENTED_KEY_TTL)
            .map(|(observed, _)| observed.clone())
            .filter(|observed| observed.fingerprint == fingerprint)
            .ok_or_else(|| {
                RemoteError::other("this key was not presented by the server just now")
            })?;
        if store.known_host(&host.address, host.port)?.is_some() {
            return Err(RemoteError::other(
                "this server already has a trusted key; replace it in UwUSSH",
            ));
        }
        store.trust_host_key(
            &host.address,
            host.port,
            &presented.algorithm,
            &presented.fingerprint,
            &presented.public_key,
        )?;
        guard(&self.presented).remove(&slot);
        Ok(())
    }

    /// Close both connections to a server, and any that waits for an answer.
    pub fn disconnect(&self, host: Uuid) {
        for sudo in [false, true] {
            if let Some(id) = guard(&self.conns).remove(&(host, sudo)) {
                self.sessions.close_files(id);
            }
            self.sessions.abandon_ssh(&attempt(host, sudo));
        }
    }

    pub(crate) fn disconnect_all(&self) {
        let open: Vec<_> = guard(&self.conns).drain().collect();
        for ((host, sudo), id) in open {
            self.sessions.close_files(id);
            self.sessions.abandon_ssh(&attempt(host, sudo));
        }
    }

    pub async fn list(&self, host: Uuid, path: &str, sudo: bool) -> RemoteResult<RemoteListing> {
        let (files, _) = self.files(host, sudo).await?;
        files::list(&files, path).await
    }

    pub async fn read(
        &self,
        host: Uuid,
        path: &str,
        sudo: bool,
        encoding: Option<&str>,
    ) -> RemoteResult<RemoteLoaded> {
        let (files, _) = self.files(host, sudo).await?;
        files::read(&files, path, encoding).await
    }

    pub async fn write(&self, meta: &RemoteWriteMeta, text: &str) -> RemoteResult<RemoteSaved> {
        let (files, _) = self.files(meta.host_id, meta.sudo).await?;
        files::write(&files, meta, text).await
    }
}
