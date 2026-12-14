# Dateien auf Servern (SFTP) – Vertrag

Stand 12.12.2026, Branch `feat/sftp`. Ersatz für NppFTP: Datei auf einem Server öffnen, bearbeiten, speichern wie lokal.
Zugänge kommen aus UwULock (Suite-Space `ssh`, dieselben Server wie in UwUSSH). Nur SFTP.

> **Stand 14.12.2026: native App.** Die Tauri-Anbindung (§5, §7, §8) aus `feat/sftp` wurde nicht übernommen, weil
> `apps/native` die Tauri-App ersetzt. Das Crate `uwunotes-remote` ist unverändert. In `apps/native/src/remote_ui.rs`:
> Datei › „Von Server öffnen…“ (Strg+Alt+O) öffnet ein Panel über der Statuszeile (Anmeldung mit 2FA, Serverliste,
> Ordner, Pfadfeld, „als root (sudo)“). Speichern fragt bei `permission` nach sudo, bei `changed` nach Überschreiben /
> Server-Version laden / Server-Version in neuem Tab, bei `unmappable` nach UTF-8. Host-Key, Passwort, Passphrase und
> sudo-Passwort werden gefragt und der Vorgang danach wiederholt. tokio-Runtime und Store entstehen beim ersten Gebrauch,
> nie beim Start. Server-Tabs liegen im Session-Dokument unter `extra.remote` (gleiche Form wie bei Tauri) und haben
> immer einen Entwurf; der Start verbindet nie. Der Store liegt im nativen Datenordner (`app.uwunotes.native/remote`),
> die erste Nutzung braucht also eine eigene Anmeldung.

## 1. Entscheidungen

| Thema                                                                       | Entscheidung                                                                                                                                                                                                                                                                             | Grund                                                                                                                                                                                                                                                                                                                                                                                                   |
| --------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Wiederverwendung                                                            | `uwussh-core` (SSH, SFTP, sudo, `SessionManager`), `uwussh-store` (SQLite + Tresor, Hosts, Known Hosts), `uwussh-sync` (`lock::sign_in`, `sync_once`), `uwussh-vault` (`KdfParams`) als git-Dependency                                                                                   | Keine eigene SSH-/Login-Implementierung                                                                                                                                                                                                                                                                                                                                                                 |
| `CLIENT_ID` / `SPACE` fest `"uwussh"` / `"ssh"`                             | So lassen                                                                                                                                                                                                                                                                                | Der `client_id` legt beim UwULock-Server den Space fest, den der Token lesen darf. Mit einer eigenen ID käme Notes nicht an die SSH-Server, also ist `"uwussh"` hier richtig                                                                                                                                                                                                                            |
| `DEVICE_NAME` fest `"UwUSSH"`                                               | `LockDevice { identifier, name: "UwUNotes".into(), kind }` selbst bauen (Felder sind `pub`), nicht `LockDevice::this_system`                                                                                                                                                             | Kleinster Weg, ohne Änderung an UwUSSH. User-Agent bleibt `UwUSSH/0.4.0-…` (offener Punkt)                                                                                                                                                                                                                                                                                                              |
| `device.rs` (OS-Versiegelung) liegt in der UwUSSH-App, nicht in einem Crate | Als `crates/uwunotes-remote/src/seal.rs` kopieren. Service `app.uwunotes.desktop`, Labels `uwunotes/lock-session/device/v1` und `uwunotes/vault-key/device/v1`                                                                                                                           | Nicht anders einbindbar                                                                                                                                                                                                                                                                                                                                                                                 |
| Speichern                                                                   | `SftpClient::upload(overwrite)` wird **nicht** benutzt. Diese Funktion löscht das Ziel, bevor sie neu schreibt: Bricht der Upload ab, ist die Datei weg. Stattdessen: Temp-Datei im selben Ordner hochladen → `chmod` auf den alten Modus → altes Ziel entfernen → `rename` (siehe §6.4) | Inhalt liegt immer vollständig auf dem Server. `rename` von uwussh-core lehnt ein vorhandenes Ziel ab, daher muss das Ziel vorher entfernt werden                                                                                                                                                                                                                                                       |
| Symlinks                                                                    | Beim Öffnen `canonicalize(path)`. Der Tab merkt sich den echten Pfad                                                                                                                                                                                                                     | Speichern ersetzt sonst den Link durch eine Datei                                                                                                                                                                                                                                                                                                                                                       |
| Dateisystem-Trait                                                           | **Kein Trait.** Herkunft als optionales Feld `remote?: RemoteOrigin` am Dokument (fehlt = lokal)                                                                                                                                                                                         | Lokal und Server teilen nur Kodieren und Dekodieren, und das sind freie Funktionen in `uwunotes-fs`. Lokal ist synchrones `std::fs` mit Stamp und Atomic-Replace, Server ist asynchrones SFTP mit Temp+Rename und Rückfragen (Host-Key, Passwort, sudo). Ein Trait müsste zwei Implementierungen einwickeln, ohne Code zu sparen. Ein optionales Feld lässt Sitzungsformat und lokalen Code unverändert |
| Sitzung                                                                     | Keine Rust-Änderung: `SessionDocument.extra` / `StoredSession.extra` (`#[serde(flatten)]`) tragen `remote` und `recentRemote` unverändert durch                                                                                                                                          | Abwärtskompatibel in beide Richtungen                                                                                                                                                                                                                                                                                                                                                                   |
| Mac App Store                                                               | Cargo-Feature `remote` gehört zu `default`, nicht zu `mas`. MAS hat kein `network.client`-Entitlement. Dort gibt es nur `remote_status` mit `available: false`                                                                                                                           | Entitlements bleiben unverändert                                                                                                                                                                                                                                                                                                                                                                        |
| UwULock-Live-Kanal / Sync-Worker                                            | Keiner. `sync_once` läuft beim Anmelden und bei `remote_hosts({refresh:true})` bzw. wenn der letzte Lauf länger als 5 min her ist                                                                                                                                                        | Notes liest fast nur                                                                                                                                                                                                                                                                                                                                                                                    |
| Tresor nach Neustart                                                        | Nach der Anmeldung immer `remember_vault(seal::protect)` (OS-versiegelt). Beim ersten Remote-Aufruf `unlock_remembered_vault(seal::unprotect)`                                                                                                                                           | Kein Masterpasswort bei jedem Start. Wie UwUSSH mit „Tresor merken“                                                                                                                                                                                                                                                                                                                                     |
| Host-Key geändert                                                           | Fehler `hostKeyChanged` mit Warnung, Abbruch. Ersetzen geht **nicht** in Notes, nur in UwUSSH                                                                                                                                                                                            | Vorgabe                                                                                                                                                                                                                                                                                                                                                                                                 |
| Konflikt                                                                    | Vor dem Upload `stat`: mtime+Größe gleich → kein Konflikt. Bei Abweichung die Datei laden und SHA-256 vergleichen: gleicher Inhalt → kein Konflikt (nur angefasst), sonst `changed`                                                                                                      | Keine Fehlalarme nach `touch`                                                                                                                                                                                                                                                                                                                                                                           |
| Autosave                                                                    | Nie für Server-Tabs                                                                                                                                                                                                                                                                      | Stilles Hochladen auf Server ist riskant                                                                                                                                                                                                                                                                                                                                                                |

