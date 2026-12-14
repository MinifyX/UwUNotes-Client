//! The one error every remote command returns.
//!
//! Flat on the wire, like `FsError`: `{ kind, message, path, hostKey?,
//! trustedFingerprint? }` — `RemoteError` in `lib/remote.ts`. The kinds of a
//! local file (`notFound`, `permission`, `changed`, …) mean the same here, so
//! the page reacts to them the same way; the others are the questions and
//! refusals of signing in and connecting. See docs/remote-files.md §4.

use serde::Serialize;
use uwunotes_fs::FsError;
use uwussh_core::{ObservedHostKey, SftpError, SshError};
use uwussh_store::StoreError;
use uwussh_sync::lock::LockError;
use uwussh_sync::{SyncError, TransportError};

#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct RemoteError {
    pub kind: &'static str,
    pub message: String,
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    // Boxed: the rare large part, so every `Result` stays small.
    pub host_key: Option<Box<ObservedHostKey>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted_fingerprint: Option<String>,
}

pub type RemoteResult<T> = Result<T, RemoteError>;

impl RemoteError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
            host_key: None,
            trusted_fingerprint: None,
        }
    }

    pub fn at(mut self, path: &str) -> Self {
        self.path = Some(path.to_owned());
        self
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::new("other", message)
    }

    pub fn sign_in_required() -> Self {
        Self::new("signInRequired", "sign in to UwULock first")
    }

    pub fn host_gone() -> Self {
        Self::new("hostGone", "this server is no longer in UwULock")
    }
}

impl From<FsError> for RemoteError {
    fn from(error: FsError) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
            path: error.path().map(|path| path.to_string_lossy().into_owned()),
            host_key: None,
            trusted_fingerprint: None,
        }
    }
}

impl From<SftpError> for RemoteError {
    fn from(error: SftpError) -> Self {
        let message = error.to_string();
        match error {
            SftpError::NotFound { path } => Self::new("notFound", message).at(&path),
            SftpError::PermissionDenied { path } => Self::new("permission", message).at(&path),
            SftpError::Link { path } => Self::new("notAFile", message).at(&path),
            SftpError::SudoPasswordRequired => Self::new("sudoPasswordRequired", message),
            SftpError::SudoPasswordRejected => Self::new("sudoPasswordRejected", message),
            SftpError::SudoRefused { .. } | SftpError::NoSftpServer => {
                Self::new("sudoRefused", message)
            }
            SftpError::Refused { .. } | SftpError::Failed { .. } => {
                Self::new("connection", message)
            }
            SftpError::AlreadyExists { path } => Self::other(message).at(&path),
            SftpError::UnsafeName { .. } | SftpError::Cancelled | SftpError::Local { .. } => {
                Self::other(message)
            }
        }
    }
}

impl From<SshError> for RemoteError {
    fn from(error: SshError) -> Self {
        let message = error.to_string();
        match error {
            SshError::Unreachable { .. } => Self::new("unreachable", message),
            SshError::UnknownHostKey { observed } => Self {
                host_key: Some(Box::new(observed)),
                ..Self::new("hostKeyUnknown", message)
            },
            SshError::HostKeyChanged {
                trusted_fingerprint,
                observed,
            } => Self {
                host_key: Some(Box::new(observed)),
                trusted_fingerprint: Some(trusted_fingerprint),
                ..Self::new("hostKeyChanged", message)
            },
            SshError::PasswordRequired => Self::new("passwordRequired", message),
            SshError::PassphraseRequired { .. } | SshError::PassphraseRejected { .. } => {
                Self::new("passphraseRequired", message)
            }
            SshError::AuthRejected { .. } => Self::new("authRejected", message),
            SshError::KeyUnreadable { .. }
            | SshError::SessionRefused { .. }
            | SshError::Protocol { .. } => Self::new("connection", message),
        }
    }
}

impl From<StoreError> for RemoteError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::VaultLocked | StoreError::NoVault => Self::sign_in_required(),
            StoreError::UnknownHost(_) => Self::host_gone(),
            other => Self::other(other.to_string()),
        }
    }
}

impl From<TransportError> for RemoteError {
    fn from(error: TransportError) -> Self {
        let message = error.to_string();
        match error {
            TransportError::Unreachable(_) => Self::new("unreachable", message),
            TransportError::SignIn(_) => Self::new("signInRequired", message),
            TransportError::Refused(_) | TransportError::SwitchedOff => {
                Self::new("account", message)
            }
        }
    }
}

impl From<LockError> for RemoteError {
    fn from(error: LockError) -> Self {
        match error {
            LockError::WrongPassword(message) => Self::new("wrongPassword", message),
            LockError::Transport(error) => error.into(),
            LockError::Store(error) => error.into(),
            LockError::VaultLocked => Self::sign_in_required(),
            other => Self::new("account", other.to_string()),
        }
    }
}

impl From<SyncError> for RemoteError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::VaultLocked => Self::sign_in_required(),
            SyncError::Transport(error) => error.into(),
            SyncError::Store(error) => error.into(),
            other => Self::other(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_host_key_carries_both_fingerprints() {
        let observed = ObservedHostKey {
            algorithm: "ssh-ed25519".into(),
            fingerprint: "SHA256:new".into(),
            public_key: "ssh-ed25519 AAAA".into(),
            randomart: String::new(),
        };
        let error: RemoteError = SshError::HostKeyChanged {
            trusted_fingerprint: "SHA256:old".into(),
            observed,
        }
        .into();
        assert_eq!(error.kind, "hostKeyChanged");
        assert_eq!(error.trusted_fingerprint.as_deref(), Some("SHA256:old"));
        let wire = serde_json_like(&error);
        assert!(wire.contains("\"hostKey\""), "{wire}");
        assert!(wire.contains("\"trustedFingerprint\""), "{wire}");
    }

    #[test]
    fn local_kinds_pass_through() {
        let error: RemoteError = SftpError::PermissionDenied {
            path: "/etc/hosts".into(),
        }
        .into();
        assert_eq!(
            (error.kind, error.path.as_deref()),
            ("permission", Some("/etc/hosts"))
        );
        let wire = serde_json_like(&error);
        assert!(!wire.contains("hostKey"), "{wire}");
    }

    fn serde_json_like(error: &RemoteError) -> String {
        serde_json::to_string(error).unwrap()
    }
}
