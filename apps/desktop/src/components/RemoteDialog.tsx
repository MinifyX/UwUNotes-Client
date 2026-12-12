/**
 * Datei → Von Server öffnen…: sign in to UwULock, pick a server, browse to a
 * file or type its path, or take one from the recent list.
 *
 * The servers and logins are the ones UwUSSH keeps in UwULock; nothing is
 * entered here but the UwULock account. Questions the server asks on the way
 * (host key, password, sudo) come from `withRemote` in `lib/remote.ts` as
 * prompts on top of this dialog. Contract: `docs/remote-files.md`.
 */

import {
  Button,
  EmptyState,
  Field,
  Hint,
  Icon,
  ICONS,
  Select,
  Spinner,
  Switch,
  TextInput,
} from '@uwusuite/design';
import { useEffect, useState, type FormEvent } from 'react';
import {
  remoteHosts,
  remoteList,
  remoteSendEmailCode,
  remoteSignIn,
  remoteSignOut,
  remoteStatus,
  type RemoteHost,
  type RemoteListing,
  type RemoteStatus,
  type TwoFactorMethod,
} from '../lib/api';
import { closeDialog } from '../lib/commands';
import { t, useLanguage } from '../lib/i18n';
import {
  asRemoteError,
  describeRemoteError,
  openRemoteFile,
  recentRemote,
  withRemote,
  type HostRef,
  type OpenOutcome,
} from '../lib/remote';
import { Modal } from './Modal';

type View =
  | { kind: 'loading' }
  | { kind: 'unavailable' }
  | { kind: 'signIn' }
  | { kind: 'hosts' }
  | { kind: 'browse'; host: HostRef; path: string };

/** `/etc/nginx` → `/etc`, `/etc` → `/`. */
export function parentPath(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  const cut = trimmed.lastIndexOf('/');
  return cut <= 0 ? '/' : trimmed.slice(0, cut);
}

export function RemoteDialog() {
  useLanguage();
  const [view, setView] = useState<View>({ kind: 'loading' });
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [hosts, setHosts] = useState<RemoteHost[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  /** Runs one step; sends a lost login back to the form and shows other errors inline. */
  const step = async (op: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await op();
    } catch (failure) {
      const remote = asRemoteError(failure);
      if (remote.kind === 'signInRequired') setView({ kind: 'signIn' });
      else if (remote.kind !== 'cancelled') setError(describeRemoteError(remote, null));
    } finally {
      setBusy(false);
    }
  };

  const loadHosts = (refresh: boolean) =>
    step(async () => {
      setHosts(await remoteHosts(refresh));
      setStatus(await remoteStatus());
      setView({ kind: 'hosts' });
    });

  useEffect(() => {
    void step(async () => {
      const now = await remoteStatus();
      setStatus(now);
      if (!now.available) setView({ kind: 'unavailable' });
      else if (!now.signedIn) setView({ kind: 'signIn' });
      else await loadHosts(false);
    });
    // Once, when the dialog opens.
  }, []);

  const signOut = () =>
    step(async () => {
      await remoteSignOut();
      setHosts(null);
      setStatus(await remoteStatus());
      setView({ kind: 'signIn' });
    });

  /** Opens a file; a folder is listed instead, in the browser that asked or a new one. */
  const open = async (host: HostRef, path: string, list?: (path: string) => Promise<void>) => {
    let outcome = 'failed' as OpenOutcome;
    await step(async () => {
      outcome = await openRemoteFile(host, path);
    });
    if (outcome === 'opened') closeDialog();
    else if (outcome === 'directory') {
      if (list) await list(path);
      else setView({ kind: 'browse', host, path });
    }
  };

  let body;
  switch (view.kind) {
    case 'loading':
      body = (
        <div className="remote-center">
          <Spinner />
        </div>
      );
      break;
    case 'unavailable':
      body = <Hint tone="info">{t('Dateien auf Servern gibt es in dieser Ausgabe nicht.')}</Hint>;
      break;
    case 'signIn':
      body = (
        <SignInForm
          serverUrl={status?.serverUrl ?? ''}
          email={status?.email ?? ''}
          step={step}
          onDone={() => loadHosts(false)}
        />
      );
      break;
    case 'hosts':
      body = (
        <HostList
          hosts={hosts ?? []}
          status={status}
          onPick={(host) =>
            setView({ kind: 'browse', host: { id: host.id, name: host.name }, path: '' })
          }
          onRecent={(host, path) => void open(host, path)}
        />
      );
      break;
    case 'browse':
      body = (
        <Browser
          key={view.host.id}
          host={view.host}
          path={view.path}
          step={step}
          onOpen={(path, list) => void open(view.host, path, list)}
          onBack={() => setView({ kind: 'hosts' })}
        />
      );
      break;
  }

  const signedIn = status?.signedIn && (view.kind === 'hosts' || view.kind === 'browse');

  return (
    <Modal
      title={t('Von Server öffnen')}
      onClose={closeDialog}
      wide
      footer={
        signedIn ? (
          <div className="remote-footer">
            <span className="remote-account">
              {t('Angemeldet als {email}', { email: status?.email ?? '' })}
            </span>
            <Button size="sm" variant="ghost" type="button" onClick={() => void signOut()}>
              {t('Abmelden')}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              type="button"
              disabled={busy}
              onClick={() => void loadHosts(true)}
            >
              {t('Aktualisieren')}
            </Button>
          </div>
        ) : undefined
      }
    >
      <div className="remote" aria-busy={busy}>
        {error ? <Hint tone="danger">{error}</Hint> : null}
        {body}
      </div>
    </Modal>
  );
}