## 2. Crate-Aufbau

```
crates/uwunotes-remote/
  Cargo.toml
  src/lib.rs        Remote (Zustand), pub API unten, Typen (serde camelCase)
  src/account.rs    Anmelden/Abmelden/Status/sync_once (blockierend), Vorlage UwUSSH lock.rs+sync.rs
  src/connect.rs    prepare(host)→SshTarget, presented keys, trust, Verbindungs-Cache; Vorlage UwUSSH hosts.rs+files.rs
  src/files.rs      list / read / write inkl. Konflikt und Temp+Rename
  src/seal.rs       Kopie UwUSSH device.rs (nur protect/unprotect_lock + protect/unprotect_vault), opened_with-Tests mitkopieren
  src/error.rs      RemoteError + Serialize (Form §4)
  tests/integration/main.rs   einzige Test-Binary: mod files;
  tests/integration/files.rs
  tests/support/file_server.rs   Kopie UwUSSH crates/uwussh-core/tests/support/file_server.rs
apps/desktop/src-tauri/src/remote.rs   dünne Tauri-Commands, spawn_blocking für Store/Sync
```

`Remote` wird faul angelegt (`OnceLock`) beim ersten Command. Store `<config_directory>/remote/servers.db` (`UWUNOTES_DIR` verschiebt ihn mit). Ersatz-Schlüsseldatei von `seal.rs` (ohne Secret Service): `<config_directory>/remote/seal.key`, 0600.

```rust
pub struct Remote {
    dir: PathBuf,
    store: Mutex<Option<Arc<uwussh_store::Store>>>,      // None nach Abmelden
    lock: Mutex<Option<Arc<uwussh_sync::lock::Lock>>>,
    sessions: uwussh_core::SessionManager,
    conns: Mutex<HashMap<(Uuid, bool /*sudo*/), SessionId>>,  // is_closed() → neu verbinden
    presented: Mutex<HashMap<(String, u16), (ObservedHostKey, Instant)>>, // TTL 10 min
    typed: Mutex<HashMap<Uuid, Zeroizing<String>>>,      // getippte Login-Passwörter/Passphrasen, nur RAM
    typed_sudo: Mutex<HashMap<Uuid, Zeroizing<String>>>,
    last_sync: Mutex<Option<(u64 /*ms*/, Option<String> /*Fehler*/)>>,
}
```

`attempt` für `SessionManager::open_files` = `"{hostId}"` bzw. `"{hostId}-root"`.

## 3. Dependencies

Workspace-`Cargo.toml`:

```toml
[workspace.package]
rust-version = "1.89"          # war 1.82; UwUSSH/russh brauchen 1.89

[workspace.dependencies]
uwunotes-remote = { path = "crates/uwunotes-remote" }
uwussh-core  = { git = "https://github.com/MinifyX/UwUSSH-Client", rev = "d459ebd3f153839074dcb263dd1452b6550126c0" }
uwussh-store = { git = "https://github.com/MinifyX/UwUSSH-Client", rev = "d459ebd3f153839074dcb263dd1452b6550126c0" }
uwussh-sync  = { git = "https://github.com/MinifyX/UwUSSH-Client", rev = "d459ebd3f153839074dcb263dd1452b6550126c0" }
uwussh-vault = { git = "https://github.com/MinifyX/UwUSSH-Client", rev = "d459ebd3f153839074dcb263dd1452b6550126c0" }
```

(`uwussh-core` ohne Feature `local-processes`. `uwulock-core` kommt transitiv von MinifyX/UwULock-Client rev 44078ce. Beide Repos sind öffentlich.)

