//! Files on servers: Datei › Von Server öffnen…
//!
//! A panel above the status line: sign in to UwULock, pick one of the servers
//! UwUSSH knows, walk its folders (or type a path), open a file into a tab.
//! Saving such a tab goes back over SFTP, with sudo when the login may not
//! write, and asks before it overwrites a change made on the server.
//!
//! The work is `uwunotes-remote`'s (docs/remote-files.md). Its SSH engine runs
//! on tokio: the runtime and the store are made the first time a server is
//! used, so the start never pays for them and never goes on the network. A
//! server tab keeps its text as a draft like an unsaved note, which is how it
//! comes back after a restart without connecting.

use std::future::Future;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uuid::Uuid;
use uwunotes_remote::{
    EntryKind, Remote, RemoteError, RemoteHost, RemoteListing, RemoteResult, RemoteStamp, RemoteWriteMeta,
    SignInOutcome, TwoFactorInput, TwoFactorMethod,
};
use zeroize::Zeroizing;

use crate::menus::OpenRemote;
use crate::notes::{Body, Doc, Notes};
use crate::session::{self, RemoteOrigin};

// ---- the engine, on first use -------------------------------------------------

struct Hub {
    runtime: tokio::runtime::Runtime,
    remote: Arc<Remote>,
}

static HUB: OnceLock<Result<Hub, String>> = OnceLock::new();

fn hub() -> RemoteResult<&'static Hub> {
    HUB.get_or_init(|| {
        let directory = session::data_directory().ok_or("kein Datenordner")?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("uwunotes-remote")
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        // The engine's session manager expects to live inside the runtime.
        let remote = Arc::new(runtime.block_on(async { Remote::new(&directory) }));
        Ok(Hub { runtime, remote })
    })
    .as_ref()
    .map_err(|error| RemoteError::other(error.clone()))
}

/// Async work of the engine (SFTP), on its runtime; awaitable from the window.
fn sftp<T, F>(work: impl FnOnce(Arc<Remote>) -> F) -> impl Future<Output = RemoteResult<T>>
where
    T: Send + 'static,
    F: Future<Output = RemoteResult<T>> + Send + 'static,
{
    let joined = hub().map(|hub| hub.runtime.spawn(work(Arc::clone(&hub.remote))));
    async move {
        match joined {
            Ok(handle) => handle.await.unwrap_or_else(|error| Err(RemoteError::other(error.to_string()))),
            Err(error) => Err(error),
        }
    }
}

/// Blocking work of the engine (SQLite, UwULock over HTTP) on a blocking thread.
fn blocking<T: Send + 'static>(
    work: impl FnOnce(&Remote) -> RemoteResult<T> + Send + 'static,
) -> impl Future<Output = RemoteResult<T>> {
    let joined = hub().map(|hub| {
        let remote = Arc::clone(&hub.remote);
        hub.runtime.spawn_blocking(move || work(&remote))
    });
    async move {
        match joined {
            Ok(handle) => handle.await.unwrap_or_else(|error| Err(RemoteError::other(error.to_string()))),
            Err(error) => Err(error),
        }
    }
}

// ---- state --------------------------------------------------------------------

/// A server and how to open files on it.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub host_id: Uuid,
    pub host_name: String,
    pub sudo: bool,
}

impl Target {
    fn of(origin: &RemoteOrigin) -> Self {
        Self { host_id: origin.host_id, host_name: origin.host_name.clone(), sudo: origin.sudo }
    }
}