/* ── Sign in ───────────────────────────────────────────── */

type Step = (op: () => Promise<void>) => Promise<void>;

function SignInForm({
  serverUrl: initialUrl,
  email: initialEmail,
  step,
  onDone,
}: {
  serverUrl: string;
  email: string;
  step: Step;
  onDone: () => Promise<void>;
}) {
  const [serverUrl, setServerUrl] = useState(initialUrl);
  const [email, setEmail] = useState(initialEmail);
  const [password, setPassword] = useState('');
  const [methods, setMethods] = useState<TwoFactorMethod[] | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [provider, setProvider] = useState<number | null>(null);
  const [code, setCode] = useState('');
  const [remember, setRemember] = useState(true);
  const [sent, setSent] = useState(false);

  const usable = (methods ?? []).filter((method) => method.supported);
  const method = usable.find((entry) => entry.provider === provider) ?? usable[0] ?? null;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    void step(async () => {
      const outcome = await remoteSignIn({
        serverUrl: serverUrl.trim(),
        email: email.trim(),
        password,
        twoFactor:
          method && methods ? { provider: method.provider, code: code.trim(), remember } : null,
      });
      if (outcome.kind === 'two-factor') {
        setMethods(outcome.methods);
        setMessage(outcome.message);
        setCode('');
        return;
      }
      // The master password is not kept a moment longer than the sign-in needs it.
      setPassword('');
      setCode('');
      await onDone();
    });
  };

  const sendCode = () =>
    void step(async () => {
      await remoteSendEmailCode({ serverUrl: serverUrl.trim(), email: email.trim(), password });
      setSent(true);
    });

  return (
    <form className="remote-form" onSubmit={submit}>
      <p className="remote-lead">
        {t(
          'Die Server kommen aus UwULock, dieselben wie in UwUSSH. Melde dich mit deinem UwULock-Konto an.',
        )}
      </p>
      {methods === null ? (
        <>
          <Field label={t('Server-Adresse')}>
            {(id, describedBy) => (
              <TextInput
                id={id}
                name="server"
                type="url"
                aria-describedby={describedBy}
                autoComplete="url"
                spellCheck={false}
                placeholder="https://lock.example.com"
                required
                value={serverUrl}
                onChange={(event) => setServerUrl(event.target.value)}
              />
            )}
          </Field>
          <Field label={t('E-Mail')}>
            {(id, describedBy) => (
              <TextInput
                id={id}
                name="email"
                type="email"
                aria-describedby={describedBy}
                autoComplete="username"
                spellCheck={false}
                required
                value={email}
                onChange={(event) => setEmail(event.target.value)}
              />
            )}
          </Field>
          <Field label={t('Masterpasswort')}>
            {(id, describedBy) => (
              <TextInput
                id={id}
                name="password"
                type="password"
                aria-describedby={describedBy}
                autoComplete="current-password"
                required
                value={password}
                onChange={(event) => setPassword(event.target.value)}
              />
            )}
          </Field>
        </>
      ) : (
        <>
          {message ? <Hint tone="info">{message}</Hint> : null}
          {usable.length === 0 ? (
            <Hint tone="warning">
              {t('Keine der Zwei-Faktor-Methoden dieses Kontos wird hier unterstützt.')}
            </Hint>
          ) : null}
          {usable.length > 1 ? (
            <Field label={t('Methode')}>
              {(id) => (
                <Select
                  id={id}
                  value={method?.provider ?? ''}
                  onChange={(event) => setProvider(Number(event.target.value))}
                >
                  {usable.map((entry) => (
                    <option key={entry.provider} value={entry.provider}>
                      {methodName(entry)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          ) : null}
          <Field label={t('Code')} hint={method?.hint ?? (method ? methodName(method) : undefined)}>
            {(id, describedBy) => (
              <TextInput
                id={id}
                name="code"
                aria-describedby={describedBy}
                autoComplete="one-time-code"
                inputMode="numeric"
                spellCheck={false}
                required
                value={code}
                onChange={(event) => setCode(event.target.value)}
              />
            )}
          </Field>
          {method?.kind === 'email' ? (
            <Button type="button" size="sm" variant="secondary" onClick={sendCode}>
              {sent ? t('Code erneut senden') : t('Code senden')}
            </Button>
          ) : null}
          <label className="remote-remember">
            <Switch checked={remember} onChange={setRemember} size="sm" />
            {t('Dieses Gerät merken')}
          </label>
        </>
      )}
      <Button type="submit" className="remote-submit">
        {t('Anmelden')}
      </Button>
    </form>
  );
}

function methodName(method: TwoFactorMethod): string {
  switch (method.kind) {
    case 'authenticator':
    case 'totp':
      return t('Authenticator-App');
    case 'email':
      return t('Code per E-Mail');
    default:
      return method.kind;
  }
}

/* ── Servers and recent files ──────────────────────────── */

function HostList({
  hosts,
  status,
  onPick,
  onRecent,
}: {
  hosts: RemoteHost[];
  status: RemoteStatus | null;
  onPick: (host: RemoteHost) => void;
  onRecent: (host: HostRef, path: string) => void;
}) {
  const recent = recentRemote();
  return (
    <div className="remote-hosts">
      {status?.sessionEnded ? (
        <Hint tone="warning">
          {t(
            'Die UwULock-Sitzung ist abgelaufen. Die Serverliste wird erst nach neuem Anmelden aktualisiert.',
          )}
        </Hint>
      ) : status?.syncError ? (
        <Hint tone="warning">
          {t('Die Serverliste ließ sich nicht aktualisieren: {message}', {
            message: status.syncError,
          })}
        </Hint>
      ) : null}
      {recent.length > 0 ? (
        <section aria-labelledby="remote-recent">
          <h3 id="remote-recent" className="remote-heading">
            {t('Zuletzt geöffnet')}
          </h3>
          <ul className="remote-list">
            {recent.map((entry) => (
              <li key={`${entry.hostId}\u0000${entry.path}`}>
                <button
                  type="button"
                  className="remote-row"
                  onClick={() => onRecent({ id: entry.hostId, name: entry.hostName }, entry.path)}
                >
                  <Icon icon={ICONS.file} size="xs" />
                  <span className="remote-row-name">{entry.path}</span>
                  <span className="remote-row-meta">{entry.hostName}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      <section aria-labelledby="remote-servers">
        <h3 id="remote-servers" className="remote-heading">
          {t('Server')}
        </h3>
        {hosts.length === 0 ? (
          <EmptyState
            compact
            title={t('Keine Server')}
            body={t('Lege Server in UwUSSH an. Sie erscheinen hier nach dem Aktualisieren.')}
          />
        ) : (
          <ul className="remote-list">
            {hosts.map((host) => (
              <li key={host.id}>
                <button type="button" className="remote-row" onClick={() => onPick(host)}>
                  <Icon icon={ICONS.server} size="xs" />
                  <span className="remote-row-name">{host.name}</span>
                  <span className="remote-row-meta">
                    {host.group ? `${host.group} · ` : ''}
                    {host.username}@{host.address}
                    {host.port !== 22 ? `:${host.port}` : ''}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

/* ── Browsing a server ─────────────────────────────────── */

function Browser({
  host,
  path,
  step,
  onOpen,
  onBack,
}: {
  host: HostRef;
  path: string;
  step: Step;
  onOpen: (path: string, list: (path: string) => Promise<void>) => void;
  onBack: () => void;
}) {
  const [listing, setListing] = useState<RemoteListing | null>(null);
  const [typed, setTyped] = useState('');

  const list = (path: string) =>
    step(async () => {
      const next = await withRemote(host, false, () => remoteList(host.id, path, false));
      setListing(next);
      setTyped(next.path);
    });

  // `''` is the home folder.
  useEffect(() => {
    void list(path);
  }, [host.id, path]);

  // A typed path is opened; a folder comes back as `directory` and is listed.
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const path = typed.trim();
    if (!path) return;
    if (path.endsWith('/')) void list(path);
    else onOpen(path, list);
  };

  return (
    <div className="remote-browser">
      <div className="remote-browser-bar">
        <Button type="button" size="sm" variant="ghost" onClick={onBack}>
          <Icon icon={ICONS.back} size="sm" />
          {t('Server')}
        </Button>
        <span className="remote-browser-host">{host.name}</span>
      </div>
      <form className="remote-path" onSubmit={submit}>
        <Field label={t('Pfad')} hint={t('Enter öffnet die Datei oder den Ordner.')}>
          {(id, describedBy) => (
            <TextInput
              id={id}
              aria-describedby={describedBy}
              spellCheck={false}
              autoComplete="off"
              enterKeyHint="go"
              placeholder="/etc/hosts"
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
            />
          )}
        </Field>
      </form>
      {listing ? (
        <ul className="remote-list remote-files" aria-label={listing.path}>
          {listing.path !== '/' ? (
            <li>
              <button
                type="button"
                className="remote-row"
                onClick={() => void list(parentPath(listing.path))}
              >
                <Icon icon={ICONS.parentFolder} size="xs" />
                <span className="remote-row-name">..</span>
              </button>
            </li>
          ) : null}
          {listing.entries.map((entry) => (
            <li key={entry.path}>
              <button
                type="button"
                className="remote-row"
                onClick={() => {
                  if (entry.kind === 'dir') void list(entry.path);
                  else onOpen(entry.path, list);
                }}
              >
                <Icon icon={entry.kind === 'dir' ? ICONS.folder : ICONS.file} size="xs" />
                <span className="remote-row-name">
                  {entry.name}
                  {entry.link ? ' →' : ''}
                </span>
                {entry.kind === 'file' ? (
                  <span className="remote-row-meta">{formatSize(entry.size)}</span>
                ) : null}
              </button>
            </li>
          ))}
          {listing.entries.length === 0 ? (
            <li className="remote-empty">{t('Dieser Ordner ist leer.')}</li>
          ) : null}
        </ul>
      ) : null}
    </div>
  );
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