`crates/uwunotes-remote/Cargo.toml`:

- deps: `uwunotes-fs`, `uwussh-core`, `uwussh-store`, `uwussh-sync`, `uwussh-vault`, `serde`, `serde_json`, `thiserror`, `tracing`, `tokio = { version = "1", features = ["fs","io-util","rt","sync","time"] }`, `uuid = { version = "1", features = ["v4","serde"] }`, `zeroize = "1"`, `sha2 = "0.10"`, `tempfile.workspace`
- `[target.'cfg(not(windows))']`: `chacha20poly1305 = "0.10"`, `keyring = { version = "3", features = ["apple-native","sync-secret-service","crypto-rust"] }`, `rand = "0.8"` (wie UwUSSH)
- `[target.'cfg(windows)']`: `windows-sys = { version = "0.59", features = ["Win32_Foundation","Win32_Security_Cryptography"] }`
- dev: `russh = { version = "0.65", default-features = false, features = ["ring","rsa","flate2"] }`, `russh-sftp = "3"`, `tokio` mit `macros,rt-multi-thread,net`, `rand = "0.10"` (Testschlüssel, wie uwussh-core)

Desktop-`Cargo.toml`: `uwunotes-remote = { workspace = true, optional = true }`, `[features] default = ["self-update", "remote"]`, `remote = ["dep:uwunotes-remote"]`.

Linux-Build braucht **`libdbus-1-dev`** (keyring/secret-service): in `.github/workflows/ci.yml` (Zeile 106), `release.yml` (Zeile 279) und im Docker-Prüfbefehl ergänzen. Laufzeit-Abhängigkeit `libdbus-1-3` in `linux-packages.conf.json` prüfen.

## 4. Fehler

Rust (`uwunotes_remote::RemoteError`), manuell serialisiert wie `FsError`:
`{ kind, message, path: string|null, hostKey?: ObservedHostKey, trustedFingerprint?: string }`

| kind                                                                                                  | Quelle                                                                          | Frontend                                                |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ------------------------------------------------------- |
| `notFound` `permission` `changed` `tooLarge` `isDirectory` `notAFile` `unmappable` `encoding` `other` | `FsError` (durchgereicht) + SftpError NotFound/PermissionDenied/Link→`notAFile` | wie lokal. `permission` → sudo-Frage                    |
| `unavailable`                                                                                         | MAS-Build                                                                       | Menüeintrag aus                                         |
| `signInRequired`                                                                                      | nicht angemeldet / Tresor öffnet nicht (`VaultLocked`)                          | Anmeldeformular                                         |
| `wrongPassword`                                                                                       | `LockError::WrongPassword`                                                      | Fehler im Formular                                      |
| `account`                                                                                             | sonstige `LockError` (KeysLost, NoKeyPair, WeakerKdf, Crypto, Store)            | Meldung                                                 |
| `hostGone`                                                                                            | Host-ID nicht mehr im Store                                                     | Meldung                                                 |
| `unreachable`                                                                                         | `SshError::Unreachable`, `TransportError::Unreachable`                          | Meldung                                                 |
| `hostKeyUnknown`                                                                                      | `SshError::UnknownHostKey` (+`hostKey`)                                         | Fingerprint-Frage → `remote_trust_host_key` → erneut    |
| `hostKeyChanged`                                                                                      | `SshError::HostKeyChanged` (+`hostKey`, `trustedFingerprint`)                   | Warnung, Abbruch                                        |
| `passwordRequired`                                                                                    | `SshError::PasswordRequired`                                                    | `askText` → `remote_connect({secret})`                  |
| `passphraseRequired`                                                                                  | `PassphraseRequired` / `PassphraseRejected`                                     | wie oben                                                |
| `authRejected`                                                                                        | `SshError::AuthRejected`                                                        | Passwort-Host: neu fragen, sonst Meldung                |
| `keyRejected`                                                                                         | `SshError::AuthRejected` bei Key-Hosts (Datei oder Tresor)                      | Meldung (keine Frage)                                   |
| `connection`                                                                                          | KeyUnreadable, SessionRefused, Protocol, SftpError Refused/Failed               | Meldung                                                 |
| `sudoPasswordRequired` / `sudoPasswordRejected`                                                       | SftpError                                                                       | `askText` → `remote_connect({sudo:true, sudoPassword})` |
| `sudoRefused`                                                                                         | SudoRefused, NoSftpServer                                                       | Meldung                                                 |

TS (`lib/remote.ts`):

```ts
export type RemoteErrorKind =
  | ApiErrorKind
  | 'unavailable'
  | 'signInRequired'
  | 'wrongPassword'
  | 'account'
  | 'hostGone'
  | 'unreachable'
  | 'hostKeyUnknown'
  | 'hostKeyChanged'
  | 'passwordRequired'
  | 'passphraseRequired'
  | 'authRejected'
  | 'connection'
  | 'sudoPasswordRequired'
  | 'sudoPasswordRejected'
  | 'sudoRefused';
export type ObservedHostKey = {
  algorithm: string;
  fingerprint: string;
  publicKey: string;
  randomart: string;
};
export type RemoteError = {
  kind: RemoteErrorKind;
  message: string;
  path: string | null;
  hostKey?: ObservedHostKey;
  trustedFingerprint?: string;
};
export function asRemoteError(e: unknown): RemoteError; // wie asApiError, behält hostKey/trustedFingerprint
```

## 5. Tauri-Commands