/// What to do again once a question (password, host key) is answered.
#[derive(Clone, Debug)]
pub(crate) enum Then {
    List(Target, String),
    Open(Target, String),
    Save { doc: String, close: bool },
    Reload { doc: String },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AskKind {
    Password,
    Passphrase,
    Sudo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    SignIn,
    TwoFactor,
    Hosts,
    Browse,
    Ask,
}

pub struct RemotePanel {
    view: View,
    server_url: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
    code: Entity<InputState>,
    path: Entity<InputState>,
    secret: Entity<InputState>,
    signed_in_as: Option<String>,
    methods: Vec<TwoFactorMethod>,
    method: usize,
    remember: bool,
    hosts: Vec<RemoteHost>,
    host: Option<RemoteHost>,
    listing: Option<RemoteListing>,
    sudo: bool,
    ask: Option<(AskKind, Uuid, String, Then)>,
    busy: Option<SharedString>,
    message: Option<SharedString>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// Lives in `Notes`; the panel is made the first time it is opened.
#[derive(Default)]
pub struct RemoteState {
    pub panel: Option<RemotePanel>,
    pub open: bool,
}

impl RemotePanel {
    fn new(window: &mut Window, cx: &mut Context<Notes>) -> Self {
        let server_url = cx.new(|cx| InputState::new(window, cx).placeholder("https://lock.example.com"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("E-Mail"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Masterpasswort").masked(true));
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Code"));
        let path = cx.new(|cx| InputState::new(window, cx).placeholder("/etc/hosts oder ~"));
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let enter = |input: &Entity<InputState>, then: fn(&mut Notes, &mut Window, &mut Context<Notes>), window: &mut Window, cx: &mut Context<Notes>| {
            cx.subscribe_in(input, window, move |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    then(this, window, cx);
                }
            })
        };
        let subscriptions = vec![
            enter(&password, Notes::remote_sign_in, window, cx),
            enter(&code, Notes::remote_sign_in, window, cx),
            enter(&path, |this, window, cx| this.remote_go_to_typed(window, cx), window, cx),
            enter(&secret, Notes::remote_answer, window, cx),
        ];
        Self {
            view: View::SignIn,
            server_url,
            email,
            password,
            code,
            path,
            secret,
            signed_in_as: None,
            methods: Vec::new(),
            method: 0,
            remember: true,
            hosts: Vec::new(),
            host: None,
            listing: None,
            sudo: false,
            ask: None,
            busy: None,
            message: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn target(&self) -> Option<Target> {
        let host = self.host.as_ref()?;
        Some(Target { host_id: host.id, host_name: host.name.clone(), sudo: self.sudo })
    }
}

/// What the user reads for an error the engine gave.
fn describe(error: &RemoteError, host: &str) -> String {
    match error.kind {
        "unreachable" => format!("{host} ist nicht erreichbar: {}", error.message),
        "keyRejected" => format!("{host} hat den Schlüssel nicht angenommen."),
        "hostKeyChanged" => format!(
            "Der Schlüssel von {host} hat sich geändert. Das kann ein Angriff sein; prüfe und ersetze ihn in UwUSSH."
        ),
        "hostGone" => format!("{host} ist nicht mehr in UwULock."),
        "notFound" => format!("Nicht gefunden: {}", error.path.as_deref().unwrap_or(&error.message)),
        "permission" => format!("Keine Berechtigung: {}", error.path.as_deref().unwrap_or(&error.message)),
        "sudoRefused" => format!("sudo auf {host} geht nicht: {}", error.message),
        "binary" => "Binärdatei, nicht geöffnet.".into(),
        "tooLarge" => "Die Datei ist zu groß für den Editor.".into(),
        "signInRequired" => "Melde dich zuerst bei UwULock an.".into(),
        _ => error.message.clone(),
    }
}

// ---- the window's side ----------------------------------------------------------

impl Notes {
    fn panel(&mut self) -> Option<&mut RemotePanel> {
        self.remote.panel.as_mut()
    }

    fn remote_busy(&mut self, text: Option<&str>, cx: &mut Context<Self>) {
        if let Some(panel) = self.panel() {
            panel.busy = text.map(|t| SharedString::from(t.to_owned()));
            if text.is_some() {
                panel.message = None;
            }
        }
        cx.notify();
    }

    fn remote_message(&mut self, text: String, cx: &mut Context<Self>) {
        match self.remote.panel.as_mut().filter(|_| self.remote.open) {
            Some(panel) => {
                panel.busy = None;
                panel.message = Some(text.into());
            }
            None => self.status = text.into(),
        }
        cx.notify();
    }

    /// Datei › Von Server öffnen…
    pub(crate) fn open_remote(&mut self, _: &OpenRemote, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote.panel.is_none() {
            self.remote.panel = Some(RemotePanel::new(window, cx));
        }
        self.remote.open = true;
        self.remote_busy(Some("Lese die Anmeldung…"), cx);
        let status = blocking(|remote| remote.status());
        cx.spawn_in(window, async move |this, cx| {
            let status = status.await;
            this.update_in(cx, |this, window, cx| match status {
                Ok(status) if status.signed_in => {
                    if let Some(panel) = this.panel() {
                        panel.signed_in_as = status.email.clone();
                        if panel.view == View::SignIn || panel.view == View::TwoFactor {
                            panel.view = View::Hosts;
                        }
                    }
                    if this.panel().is_some_and(|p| p.view == View::Hosts) {
                        this.remote_load_hosts(false, window, cx);
                    } else {
                        this.remote_busy(None, cx);
                    }
                }
                Ok(status) => {
                    if let Some(panel) = this.panel() {
                        panel.view = View::SignIn;
                        panel.busy = None;
                        if status.session_ended {
                            panel.message = Some("Die UwULock-Sitzung ist abgelaufen. Bitte neu anmelden.".into());
                        }
                        let (url, email) = (status.server_url.unwrap_or_default(), status.email.unwrap_or_default());
                        let (url_input, email_input) = (panel.server_url.clone(), panel.email.clone());
                        url_input.update(cx, |input, cx| input.set_value(url, window, cx));
                        email_input.update(cx, |input, cx| input.set_value(email, window, cx));
                    }
                    cx.notify();
                }
                Err(error) => this.remote_message(describe(&error, "UwULock"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn remote_close(&mut self, cx: &mut Context<Self>) {
        self.remote.open = false;
        cx.notify();
    }

    // ---- signing in -------------------------------------------------------------

    fn remote_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let url = panel.server_url.read(cx).value().trim().to_owned();
        let email = panel.email.read(cx).value().trim().to_owned();
        let password = Zeroizing::new(panel.password.read(cx).value().to_string());
        let two_factor = (panel.view == View::TwoFactor).then(|| TwoFactorInput {
            provider: panel.methods.get(panel.method).map_or(0, |m| m.provider),
            code: panel.code.read(cx).value().trim().to_owned(),
            remember: panel.remember,
        });
        if url.is_empty() || email.is_empty() || password.is_empty() {
            return self.remote_message("Server-Adresse, E-Mail und Masterpasswort ausfüllen.".into(), cx);
        }
        self.remote_busy(Some("Melde an…"), cx);
        let work = blocking(move |remote| remote.sign_in(&url, &email, &password, two_factor));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await;
            this.update_in(cx, |this, window, cx| {
                let Some(panel) = this.panel() else { return };
                match outcome {
                    Ok(SignInOutcome::SignedIn) => {
                        panel.view = View::Hosts;
                        panel.signed_in_as = Some(panel.email.read(cx).value().to_string());
                        let (password, code) = (panel.password.clone(), panel.code.clone());
                        password.update(cx, |input, cx| input.set_value("", window, cx));
                        code.update(cx, |input, cx| input.set_value("", window, cx));
                        this.remote_load_hosts(false, window, cx);
                    }
                    Ok(SignInOutcome::TwoFactor { methods, message }) => {
                        panel.method = methods.iter().position(|m| m.supported).unwrap_or(0);
                        panel.methods = methods;
                        panel.view = View::TwoFactor;
                        panel.busy = None;
                        panel.message = message.map(Into::into);
                        cx.notify();
                    }
                    Err(error) => this.remote_message(describe(&error, "UwULock"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn remote_send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let url = panel.server_url.read(cx).value().trim().to_owned();
        let email = panel.email.read(cx).value().trim().to_owned();
        let password = Zeroizing::new(panel.password.read(cx).value().to_string());
        self.remote_busy(Some("Sende den Code…"), cx);
        let work = blocking(move |remote| remote.send_email_code(&url, &email, &password));
        cx.spawn_in(window, async move |this, cx| {
            let sent = work.await;
            this.update(cx, |this, cx| match sent {
                Ok(()) => this.remote_message("Code ist unterwegs, schau in dein Postfach.".into(), cx),
                Err(error) => this.remote_message(describe(&error, "UwULock"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn remote_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remote_busy(Some("Melde ab…"), cx);
        let work = blocking(|remote| remote.sign_out());
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                if let Some(panel) = this.panel() {
                    panel.view = View::SignIn;
                    panel.hosts.clear();
                    panel.host = None;
                    panel.listing = None;
                    panel.signed_in_as = None;
                }
                match done {
                    Ok(()) => this.remote_message("Abgemeldet. UwULock und UwUSSH behalten alles.".into(), cx),
                    Err(error) => this.remote_message(describe(&error, "UwULock"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn remote_load_hosts(&mut self, refresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.remote_busy(Some("Lade die Server…"), cx);
        let work = blocking(move |remote| Ok((remote.hosts(refresh)?, remote.status()?)));
        cx.spawn_in(window, async move |this, cx| {
            let loaded = work.await;
            this.update(cx, |this, cx| match loaded {
                Ok((hosts, status)) => {
                    let Some(panel) = this.panel() else { return };
                    panel.busy = None;
                    panel.hosts = hosts;
                    panel.message = match (&status.sync_error, panel.hosts.is_empty()) {
                        (Some(error), _) => Some(format!("Serverliste nicht aktualisiert: {error}").into()),
                        (None, true) => Some("In UwULock sind noch keine Server. Leg sie in UwUSSH an.".into()),
                        (None, false) => None,
                    };
                    cx.notify();
                }
                Err(error) if error.kind == "signInRequired" => {
                    if let Some(panel) = this.panel() {
                        panel.view = View::SignIn;
                    }
                    this.remote_message(describe(&error, "UwULock"), cx);
                }
                Err(error) => this.remote_message(describe(&error, "UwULock"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn remote_pick_host(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let Some(host) = panel.hosts.get(ix).cloned() else { return };
        panel.host = Some(host);
        panel.listing = None;
        panel.sudo = false;
        panel.view = View::Browse;
        self.remote_list(String::new(), window, cx);
    }

    // ---- browsing -----------------------------------------------------------------

    fn remote_list(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.panel().and_then(|p| p.target()) else { return };
        self.remote_list_on(target, path, window, cx);
    }

    fn remote_list_on(&mut self, target: Target, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.remote_busy(Some(&format!("Verbinde mit {}…", target.host_name)), cx);
        let (host, sudo, wanted) = (target.host_id, target.sudo, path.clone());
        let work = sftp(move |remote| async move { remote.list(host, &wanted, sudo).await });
        cx.spawn_in(window, async move |this, cx| {
            let listed = work.await;
            this.update_in(cx, |this, window, cx| match listed {
                Ok(listing) => {
                    let Some(panel) = this.panel() else { return };
                    panel.busy = None;
                    panel.message = None;
                    panel.view = View::Browse;
                    let input = panel.path.clone();
                    let shown = listing.path.clone();
                    panel.listing = Some(listing);
                    panel.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    input.update(cx, |input, cx| input.set_value(shown, window, cx));
                    cx.notify();
                }
                Err(error) => {
                    let then = Then::List(target.clone(), path.clone());
                    this.remote_failed(error, target.clone(), then, window, cx)
                }
            })
            .ok();
        })
        .detach();
    }

    fn remote_go_to_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let path = panel.path.read(cx).value().trim().to_owned();
        self.remote_list(path, window, cx);
    }

    fn remote_open_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let path = panel.path.read(cx).value().trim().to_owned();
        let Some(target) = panel.target() else { return };
        if !path.is_empty() {
            self.remote_open_file(target, path, window, cx);
        }
    }

    fn remote_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.panel().and_then(|p| p.listing.as_ref()).map(|l| l.path.clone()) else { return };
        let parent = match current.trim_end_matches('/').rsplit_once('/') {
            Some(("", _)) | None => "/".to_owned(),
            Some((parent, _)) => parent.to_owned(),
        };
        self.remote_list(parent, window, cx);
    }

    fn remote_click_entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let Some(target) = panel.target() else { return };
        let Some(entry) = panel.listing.as_ref().and_then(|l| l.entries.get(ix)).cloned() else { return };
        match entry.kind {
            EntryKind::Dir => self.remote_list_on(target, entry.path, window, cx),
            // Where a link points is the server's to say: a folder lists, a file opens.
            EntryKind::Link => self.remote_list_or_open(target, entry.path, window, cx),
            EntryKind::File | EntryKind::Other => self.remote_open_file(target, entry.path, window, cx),
        }
    }

    fn remote_list_or_open(&mut self, target: Target, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let (host, sudo, wanted) = (target.host_id, target.sudo, path.clone());
        let work = sftp(move |remote| async move { remote.list(host, &wanted, sudo).await });
        cx.spawn_in(window, async move |this, cx| {
            let listed = work.await;
            this.update_in(cx, |this, window, cx| match listed {
                Ok(listing) => {
                    if let Some(panel) = this.panel() {
                        let input = panel.path.clone();
                        let shown = listing.path.clone();
                        panel.listing = Some(listing);
                        input.update(cx, |input, cx| input.set_value(shown, window, cx));
                    }
                    cx.notify();
                }
                Err(_) => this.remote_open_file(target, path, window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn remote_toggle_sudo(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        panel.sudo = on;
        let path = panel.listing.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        self.remote_list(path, window, cx);
    }

    // ---- opening, saving, reloading -----------------------------------------------

    fn remote_open_file(&mut self, target: Target, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self
            .docs
            .iter()
            .position(|d| d.remote.as_ref().is_some_and(|r| r.host_id == target.host_id && r.path == path))
        {
            self.activate(ix, window, cx);
            return;
        }
        self.remote_busy(Some(&format!("Lade {path}…")), cx);
        let (host, sudo, wanted) = (target.host_id, target.sudo, path.clone());
        let work = sftp(move |remote| async move { remote.read(host, &wanted, sudo, None).await });
        cx.spawn_in(window, async move |this, cx| {
            let read = work.await;
            this.update_in(cx, |this, window, cx| match read {
                Ok(loaded) if loaded.file.binary => {
                    this.remote_message(format!("{} ist eine Binärdatei und wird nicht geöffnet.", loaded.file.path), cx)
                }
                Ok(loaded) => {
                    let origin = RemoteOrigin {
                        host_id: target.host_id,
                        host_name: target.host_name.clone(),
                        path: loaded.file.path.clone(),
                        sudo: target.sudo,
                        stamp: Some(loaded.remote),
                        encoding: loaded.file.encoding,
                        bom: loaded.file.bom,
                        eol: loaded.file.eol,
                    };
                    let doc = Doc {
                        id: session::new_id(),
                        name: origin.name(),
                        file: None,
                        body: Body::Parked(loaded.file.text),
                        dirty: false,
                        // The draft is how the tab survives a restart offline.
                        draft_stale: true,
                        marks: None,
                        remote: Some(origin),
                    };
                    this.remote_busy(None, cx);
                    this.remote.open = false;
                    if loaded.file.lossy {
                        this.status = "Nicht sauber lesbar, einzelne Zeichen wurden ersetzt.".into();
                    }
                    this.push_doc(doc, window, cx);
                }
                Err(error) => {
                    let then = Then::Open(target.clone(), path.clone());
                    this.remote_failed(error, target, then, window, cx)
                }
            })
            .ok();
        })
        .detach();
    }

    /// Saves a server tab. `close`: close it once it is saved.
    pub(crate) fn save_remote(&mut self, id: String, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.iter().find(|d| d.id == id) else { return };
        let Some(origin) = doc.remote.clone() else { return };
        let text = doc.text(cx);
        let name = doc.name.clone();
        self.status = format!("Speichere auf {}…", origin.host_name).into();
        cx.notify();
        let mut meta = RemoteWriteMeta {
            host_id: origin.host_id,
            path: origin.path.clone(),
            sudo: origin.sudo,
            encoding: origin.encoding.clone(),
            bom: origin.bom,
            eol: origin.eol,
            expected: origin.stamp.clone(),
            allow_unmappable: false,
        };
        cx.spawn_in(window, async move |this, cx| {
            // Every further round is a question the user answered.
            for _ in 0..4 {
                let (sent, body) = (meta.clone(), text.clone());
                let written = sftp(move |remote| async move { remote.write(&sent, &body).await }).await;
                let error = match written {
                    Ok(saved) => {
                        this.update_in(cx, |this, window, cx| this.remote_saved(&id, &meta, saved.stamp, &text, close, window, cx)).ok();
                        return;
                    }
                    Err(error) => error,
                };
                match error.kind {
                    "permission" if !meta.sudo => {
                        let answer = ask(
                            &this,
                            cx,
                            "Mit sudo speichern?".into(),
                            format!("{name} darf mit deinem Login nicht geschrieben werden. Mit sudo geht es; Besitzer und Rechte der Datei bleiben."),
                            &["Mit sudo speichern", "Abbrechen"],
                        )
                        .await;
                        if answer != Some(0) {
                            break;
                        }
                        meta.sudo = true;
                    }
                    "changed" => {
                        let answer = ask(
                            &this,
                            cx,
                            "Die Datei auf dem Server hat sich geändert".into(),
                            format!("{name} wurde auf {} verändert, seit sie hier geöffnet wurde.", origin.host_name),
                            &["Trotzdem überschreiben", "Server-Version laden", "Server-Version in neuem Tab", "Abbrechen"],
                        )
                        .await;
                        match answer {
                            Some(0) => meta.expected = None,
                            Some(1) => {
                                this.update_in(cx, |this, window, cx| this.reload_remote(id.clone(), window, cx)).ok();
                                return;
                            }
                            Some(2) => {
                                this.update_in(cx, |this, window, cx| this.remote_server_copy(id.clone(), window, cx)).ok();
                                return;
                            }
                            _ => break,
                        }
                    }
                    "unmappable" => {
                        let answer = ask(
                            &this,
                            cx,
                            "Zeichen passen nicht in die Kodierung".into(),
                            format!("{name} enthält Zeichen, die es in {} nicht gibt.", meta.encoding),
                            &["Als UTF-8 speichern", "Trotzdem speichern (mit ?)", "Abbrechen"],
                        )
                        .await;
                        match answer {
                            Some(0) => meta.encoding = "UTF-8".into(),
                            Some(1) => meta.allow_unmappable = true,
                            _ => break,
                        }
                    }
                    _ => {
                        let mut target = Target::of(&origin);
                        target.sudo = meta.sudo;
                        // The answer is tried with what this save already chose.
                        this.update_in(cx, |this, window, cx| {
                            if let Some(doc) = this.docs.iter_mut().find(|d| d.id == id) {
                                if let Some(remote) = doc.remote.as_mut() {
                                    remote.sudo = meta.sudo;
                                }
                            }
                            this.remote_failed(error, target, Then::Save { doc: id.clone(), close }, window, cx)
                        })
                        .ok();
                        return;
                    }
                }
            }
            this.update(cx, |this, cx| this.set_status("Nicht gespeichert.", cx)).ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn remote_saved(&mut self, id: &str, meta: &RemoteWriteMeta, stamp: RemoteStamp, text: &str, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.docs.iter().position(|d| d.id == id) else { return };
        // Typing during the upload is newer than what reached the server.
        let unchanged = self.docs[ix].text(cx) == text;
        let doc = &mut self.docs[ix];
        let Some(origin) = doc.remote.as_mut() else { return };
        origin.stamp = Some(stamp);
        origin.sudo = meta.sudo;
        origin.encoding = meta.encoding.clone();
        let shown = format!("Gespeichert · {}:{}", origin.host_name, origin.path);
        if unchanged {
            doc.dirty = false;
        }
        doc.draft_stale = true;
        self.status = shown.into();
        self.cheer_saved(cx);
        self.schedule_persist(cx);
        if close && unchanged {
            self.remove_doc(ix, window, cx);
        }
        cx.notify();
    }

    /// Reads a server tab's file into it again; unsaved changes give way, as
    /// for a local file.
    pub(crate) fn reload_remote(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.docs.iter().find(|d| d.id == id).and_then(|d| d.remote.clone()) else { return };
        self.set_status(format!("Lade {} neu…", origin.name()), cx);
        let (host, sudo, path, encoding) = (origin.host_id, origin.sudo, origin.path.clone(), origin.encoding.clone());
        let work = sftp(move |remote| async move { remote.read(host, &path, sudo, Some(&encoding)).await });
        cx.spawn_in(window, async move |this, cx| {
            let read = work.await;
            this.update_in(cx, |this, window, cx| match read {
                Ok(loaded) => {
                    let Some(ix) = this.docs.iter().position(|d| d.id == id) else { return };
                    let doc = &mut this.docs[ix];
                    doc.body = Body::Parked(loaded.file.text);
                    doc.marks = None;
                    doc.dirty = false;
                    doc.draft_stale = true;
                    if let Some(remote) = doc.remote.as_mut() {
                        remote.stamp = Some(loaded.remote);
                        remote.eol = loaded.file.eol;
                        remote.bom = loaded.file.bom;
                    }
                    this.status = format!("Neu geladen von {}", origin.host_name).into();
                    if ix == this.active {
                        this.activate(ix, window, cx);
                    }
                    this.schedule_persist(cx);
                    cx.notify();
                }
                Err(error) => this.remote_failed(error, Target::of(&origin), Then::Reload { doc: id.clone() }, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The server's text in a new, clean tab, for Plugins › Vergleichen.
    fn remote_server_copy(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.docs.iter().find(|d| d.id == id).and_then(|d| d.remote.clone()) else { return };
        let (host, sudo, path, encoding) = (origin.host_id, origin.sudo, origin.path.clone(), origin.encoding.clone());
        let work = sftp(move |remote| async move { remote.read(host, &path, sudo, Some(&encoding)).await });
        cx.spawn_in(window, async move |this, cx| {
            let read = work.await;
            this.update_in(cx, |this, window, cx| match read {
                Ok(loaded) => {
                    let doc = Doc {
                        id: session::new_id(),
                        name: format!("{} (Server)", origin.name()),
                        file: None,
                        body: Body::Parked(loaded.file.text),
                        dirty: false,
                        draft_stale: false,
                        marks: None,
                        remote: None,
                    };
                    this.push_doc(doc, window, cx);
                    this.set_status("Server-Version geöffnet · Plugins › Vergleichen zeigt die Unterschiede", cx);
                }
                Err(error) => this.remote_message(describe(&error, &origin.host_name), cx),
            })
            .ok();
        })
        .detach();
    }

    // ---- questions ------------------------------------------------------------------

    /// Turns an engine error into the next question, or says what went wrong.
    pub(crate) fn remote_failed(&mut self, error: RemoteError, target: Target, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let ask = match error.kind {
            "passwordRequired" | "authRejected" => Some(AskKind::Password),
            "passphraseRequired" => Some(AskKind::Passphrase),
            "sudoPasswordRequired" | "sudoPasswordRejected" => Some(AskKind::Sudo),
            _ => None,
        };
        if let Some(kind) = ask {
            if self.remote.panel.is_none() {
                self.remote.panel = Some(RemotePanel::new(window, cx));
            }
            self.remote.open = true;
            let rejected = matches!(error.kind, "authRejected" | "sudoPasswordRejected");
            let Some(panel) = self.panel() else { return };
            panel.busy = None;
            panel.message = rejected.then(|| "Abgelehnt, bitte noch einmal.".into());
            panel.ask = Some((kind, target.host_id, target.host_name, then));
            panel.view = View::Ask;
            let secret = panel.secret.clone();
            secret.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
            cx.notify();
            return;
        }
        match error.kind {
            "hostKeyUnknown" => {
                let Some(key) = error.host_key.clone() else { return };
                self.remote_busy(None, cx);
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &format!("{} zum ersten Mal verbinden?", target.host_name),
                    Some(&format!(
                        "Der Server zeigt diesen Schlüssel:\n{} {}\n\n{}\n\nNur vertrauen, wenn er stimmt (z. B. mit UwUSSH oder beim Admin prüfen).",
                        key.algorithm, key.fingerprint, key.randomart
                    )),
                    &["Vertrauen und verbinden", "Abbrechen"],
                    cx,
                );
                cx.spawn_in(window, async move |this, cx| {
                    if answer.await != Ok(0) {
                        return;
                    }
                    let (host, fingerprint) = (target.host_id, key.fingerprint.clone());
                    let trusted = blocking(move |remote| remote.trust_host_key(host, &fingerprint)).await;
                    this.update_in(cx, |this, window, cx| match trusted {
                        Ok(()) => this.remote_redo(then, window, cx),
                        Err(error) => this.remote_message(describe(&error, &target.host_name), cx),
                    })
                    .ok();
                })
                .detach();
            }
            "signInRequired" => {
                self.open_remote(&OpenRemote, window, cx);
            }
            _ => self.remote_message(describe(&error, &target.host_name), cx),
        }
    }

    fn remote_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let Some((kind, host, _, then)) = panel.ask.take() else { return };
        let typed = Zeroizing::new(panel.secret.read(cx).value().to_string());
        let secret = panel.secret.clone();
        secret.update(cx, |input, cx| input.set_value("", window, cx));
        panel.view = if panel.host.is_some() { View::Browse } else { View::Hosts };
        let (login, sudo) = match kind {
            AskKind::Sudo => (None, Some(typed)),
            AskKind::Password | AskKind::Passphrase => (Some(typed), None),
        };
        match hub() {
            Ok(hub) => hub.remote.answer(host, login, sudo),
            Err(error) => return self.remote_message(describe(&error, ""), cx),
        }
        // A question asked while saving or reloading a tab: the panel was only
        // the place to type the answer.
        if matches!(then, Then::Save { .. } | Then::Reload { .. }) {
            self.remote.open = false;
        }
        self.remote_redo(then, window, cx);
    }

    fn remote_cancel_ask(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.panel() {
            panel.ask = None;
            panel.view = if panel.host.is_some() { View::Browse } else { View::Hosts };
        }
        cx.notify();
    }

    fn remote_redo(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        match then {
            Then::List(target, path) => self.remote_list_on(target, path, window, cx),
            Then::Open(target, path) => self.remote_open_file(target, path, window, cx),
            Then::Save { doc, close } => self.save_remote(doc, close, window, cx),
            Then::Reload { doc } => self.reload_remote(doc, window, cx),
        }
    }

    // ---- drawing ----------------------------------------------------------------

    pub(crate) fn render_remote(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.remote.open {
            return None;
        }
        let panel = self.remote.panel.as_ref()?;
        let theme = cx.theme();
        let (muted, border, bar, hover, danger) = (theme.muted_foreground, theme.border, theme.tab_bar, theme.list_hover, theme.danger);

        let title = match (&panel.view, &panel.host) {
            (View::Browse | View::Ask, Some(host)) => format!("Server · {} ({}@{})", host.name, host.username, host.address),
            _ => "Von Server öffnen".to_owned(),
        };
        let header = h_flex()
            .px_2()
            .py_0p5()
            .gap_2()
            .items_center()
            .bg(bar)
            .border_t_1()
            .border_b_1()
            .border_color(border)
            .text_xs()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(panel.signed_in_as.clone().map(|email| div().text_color(muted).child(email)))
            .children(panel.busy.clone().map(|busy| div().text_color(muted).child(busy)))
            .child(div().flex_1())
            .when(panel.view == View::Browse, |row| {
                row.child(Button::new("remote-hosts").label("Server").xsmall().ghost().on_click(cx.listener(|this, _, _, cx| {
                    if let Some(panel) = this.panel() {
                        panel.view = View::Hosts;
                    }
                    cx.notify();
                })))
            })
            .when(matches!(panel.view, View::Hosts | View::Browse), |row| {
                row.child(
                    Button::new("remote-sign-out")
                        .label("Abmelden")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| this.remote_sign_out(window, cx))),
                )
            })
            .child(
                Button::new("remote-close")
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .tooltip("Schließen")
                    .on_click(cx.listener(|this, _, _, cx| this.remote_close(cx))),
            );

        let message = panel.message.clone().map(|text| div().px_2().py_1().text_xs().text_color(danger).child(text));

        let body: AnyElement = match panel.view {
            View::SignIn => v_flex()
                .p_2()
                .gap_2()
                .max_w(px(420.))
                .child(div().text_sm().child("Mit deinem UwULock-Konto anmelden; die Server sind die aus UwUSSH."))
                .child(Input::new(&panel.server_url).small())
                .child(Input::new(&panel.email).small())
                .child(Input::new(&panel.password).small())
                .child(h_flex().child(
                    Button::new("remote-sign-in")
                        .primary()
                        .small()
                        .label("Anmelden")
                        .on_click(cx.listener(|this, _, window, cx| this.remote_sign_in(window, cx))),
                ))
                .into_any_element(),
            View::TwoFactor => {
                let methods = panel
                    .methods
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.supported)
                    .map(|(ix, method)| {
                        let label = match (method.kind, &method.hint) {
                            ("email", Some(hint)) => format!("Code per E-Mail ({hint})"),
                            ("email", None) => "Code per E-Mail".to_owned(),
                            ("authenticator", _) => "Authenticator-App".to_owned(),
                            (kind, _) => kind.to_owned(),
                        };
                        Button::new(("remote-method", ix))
                            .label(label)
                            .xsmall()
                            .outline()
                            .toggled(ix == panel.method)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(panel) = this.panel() {
                                    panel.method = ix;
                                }
                                cx.notify();
                            }))
                    })
                    .collect::<Vec<_>>();
                let email = panel.methods.get(panel.method).is_some_and(|m| m.kind == "email");
                v_flex()
                    .p_2()
                    .gap_2()
                    .max_w(px(420.))
                    .child(div().text_sm().child("Zweiter Schritt der Anmeldung"))
                    .child(h_flex().gap_1().children(methods))
                    .child(Input::new(&panel.code).small())
                    .child(Checkbox::new("remote-remember").label("Dieses Gerät merken").checked(panel.remember).on_click(cx.listener(
                        |this, on: &bool, _, cx| {
                            if let Some(panel) = this.panel() {
                                panel.remember = *on;
                            }
                            cx.notify();
                        },
                    )))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("remote-confirm")
                                    .primary()
                                    .small()
                                    .label("Bestätigen")
                                    .on_click(cx.listener(|this, _, window, cx| this.remote_sign_in(window, cx))),
                            )
                            .when(email, |row| {
                                row.child(
                                    Button::new("remote-send-code")
                                        .small()
                                        .outline()
                                        .label("Code senden")
                                        .on_click(cx.listener(|this, _, window, cx| this.remote_send_code(window, cx))),
                                )
                            }),
                    )
                    .into_any_element()
            }
            View::Ask => {
                let (kind, name) = panel.ask.as_ref().map_or((AskKind::Password, String::new()), |(kind, _, name, _)| (*kind, name.clone()));
                let label = match kind {
                    AskKind::Password => format!("Passwort für {name}"),
                    AskKind::Passphrase => format!("Passphrase des Schlüssels für {name}"),
                    AskKind::Sudo => format!("sudo-Passwort auf {name}"),
                };
                v_flex()
                    .p_2()
                    .gap_2()
                    .max_w(px(420.))
                    .child(div().text_sm().child(label))
                    .child(Input::new(&panel.secret).small())
                    .child(div().text_xs().text_color(muted).child("Gilt nur, bis UwUNotes beendet wird; gespeichert wird es nicht."))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("remote-answer")
                                    .primary()
                                    .small()
                                    .label("Verbinden")
                                    .on_click(cx.listener(|this, _, window, cx| this.remote_answer(window, cx))),
                            )
                            .child(
                                Button::new("remote-ask-cancel")
                                    .small()
                                    .ghost()
                                    .label("Abbrechen")
                                    .on_click(cx.listener(|this, _, _, cx| this.remote_cancel_ask(cx))),
                            ),
                    )
                    .into_any_element()
            }
            View::Hosts => {
                let entity = cx.entity();
                let rows = panel.hosts.len();
                let list = uniform_list("remote-hosts", rows, move |range, _, cx| {
                    let this = entity.read(cx);
                    let Some(panel) = this.remote.panel.as_ref() else { return Vec::new() };
                    range
                        .filter_map(|ix| {
                            let host = panel.hosts.get(ix)?;
                            let entity = entity.clone();
                            let group = host.group.clone().map(|g| format!("{g} › ")).unwrap_or_default();
                            Some(
                                h_flex()
                                    .id(ix)
                                    .w_full()
                                    .px_2()
                                    .h(px(22.))
                                    .gap_2()
                                    .items_center()
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(hover))
                                    .on_click(move |_, window, cx| entity.update(cx, |this, cx| this.remote_pick_host(ix, window, cx)))
                                    .child(div().flex_none().child(format!("{group}{}", host.name)))
                                    .child(div().text_color(muted).child(format!("{}@{}:{}", host.username, host.address, host.port)))
                                    .into_any_element(),
                            )
                        })
                        .collect()
                })
                .flex_1();
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex().px_2().py_1().gap_2().child(div().text_xs().text_color(muted).child("Server wählen")).child(div().flex_1()).child(
                            Button::new("remote-refresh-hosts")
                                .label("Liste aktualisieren")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| this.remote_load_hosts(true, window, cx))),
                        ),
                    )
                    .child(list)
                    .into_any_element()
            }
            View::Browse => {
                let entity = cx.entity();
                let rows = panel.listing.as_ref().map_or(0, |l| l.entries.len());
                let list = uniform_list("remote-entries", rows, move |range, _, cx| {
                    let this = entity.read(cx);
                    let Some(listing) = this.remote.panel.as_ref().and_then(|p| p.listing.as_ref()) else { return Vec::new() };
                    range
                        .filter_map(|ix| {
                            let entry = listing.entries.get(ix)?;
                            let entity = entity.clone();
                            let (mark, name) = match entry.kind {
                                EntryKind::Dir => ("▸", format!("{}/", entry.name)),
                                EntryKind::Link => ("↪", entry.name.clone()),
                                EntryKind::File | EntryKind::Other => (" ", entry.name.clone()),
                            };
                            let size = (entry.kind == EntryKind::File).then(|| human_size(entry.size)).unwrap_or_default();
                            Some(
                                h_flex()
                                    .id(ix)
                                    .w_full()
                                    .px_2()
                                    .h(px(20.))
                                    .gap_2()
                                    .items_center()
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(hover))
                                    .on_click(move |_, window, cx| entity.update(cx, |this, cx| this.remote_click_entry(ix, window, cx)))
                                    .child(div().w(px(12.)).flex_none().text_color(muted).child(mark))
                                    .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(name))
                                    .child(div().flex_none().text_color(muted).child(size))
                                    .into_any_element(),
                            )
                        })
                        .collect()
                })
                .track_scroll(&panel.scroll)
                .flex_1();
                let tools = h_flex()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("remote-up")
                            .icon(IconName::ArrowUp)
                            .xsmall()
                            .ghost()
                            .tooltip("Übergeordneter Ordner")
                            .on_click(cx.listener(|this, _, window, cx| this.remote_up(window, cx))),
                    )
                    .child(div().flex_1().min_w(px(200.)).child(Input::new(&panel.path).small()))
                    .child(
                        Button::new("remote-go")
                            .label("Anzeigen")
                            .xsmall()
                            .outline()
                            .tooltip("Ordner anzeigen (Enter)")
                            .on_click(cx.listener(|this, _, window, cx| this.remote_go_to_typed(window, cx))),
                    )
                    .child(
                        Button::new("remote-open")
                            .label("Datei öffnen")
                            .xsmall()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.remote_open_typed(window, cx))),
                    )
                    .child(Checkbox::new("remote-sudo").label("als root (sudo)").checked(panel.sudo).on_click(cx.listener(
                        |this, on: &bool, window, cx| this.remote_toggle_sudo(*on, window, cx),
                    )));
                v_flex().flex_1().min_h_0().child(tools).child(list).into_any_element()
            }
        };

        Some(
            v_flex()
                .h(px(260.))
                .flex_none()
                .child(header)
                .children(message)
                .child(v_flex().flex_1().min_h_0().child(body))
                .into_any_element(),
        )
    }
}

/// A question with buttons, from inside a task; `None` when the window is gone.
async fn ask(
    this: &WeakEntity<Notes>,
    cx: &mut AsyncWindowContext,
    title: String,
    detail: String,
    answers: &'static [&'static str],
) -> Option<usize> {
    let answer = this
        .update_in(cx, move |_, window, cx| window.prompt(PromptLevel::Warning, &title, Some(&detail), answers, cx))
        .ok()?;
    answer.await.ok()
}

fn human_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
mod tests {
    use super::human_size;

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(human_size(12), "12 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(3 * 1_048_576), "3.0 MB");
    }
}
