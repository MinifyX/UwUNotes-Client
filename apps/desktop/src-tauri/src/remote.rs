//! Files on servers: thin commands over `uwunotes-remote`.
//!
//! Signing in, the server list and trusting a host key touch SQLite and
//! UwULock (blocking HTTP), so they run on a blocking thread; SFTP is async.
//! Passwords arrive in one command and go straight into `Zeroizing`. The
//! contract with `lib/remote.ts` is docs/remote-files.md §5.
//!
//! Only in builds with the `remote` feature. Without it — the Mac App Store
//! build, whose sandbox has no network entitlement — there is only
//! `remote_status`, saying so.

#[cfg(not(feature = "remote"))]
pub(crate) mod commands {
    #[tauri::command]
    pub(crate) fn remote_status() -> serde_json::Value {
        serde_json::json!({
            "available": false,
            "signedIn": false,
            "serverUrl": null,
            "email": null,
            "sessionEnded": false,
            "lastSyncMs": null,
            "syncError": null,
        })
    }
}

#[cfg(feature = "remote")]
pub(crate) mod commands {
    use std::sync::Arc;

    use tauri::ipc::{Request, Response};
    use tauri::State;
    use uuid::Uuid;
    use uwunotes_remote::{
        Remote, RemoteError, RemoteHost, RemoteSaved, RemoteStatus, RemoteWriteMeta, SignInOutcome,
        TwoFactorInput,
    };
    use zeroize::Zeroizing;

    use crate::raw_ipc;

    type RemoteResult<T> = Result<T, RemoteError>;
    type Shared<'a> = State<'a, Arc<Remote>>;

    /// Run blocking work with the shared state on a blocking thread.
    async fn blocking<T: Send + 'static>(
        remote: &Shared<'_>,
        work: impl FnOnce(&Remote) -> RemoteResult<T> + Send + 'static,
    ) -> RemoteResult<T> {
        let remote = Arc::clone(remote);
        tauri::async_runtime::spawn_blocking(move || work(&remote))
            .await
            .map_err(|error| RemoteError::other(error.to_string()))?
    }

    #[tauri::command]
    pub(crate) async fn remote_status(remote: Shared<'_>) -> RemoteResult<RemoteStatus> {
        blocking(&remote, |remote| remote.status()).await
    }

    #[tauri::command]
    pub(crate) async fn remote_sign_in(
        remote: Shared<'_>,
        server_url: String,
        email: String,
        password: String,
        two_factor: Option<TwoFactorInput>,
    ) -> RemoteResult<SignInOutcome> {
        let password = Zeroizing::new(password);
        blocking(&remote, move |remote| {
            remote.sign_in(&server_url, &email, &password, two_factor)
        })
        .await
    }

    #[tauri::command]
    pub(crate) async fn remote_send_email_code(
        remote: Shared<'_>,
        server_url: String,
        email: String,
        password: String,
    ) -> RemoteResult<()> {
        let password = Zeroizing::new(password);
        blocking(&remote, move |remote| {
            remote.send_email_code(&server_url, &email, &password)
        })
        .await
    }

    #[tauri::command]
    pub(crate) async fn remote_sign_out(remote: Shared<'_>) -> RemoteResult<()> {
        blocking(&remote, |remote| remote.sign_out()).await
    }

    #[tauri::command]
    pub(crate) async fn remote_hosts(
        remote: Shared<'_>,
        refresh: bool,
    ) -> RemoteResult<Vec<RemoteHost>> {
        blocking(&remote, move |remote| remote.hosts(refresh)).await
    }

    #[tauri::command]
    pub(crate) async fn remote_trust_host_key(
        remote: Shared<'_>,
        host_id: Uuid,
        fingerprint: String,
    ) -> RemoteResult<()> {
        blocking(&remote, move |remote| {
            remote.trust_host_key(host_id, &fingerprint)
        })
        .await
    }

    #[derive(serde::Serialize)]
    pub(crate) struct Connected {
        home: Option<String>,
    }

    /// The answer to a question a connection asked: a password, a key's
    /// passphrase, sudo's password. Kept for this run, then connects.
    #[tauri::command]
    pub(crate) async fn remote_connect(
        remote: Shared<'_>,
        host_id: Uuid,
        sudo: bool,
        secret: Option<String>,
        sudo_password: Option<String>,
    ) -> RemoteResult<Connected> {
        remote.answer(
            host_id,
            secret.map(Zeroizing::new),
            sudo_password.map(Zeroizing::new),
        );
        let (_, home) = remote.files(host_id, sudo).await?;
        Ok(Connected { home })
    }

    #[tauri::command]
    pub(crate) async fn remote_disconnect(remote: Shared<'_>, host_id: Uuid) -> RemoteResult<()> {
        remote.disconnect(host_id);
        Ok(())
    }

    #[tauri::command]
    pub(crate) async fn remote_list(
        remote: Shared<'_>,
        host_id: Uuid,
        path: String,
        sudo: bool,
    ) -> RemoteResult<uwunotes_remote::RemoteListing> {
        remote.list(host_id, &path, sudo).await
    }

    /// Framed like `read_text_file`: the fields in a header, the text behind.
    #[tauri::command]
    pub(crate) async fn remote_read(
        remote: Shared<'_>,
        host_id: Uuid,
        path: String,
        sudo: bool,
        encoding: Option<String>,
    ) -> RemoteResult<Response> {
        let mut loaded = remote
            .read(host_id, &path, sudo, encoding.as_deref())
            .await?;
        let text = std::mem::take(&mut loaded.file.text);
        Ok(raw_ipc::framed(&loaded, &text)?)
    }

    /// A raw request like `write_text_file`: a [`RemoteWriteMeta`] in the
    /// header, the text as the body.
    #[tauri::command]
    pub(crate) async fn remote_write(
        remote: Shared<'_>,
        request: Request<'_>,
    ) -> RemoteResult<RemoteSaved> {
        let meta: RemoteWriteMeta = raw_ipc::meta(&request)?;
        let text = raw_ipc::body_text(&request)?;
        remote.write(&meta, text).await
    }
}