Alle `async`. Store, Sync und Anmeldung (reqwest blocking) laufen in `tauri::async_runtime::spawn_blocking`, SFTP direkt auf der Tokio-Runtime. Passwörter kommen sofort in `Zeroizing<String>` und werden nie geloggt. Fehlertyp immer `RemoteError`.

Typen (Rust `#[serde(rename_all = "camelCase")]`, TS identisch):

```ts
type RemoteStatus = {
  available: boolean;
  signedIn: boolean;
  serverUrl: string | null;
  email: string | null;
  /** UwULock-Sitzung abgelaufen: Server-Liste wird nicht mehr aktualisiert, Verbindungen gehen weiter. */
  sessionEnded: boolean;
  lastSyncMs: number | null;
  syncError: string | null;
};
type TwoFactorInput = { provider: number; code: string; remember: boolean };
type TwoFactorMethod = { provider: number; kind: string; supported: boolean; hint: string | null }; // uwussh_sync
type SignInOutcome =
  | { kind: 'signed-in' }
  | { kind: 'two-factor'; methods: TwoFactorMethod[]; message: string | null };
type RemoteHost = {
  id: string;
  name: string;
  address: string;
  port: number;
  username: string;
  group: string | null;
  os: string | null;
};
type RemoteEntry = {
  name: string;
  path: string;
  kind: 'file' | 'dir' | 'link' | 'other';
  size: number;
  modifiedMs: number | null;
  link: boolean;
}; // = uwussh_core::Entry ohne permissions/owner
type RemoteListing = {
  path: string /* kanonisch */;
  entries: RemoteEntry[]; /* Ordner zuerst, dann Name */
};
type RemoteStamp = { mtimeMs: number; size: number; sha256: string };
type RemoteLoaded = LoadedFile & { remote: RemoteStamp }; // LoadedFile.path = kanonischer Server-Pfad
type RemoteWriteMeta = {
  hostId: string;
  path: string;
  sudo: boolean;
  encoding: string;
  bom: boolean;
  eol: Eol;
  expected: RemoteStamp | null;
  allowUnmappable: boolean;
};
type RemoteSaved = { stamp: RemoteStamp };
```

| Command                  | Parameter (TS)                                                                              | Rückgabe                                                         | Hinweise                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------ | ------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `remote_status`          | –                                                                                           | `RemoteStatus`                                                   | existiert auch im MAS-Build (`available:false`)                                                                                                                                                                                                                                                                                                                                  |
| `remote_sign_in`         | `{ serverUrl: string; email: string; password: string; twoFactor: TwoFactorInput \| null }` | `SignInOutcome`                                                  | `remember_token` aus Store, `LockDevice{name:"UwUNotes"}`, `join_space(…, Joining::SignIn, LockEnrolment{…})` mit versiegelten Tokens, danach `remember_vault` und `sync_once`. Bei `SpaceChanged`: Store-Datei verwerfen (Notes hat keine eigenen Daten) und im selben Aufruf mit dem zurückgegebenen Remember-Token neu anmelden. Nie alte Hosts in einen neuen Space schieben |
| `remote_send_email_code` | `{ serverUrl; email; password }`                                                            | `void`                                                           | `lock::send_email_code`                                                                                                                                                                                                                                                                                                                                                          |
| `remote_sign_out`        | –                                                                                           | `void`                                                           | alle Verbindungen schließen, `typed*` leeren, `servers.db{,-wal,-shm}` löschen                                                                                                                                                                                                                                                                                                   |
| `remote_hosts`           | `{ refresh: boolean }`                                                                      | `RemoteHost[]`                                                   | `sync_once`, wenn `refresh` oder der letzte Lauf über 5 min her ist. Ein Sync-Fehler landet nur in `status.syncError`, die Liste kommt trotzdem. Sortiert nach group, name                                                                                                                                                                                                       |
| `remote_trust_host_key`  | `{ hostId: string; fingerprint: string }`                                                   | `void`                                                           | nur, wenn genau dieser Key in den letzten 10 min präsentiert wurde **und** für address:port noch keiner bekannt ist; sonst `other`. `store.trust_host_key(…)` (wird gesynct, UwUSSH sieht ihn)                                                                                                                                                                                   |
| `remote_connect`         | `{ hostId: string; sudo: boolean; secret: string \| null; sudoPassword: string \| null }`   | `{ home: string \| null }`                                       | Antwort auf eine Frage. Hält `secret`/`sudoPassword` für die Laufzeit in `typed*`. sudo-Passwort-Reihenfolge wie UwUSSH: getippt → gespeichertes Host-Passwort → Login-Passwort                                                                                                                                                                                                  |
| `remote_disconnect`      | `{ hostId: string }`                                                                        | `void`                                                           | schließt beide Verbindungen und `abandon_ssh(attempt)`                                                                                                                                                                                                                                                                                                                           |
| `remote_list`            | `{ hostId: string; path: string; sudo: boolean }`                                           | `RemoteListing`                                                  | `path` `""` oder `~` → Home (`canonicalize(".")`). Verbindet bei Bedarf selbst                                                                                                                                                                                                                                                                                                   |
| `remote_read`            | `{ hostId: string; path: string; sudo: boolean; encoding: string \| null }`                 | **framed** (`raw_ipc::framed`): Header `RemoteLoaded`, Body Text | `canonicalize` → `not_a_link` (Datei? sonst `isDirectory`/`notAFile`) → Größe ≤ `MAX_FILE_BYTES` → `download` in `tempfile::tempdir()` → Bytes → `uwunotes_fs::decode_bytes`. TS: `unframe<RemoteLoaded>(await invoke<RawBody>(…))`                                                                                                                                              |
| `remote_write`           | Raw-Request wie `write_text_file`: Header `RemoteWriteMeta`, Body Text                      | `RemoteSaved`                                                    | Ablauf §6.4                                                                                                                                                                                                                                                                                                                                                                      |

Events: **keine**. Das Frontend fragt `remote_status` nach jedem Anmelde-Command neu ab.

`lib.rs`: `mod remote;`, die Commands in `generate_handler!` hinter `#[cfg(feature = "remote")]`, `remote::remote_status` ohne cfg (die Stub-Version liegt in `remote.rs` hinter `#[cfg(not(feature = "remote"))]`). Kein neuer Eintrag in `capabilities/default.json` nötig (App-Commands). `menu.rs` bleibt unverändert: das native Menü wird aus `lib/menus.ts` gebaut.

### Ergänzungen in `uwunotes-fs` (nur neue pub fns, keine Signatur ändert sich)

```rust
// read.rs: Ende von read_file (ab `let detected = …`) herausgelöst; read_file ruft es auf.
pub fn decode_bytes(display_path: String, bytes: &[u8], stamp: FileStamp, forced: Option<&str>) -> FsResult<LoadedFile>;
// write.rs: Kodierteil von write_file herausgelöst (Label prüfen, normalise, apply_eol, encode_checked, Unmappable); write_file ruft es auf.
pub fn encode_text(path_for_errors: &Path, text: &str, encoding_label: &str, bom: bool, eol: Eol, allow_unmappable: bool) -> FsResult<Vec<u8>>;
```

Re-export in `lib.rs`. Tests in `crates/uwunotes-fs/tests/encoding.rs` (bestehende Binary).

## 6. Abläufe

### 6.1 Anmelden

Dialog „Von Server öffnen…“ → `remote_status`. Bei `!signedIn` oder `signInRequired`: Formular (Server-Adresse, E-Mail, Masterpasswort) → `remote_sign_in`. Bei `two-factor`: Methode + Code + „Dieses Gerät merken“ (`remember`). E-Mail-Methode: Knopf „Code senden“ → `remote_send_email_code`. Danach `signed-in` → Host-Liste.
Rust: `known()` + `remember_token()` aus dem Store. Refresh-Token und Remember-Token werden versiegelt (`seal::protect_lock`) und im Store abgelegt, `keeping(keeper)` speichert neue Refresh-Tokens versiegelt.

### 6.2 Host wählen, Host-Key, Login

`remote_hosts` → Liste. Klick → `remote_list({hostId, path:'', sudo:false})`. Jedes Command verbindet bei Bedarf selbst (`prepare` wie UwUSSH `hosts.rs::prepare`: Key oder Passwort aus dem Tresor, `trusted_fingerprint` aus `known_host`).
Gemeinsame Rückfrage-Schleife im Frontend `withRemote(hostId, sudo, op)`, höchstens 4 Runden:

- `hostKeyUnknown`: `ask` mit Server, Algorithmus und `SHA256:…`-Fingerprint (Randomart monospace) [Vertrauen und verbinden / Abbrechen] → `remote_trust_host_key` → `op` erneut
- `hostKeyChanged`: `ask` mit Warnung, altem und neuem Fingerprint, Hinweis „In UwUSSH prüfen und ersetzen“ [OK] → Abbruch
- `passwordRequired` / `passphraseRequired` / `authRejected` (Passwort-Host): `askText` (Passwortfeld) → `remote_connect({secret})` → `op`. Rust nimmt das Getippte vor dem Tresor (Tresor-Passwort nach `authRejected`, Passphrase eines Tresor-Keys); ein abgelehnter Key kommt als `keyRejected` und wird nicht gefragt.
- `sudoPasswordRequired` / `sudoPasswordRejected`: `askText` → `remote_connect({sudo:true, sudoPassword})` → `op`
- `signInRequired` → Anmeldeformular

### 6.3 Öffnen

Dialog mit (a) Ordnerbrowser (`remote_list`, Klick auf Ordner = hinein, „..“, Klick auf Datei = öffnen), (b) Pfadfeld (Enter: Ordner → browsen, sonst öffnen), (c) „Zuletzt geöffnet“ (`recentRemote`).
Öffnen → `remote_read` → bei `permission`: `ask` „Mit sudo öffnen?“ → erneut mit `sudo:true`. Ist derselbe `hostId`+`path` schon offen → diesen Tab zeigen. Sonst `openLoadedFile`, dann `patchMeta(id, { remote })` (Herkunft siehe §7), `rememberRemote(...)`.

### 6.4 Speichern (`remote_write`, Rust)

1. Verbindung (`sudo` laut Meta).
2. `attrs = not_a_link(path)`. `NotFound` → neue Datei, Modus 0o644. `Link` → `changed`.
3. Ist `expected` gesetzt und (mtime, Größe) ≠ expected: Datei laden, SHA-256 bilden. Weicht der Hash ab → `changed` (nichts geschrieben).
4. `bytes = uwunotes_fs::encode_text(…)` (`unmappable` vor jedem Schreiben).
5. Privater Ordner `.<name>.uwunotes-<8 hex>` neben der Datei anlegen (`mkdir`) und **vor** jedem Schreiben auf 0o700 setzen. Unter sudo gehört er root, daher nimmt `chmod_as_root` darin auch dann an, wenn der umgebende Ordner einem anderen User gehört (z. B. `/var/www/html` von `www-data`). Neue Inhalte als `<ordner>/new` hochladen (`upload`, `overwrite=false`). `PermissionDenied` → `permission`.
6. `chmod(new, attrs.permissions & 0o7777)` (bei sudo `FileSession::chmod`). Bis dahin ist der Inhalt nur für den Besitzer des privaten Ordners lesbar.
7. Falls das Ziel existiert: `rename(path → <ordner>/old)`, dann `rename(new → path)`, dann privaten Ordner löschen. Scheitert das zweite `rename`: `old` zurück nach `path`, Ordner löschen, Fehler. Scheitert auch das: Fehler `other` mit beiden Pfaden, Ordner bleibt stehen. Bei Fehlern in 5–6 oder beim ersten `rename`: Ordner entfernen, Original unverändert.
8. `stat` → `RemoteSaved{ stamp: {mtimeMs, size, sha256(bytes)} }`.

Frontend (`saveNow`-Zweig für `meta.remote`, gleiche Schleife wie lokal):

- `unmappable` → bestehender Dialog
- `permission` und `!remote.sudo` → `ask` „Mit sudo speichern?“, Text: „Die Datei gehört danach root.“ [Mit sudo speichern / Abbrechen] → erneut mit `sudo:true`, bei Erfolg `remote.sudo = true` am Tab
- `changed` → `ask` „Die Datei auf dem Server hat sich geändert“ [Trotzdem überschreiben (danger) / Server-Version laden / Unterschiede zeigen / Abbrechen]:
  überschreiben → erneut mit `expected:null`. Laden → `remote_read` + `markReloaded`. Unterschiede → `remote_read`, Text als neuer Tab `"{name} (Server)"` (`openUntitled` + Name) in den Nachbar-Pane (`splitActivePane`/`moveTabToPane`), dann `startCompare()` aus `lib/compare.ts`. Es wird nichts gespeichert.
- Erfolg: `patchMeta(id,{ remote:{…stamp}, dirty:false })` + gespeicherten Text setzen (wie `markSaved`, aber `path` bleibt `null`). Draft wird nicht gelöscht, sondern neu geschrieben (§6.6).
- „Speichern unter…“ auf Server-Tab: bestehender lokaler Picker. Danach ist der Tab lokal (`remote` entfernen). „Kopie speichern unter“ bleibt unverändert.
- `autosave`, `checkDiskChanges` (Fokus-Polling), Zeitreise-Snapshots (`history.ts`): Server-Tabs **überspringen**.
- Neu laden / Kodierung wechseln (`reloadDoc`, `reopenWithEncoding`): bei `remote` über `remote_read({encoding})`.

### 6.5 sudo

Pro Host zwei gecachte Verbindungen (`sudo` false/true). `sudo:true` öffnet `Elevation::Root`. Der Tab merkt sich `remote.sudo` und nutzt ihn bei jedem weiteren Lesen und Schreiben.

### 6.6 Neustart

- Server-Tabs schreiben **immer** einen Draft (auch sauber, nach Öffnen/Speichern/Neu laden), denn es gibt keine lokale Datei. `prune_drafts` behält Drafts aller offenen Dokumente, Rust bleibt unverändert.
- Restore: Eintrag mit `remote` → `readDraft(docId)`. Kein Draft → Tab verwerfen + Toast. Sonst Dokument mit `path:null`, `untitled:null`, `name` aus Eintrag, `remote` und `dirty` aus Eintrag. Kein Netzwerk beim Start.
- Speichern und Neu laden verbinden neu (Verbindung lazy, Tresor via `unlock_remembered_vault`). Konfliktprüfung über das gespeicherte `remote.stamp`.

## 7. Herkunft am Tab (Frontend-Felder)

```ts
// lib/remote.ts
export type RemoteOrigin = {
  hostId: string;
  /** Anzeigename zum Zeitpunkt des Öffnens, damit Titel/Tooltip ohne Login gehen. */
  hostName: string;
  /** Kanonischer Server-Pfad. */
  path: string;
  sudo: boolean;
  /** Stand beim letzten Lesen/Schreiben; null nach Restore ohne Stamp. */
  stamp: RemoteStamp | null;
};
export type RemoteRecent = { hostId: string; hostName: string; path: string };
```

- `DocMeta.remote?: RemoteOrigin` (fehlt = lokal). Server-Tab: `path: null`, `untitled: null`, `name = basename(path)`.
- `SessionDocument.remote?: RemoteOrigin` (optional, nur gesetzt, wenn vorhanden. Rust trägt es in `extra`).
- `TrashNote.remote?` ebenso: Ein Server-Tab mit ungespeicherten Änderungen geht beim Schließen in den Notiz-Papierkorb und kommt mit Herkunft und Stamp zurück (Rust trägt es in `extra`, die Seite prüft es per `sanitizeRemoteOrigin`).
- `StoredSession.recentRemote?: RemoteRecent[]` (höchstens 10, neueste zuerst, Duplikate per hostId+path).
- Anzeige: Tab-Tooltip `"{hostName}: {path}"` (+ „ (sudo)“), kleines Server-Icon aus `ICONS` (@uwusuite/design) im Tab, Statusleiste `"{hostName}:{path}"`, Fenstertitel wie Tab-Tooltip.
- Prüfen (Frontend), damit `path === null` nicht als Notiz gilt: `notebook.ts`/`NotebookView` (Server-Tabs keine Notizen), `note-title`-Benennung, `session.ts` (`untitled`-Nummer nur ohne `remote`), `git.ts`, `print.ts`, `FileTree`, `project-search.ts`, `bookmarks.ts`, `languages.ts` (Sprache nach `name`).

Abweichungen Frontend (umgesetzt):

- `RemoteOrigin`, `RemoteRecent` und alle Command-Wrapper liegen in `lib/api.ts` (dort hängen `SessionDocument`/`StoredSession` dran, und `api.ts` ist die einzige Datei mit `invoke`). `lib/remote.ts` re-exportiert die Typen und hält `withRemote`, Öffnen, Speichern, Neu laden, Vergleich und die Zuletzt-Liste.
- `isNote(meta)` in `lib/documents.ts` ersetzt die `path === null`-Prüfungen für Notizen. `remoteTitle`/`remoteLabel` liegen ebenfalls dort, damit `workspace.ts` nicht `remote.ts` importiert.
- Host-Key-Nachfrage zeigt Algorithmus und Fingerprint, kein Randomart (Prompt-Text ist kein Monospace).
- Ordner werden ohne sudo gelistet; sudo gibt es nur beim Öffnen und Speichern einer Datei.

## 8. Menü und Dialog

- `lib/commands.ts`: Command `file.openRemote`, Titel `t('Von Server öffnen…')`, Gruppe Datei, `enabled` = `remoteAvailable` (einmal `remote_status().available` beim Start), `run: () => openDialog('remote')`. `DialogName` um `'remote'` erweitern.
- `lib/menus.ts` `fileMenu()`: direkt nach `c('file.open', …)` im Untermenü „Öffnen“ **und** als eigener Eintrag nach `file.openFolder`: `c('file.openRemote', t('Von Server öffnen…'))`.
- Dialog `components/RemoteDialog.tsx` mit `Dialog`, `Field`, `TextInput`, `Button`, `Spinner`, `EmptyState`, `Hint`, `Icon`/`ICONS` aus `@uwusuite/design`. Fußzeile: angemeldet als E-Mail · „Abmelden“ · „Aktualisieren“ (`remote_hosts({refresh:true})`).
- Alle Texte über `t()`, Englisch in `apps/desktop/src/i18n/en/remote.json` (in `i18n/en/index.ts` einhängen). `node scripts/check-i18n.mjs` grün.

## 9. Wer fasst was an (keine Überschneidung)

| Backend-Agent                                                                                                  | Frontend-Agent                                                                                                                                                                                                           |
| -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Cargo.toml` (Workspace), `Cargo.lock`                                                                         | `apps/desktop/src/lib/remote.ts` (neu: Typen, Wrapper, `withRemote`, open/save/reload/recent)                                                                                                                            |
| `crates/uwunotes-remote/**` (neu)                                                                              | `apps/desktop/src/components/RemoteDialog.tsx` (neu)                                                                                                                                                                     |
| `crates/uwunotes-fs/src/{read,write,lib}.rs`, `crates/uwunotes-fs/tests/encoding.rs` (nur Ergänzungen §5)      | `apps/desktop/src/i18n/en/remote.json` (neu), `i18n/en/index.ts`                                                                                                                                                         |
| `apps/desktop/src-tauri/Cargo.toml`, `src/remote.rs` (neu), `src/lib.rs`, `src/menu.rs` (keine Änderung nötig) | `lib/documents.ts`, `lib/files.ts`, `lib/session.ts`, `lib/api.ts` (`SessionDocument.remote?`, `StoredSession.recentRemote?`), `lib/commands.ts`, `lib/menus.ts`, `lib/history.ts`, `lib/notebook.ts`, übrige Stellen §7 |
| `.github/workflows/ci.yml`, `release.yml` (libdbus-1-dev), `apps/desktop/src-tauri/linux-packages.conf.json`   | `components/TabBar.tsx`, `StatusBar.tsx`, Dialog-Host (wo `openDialog`-Dialoge gerendert werden), Tests `lib/*.test.ts`                                                                                                  |
| `docs/remote-files.md` (nur Abschnitt 10 aktualisieren)                                                        | –                                                                                                                                                                                                                        |

Frontend arbeitet gegen diesen Vertrag ohne Backend-Build. Für Vitest `invoke` mocken wie in bestehenden Tests.

## 10. Tests und Prüfung

- `cargo test -p uwunotes-remote`: Fake-SFTP-Server auf `127.0.0.1:0` (Harness wie UwUSSH `tests/integration/files.rs::start`, Ordner = tempdir, `tests/support/file_server.rs` kopiert, dort setzt SETSTAT den Modus wirklich), keine Sleeps. Fälle: lesen (UTF-8/CRLF, CP1252, kanonischer Pfad, zu groß, Ordner, fehlt), Listing (Home, Ordner zuerst), schreiben (ersetzt, Modus bleibt, neue Datei, keine Temp-Reste, `unmappable` vor dem Schreiben), Konflikt (Inhalt anders → `changed`, nur mtime anders → ok, Datei weg → schreibt, `expected:null` überschreibt), Fehlerform, `seal::opened_with`.
- `cargo test -p uwunotes-fs` (neuer Test für `decode_bytes`/`encode_text` in `tests/encoding.rs`).
- **Auch `uwunotes-remote` braucht `libdbus-1-dev` (keyring)** und baut daher auf dem Host ohne pkg-config nicht: alles per Docker, z. B. `docker run --rm -v "$PWD":/w -w /w -v notes-sftp-target:/target -v notes-sftp-cargo:/usr/local/cargo/registry -v notes-sftp-rustup:/usr/local/rustup -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS=2 -e CARGO_INCREMENTAL=0 rust:1 bash -c 'apt-get update && apt-get install -y libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev pkg-config && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo clippy -p uwunotes-desktop --no-default-features --all-targets --locked -- -D warnings && cargo test --workspace --locked'` (der zweite Clippy-Lauf prüft den Stub ohne `remote`; `apps/*/dist/index.html` muss als Platzhalter existieren).
- Frontend: `pnpm --filter ./apps/desktop typecheck lint test`, `node scripts/check-i18n.mjs`.

### Abweichungen der Umsetzung (Backend)

- `Remote` wird in `setup` direkt angelegt (`app.manage(Arc<Remote>)`, ohne `OnceLock`); das ist billig, die Store-Datei öffnet erst der erste Command.
- Tauri-Commands liegen in `remote::commands` (mit und ohne Feature gleicher Pfad); der Stub ohne `remote` gibt `remote_status` als festes JSON zurück.
- `RemoteError.hostKey` ist in Rust geboxt (Clippy `result_large_err`), auf dem Draht unverändert.
- `remote_connect` liefert `home` nur bei einer neuen Verbindung, sonst `null`. Das Home holt `remote_list({path:''})` ohnehin.
- `remote_read` prüft die Größe schon am `stat` und bricht zusätzlich den Download ab, sobald er `MAX_FILE_BYTES` überschreitet.
- Neue Datei: kein `chmod`, sie bekommt den Modus aus der umask des Servers (statt fest 0o644). Bestehende Datei: alter Modus.
- Ersatz-Schlüsseldatei von `seal.rs` ohne Secret Service wie in UwUSSH unter `$XDG_DATA_HOME/app.uwunotes.desktop/remote-seal.key` (macOS: `~/Library/Application Support/...`), nicht im Config-Ordner: `seal` sind freie Funktionen ohne App-Zustand.
- Tresor-Entsperren (`unlock_remembered_vault`, ggf. Keychain) läuft beim ersten SFTP-Aufruf direkt im async-Command, wie in UwUSSH; kann bei einer Keychain-Rückfrage einen Runtime-Thread kurz blockieren.
- `Cargo.lock` ist dabei von Format v3 auf v4 gegangen (Cargo ≥ 1.78, MSRV ist 1.89). Bestehende Versionen unverändert.
- `sandbox_access.rs`: `len() % 2` → `is_multiple_of(2)`, weil Clippy 1.100 sonst die Workspace-Prüfung bricht (vorbestehend, nicht Remote).

## 11. Offene Punkte

- Kein SCP (z. B. Cisco-Geräte ohne SFTP-Subsystem).
- Speichern mit sudo: Datei gehört danach root (kein `chown` in uwussh-core). Beim Speichern ohne sudo in fremdem Ordner gehört sie dem Login-User. Hardlinks, ACLs und xattrs gehen verloren (Temp+Rename). Wer die Datei, aber nicht den Ordner beschreiben darf, braucht sudo. Abhilfe bräuchte eine Schreib-API in uwussh-core (`write_in_place`/`chown`), also eine UwUSSH-Änderung.
- `client_id` `uwussh` und User-Agent `UwUSSH/…`: Auf dem UwULock-Server erscheint Notes als UwUSSH-App, Gerätename aber „UwUNotes“.
- Notes legt beim Anmelden einen leeren `ssh`-Space an, wenn das Konto noch keinen hat (`made_space`).
- Team-Spaces von UwUSSH werden nicht gelesen, nur der persönliche Space.
- Zeitreise (Versionen) für Server-Tabs fehlt.
- Speichern ersetzt per zwei `rename` (uwussh-core kennt kein `posix-rename@openssh.com`, sein `rename` verweigert ein vorhandenes Ziel). Zwischen den beiden Aufrufen fehlt die Datei kurz unter ihrem Namen; das Original liegt dann im privaten 0700-Ordner und wird bei einem Fehler zurückbenannt. Bricht die Verbindung genau dort ab, bleibt es dort liegen (`.<name>.uwunotes-<id>/old`). Atomar ginge es erst mit einer Erweiterung in uwussh-core (UwUSSH-Änderung + neue `rev`).
- Ein Ordner `.<name>.uwunotes-<id>` kann nach einem Abbruch liegen bleiben (nur für seinen Besitzer lesbar); ein fehlgeschlagenes Aufräumen nach erfolgreichem Speichern wird nicht gemeldet.
- Windows: Abmelden und „Space geändert“ löschen `servers.db`. Hält gerade ein anderer laufender Befehl noch ein `Arc<Store>`, scheitert das Löschen (Datei offen) mit „could not remove …“; ein erneuter Versuch nach Ende des Befehls klappt. `sign_in` gibt seine eigene Verbindung vorher frei.
- Größere Builds: russh, rusqlite (bundled SQLite), reqwest/rustls, keyring. CI-Zeit messen. MSRV 1.82 → 1.89.
- `seal.rs` für Windows (DPAPI, windows-sys 0.59 statt 0.61 wie in UwUSSH) ist nur abgeschrieben, nicht auf Windows gebaut: CI (windows-latest) prüft es.
