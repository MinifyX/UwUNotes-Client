/**
 * Files on servers: open, save, reload over SFTP, with the logins from UwULock.
 *
 * The contract is `docs/remote-files.md`. A server tab is an ordinary document
 * with `path: null` and a `remote` origin (`DocMeta.remote`); there is no file
 * system abstraction, because local and server files share nothing but the
 * decoding and encoding, and Rust does both.
 *
 * Every call goes through {@link withRemote}, the one loop that answers the
 * server's questions — an unknown host key, a password, the sudo password —
 * and then tries again. Like `lib/files.ts`, this module asks the user things;
 * the stores stay dumb.
 */

import type { Text } from '@codemirror/state';
import {
  asApiError,
  remoteConnect,
  remoteRead,
  remoteStatus,
  remoteTrustHostKey,
  remoteWrite,
  type ApiError,
  type ApiErrorKind,
  type RemoteLoaded,
  type RemoteOrigin,
  type RemoteRecent,
} from './api';
import { comparePair, startCompare } from './compare';
import {
  findByRemote,
  getDoc,
  getMeta,
  markReloaded,
  markRemoteSaved,
  nextUntitledNumber,
  openDoc,
  patchMeta,
  type DocId,
} from './documents';
import { askUnmappable, describeApiError } from './files';
import { t } from './i18n';
import { paneIds } from './layout';
import { emitNyu } from './nyu-events';
import { ask, askText } from './prompt';
import { playError, playSaved } from './sound';
import { toast } from './toast';
import { getWorkspace, showDoc, splitActivePane } from './workspace';
import { applyDocLanguage } from '../editor/setup';

export type { RemoteOrigin, RemoteRecent, RemoteStamp } from './api';
export { remoteLabel, remoteTitle } from './documents';

/* ── Errors ────────────────────────────────────────────── */

export type ObservedHostKey = {
  algorithm: string;
  fingerprint: string;
  publicKey: string;
  randomart: string;
};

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
  | 'keyRejected'
  | 'connection'
  | 'sudoPasswordRequired'
  | 'sudoPasswordRejected'
  | 'sudoRefused'
  /** Page only: the user backed out of a question. Never reported. */
  | 'cancelled';

export type RemoteError = {
  kind: RemoteErrorKind;
  message: string;
  path: string | null;
  hostKey?: ObservedHostKey;
  trustedFingerprint?: string;
};

/** Like `asApiError`, but keeps the host key fields. */
export function asRemoteError(error: unknown): RemoteError {
  const base = asApiError(error) as RemoteError;
  if (typeof error !== 'object' || error === null) return base;
  const raw = error as Record<string, unknown>;
  const key = raw.hostKey as Record<string, unknown> | undefined;
  if (key && typeof key.fingerprint === 'string') {
    base.hostKey = {
      algorithm: String(key.algorithm ?? ''),
      fingerprint: key.fingerprint,
      publicKey: String(key.publicKey ?? ''),
      randomart: String(key.randomart ?? ''),
    };
  }
  if (typeof raw.trustedFingerprint === 'string') base.trustedFingerprint = raw.trustedFingerprint;
  return base;
}

const cancelled = (): RemoteError => ({ kind: 'cancelled', message: '', path: null });

const API_KINDS: ReadonlySet<string> = new Set([
  'notFound',
  'permission',
  'changed',
  'tooLarge',
  'isDirectory',
  'notAFile',
  'unmappable',
  'encoding',
  'invalidRegex',
  'other',
]);

/** A sentence a person can act on. */
export function describeRemoteError(error: RemoteError, fallbackPath: string | null): string {
  if (API_KINDS.has(error.kind)) return describeApiError(error as ApiError, fallbackPath);
  switch (error.kind) {
    case 'unavailable':
      return t('Dateien auf Servern gibt es in dieser Ausgabe nicht.');
    case 'signInRequired':
      return t('Bitte zuerst bei UwULock anmelden.');
    case 'wrongPassword':
      return t('E-Mail oder Masterpasswort stimmt nicht.');
    case 'hostGone':
      return t('Diesen Server gibt es in UwULock nicht mehr.');
    case 'unreachable':
      return t('Der Server ist nicht erreichbar.');
    case 'hostKeyChanged':
      return t('Der Schlüssel des Servers hat sich geändert. Verbindung abgebrochen.');
    case 'authRejected':
      return t('Der Server hat die Anmeldung abgelehnt.');
    case 'keyRejected':
      return t('Der Server hat den Schlüssel abgelehnt. Prüfe den Schlüssel in UwUSSH.');
    case 'sudoPasswordRejected':
      return t('Das sudo-Passwort stimmt nicht.');
    case 'sudoRefused':
      return t('sudo ist auf diesem Server nicht erlaubt.');
    default:
      return t('Fehler: {message}', { message: error.message });
  }
}

/** Toasts the error, except a question the user backed out of. */
export function reportRemoteError(error: unknown, path: string | null): void {
  const failure = asRemoteError(error);
  if (failure.kind === 'cancelled') return;
  if (failure.kind === 'signInRequired') {
    toast('error', describeRemoteError(failure, path), {
      label: t('Anmelden'),
      // Loaded late: `commands.ts` imports half the app, and this module sits under `files.ts`.
      run: () => void import('./commands').then(({ openDialog }) => openDialog('remote')),
    });
  } else {
    toast('error', describeRemoteError(failure, path));
  }
  playError();
}

/* ── Availability ──────────────────────────────────────── */

let available = false;

/** Whether this build has the feature. `false` until {@link loadRemoteAvailability} answers. */
export function remoteAvailable(): boolean {
  return available;
}

export async function loadRemoteAvailability(): Promise<void> {
  available = await remoteStatus()
    .then((status) => status.available)
    .catch(() => false);
}

/* ── The question loop ─────────────────────────────────── */

export type HostRef = { id: string; name: string };

/** At most this many questions for one call; a server that keeps asking is broken. */
const MAX_ROUNDS = 4;

/**
 * Runs `op` and answers what the server asks in between: trust an unknown
 * host key, a login password or passphrase, the sudo password. Throws a
 * {@link RemoteError}; `cancelled` when the user backed out.
 *
 * `signInRequired` is thrown on: the caller knows whether a dialog is open.
 */
export async function withRemote<T>(
  host: HostRef,
  sudo: boolean,
  op: () => Promise<T>,
): Promise<T> {
  // An answer goes to Rust first, then the operation runs again.
  let answer: (() => Promise<unknown>) | null = null;
  for (let round = 0; ; round += 1) {
    try {
      if (answer) await answer();
      answer = null;
      return await op();
    } catch (error) {
      const failure = asRemoteError(error);
      if (round >= MAX_ROUNDS) throw failure;
      answer = await answerFor(host, sudo, failure);
      if (!answer) throw failure.kind === 'hostKeyChanged' ? failure : cancelledOr(failure);
    }
  }
}

/** A failure that was a question is `cancelled` once unanswered; anything else stays. */
function cancelledOr(failure: RemoteError): RemoteError {
  return QUESTIONS.has(failure.kind) ? cancelled() : failure;
}

const QUESTIONS: ReadonlySet<RemoteErrorKind> = new Set([
  'hostKeyUnknown',
  'passwordRequired',
  'passphraseRequired',
  'authRejected',
  'sudoPasswordRequired',
  'sudoPasswordRejected',
]);

/** Asks the user; returns what to send to Rust, or `null` to give up. */
async function answerFor(
  host: HostRef,
  sudo: boolean,
  failure: RemoteError,
): Promise<(() => Promise<unknown>) | null> {
  switch (failure.kind) {
    case 'hostKeyUnknown': {
      const key = failure.hostKey;
      if (!key) return null;
      const choice = await ask(
        t('Unbekannter Server'),
        t(
          '{host} ist noch nicht bekannt. Vertraue ihm nur, wenn der Fingerabdruck mit dem des Servers übereinstimmt.\n\n{algorithm} {fingerprint}',
          { host: host.name, algorithm: key.algorithm, fingerprint: key.fingerprint },
        ),
        [
          { id: 'trust', label: t('Vertrauen und verbinden'), tone: 'primary' },
          { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
        ],
      );
      if (choice !== 'trust') return null;
      return () => remoteTrustHostKey(host.id, key.fingerprint);
    }
    case 'hostKeyChanged': {
      await ask(
        t('Schlüssel des Servers hat sich geändert'),
        t(
          'Achtung: {host} meldet sich mit einem anderen Schlüssel als bisher. Das kann ein Angriff sein. Die Verbindung wurde abgebrochen.\n\nBisher: {old}\nJetzt: {new}\n\nPrüfe den Server und ersetze den Schlüssel in UwUSSH, wenn die Änderung gewollt war.',
          {
            host: host.name,
            old: failure.trustedFingerprint ?? '?',
            new: failure.hostKey?.fingerprint ?? '?',
          },
        ),
        [{ id: 'ok', label: t('OK'), tone: 'primary' }],
      );
      return null;
    }
    case 'passwordRequired':
    case 'passphraseRequired':
    case 'authRejected': {
      const secret = await askText(
        failure.kind === 'authRejected'
          ? t('Anmeldung abgelehnt')
          : t('Anmelden bei {host}', { host: host.name }),
        failure.kind === 'passphraseRequired'
          ? t('Die Passphrase für den Schlüssel von {host}.', { host: host.name })
          : t('Das Passwort für {host}. Es bleibt nur bis zum Beenden im Speicher.', {
              host: host.name,
            }),
        {
          value: '',
          label: failure.kind === 'passphraseRequired' ? t('Passphrase') : t('Passwort'),
          confirm: t('Verbinden'),
          secret: true,
        },
      );
      if (secret === null) return null;
      return () => remoteConnect({ hostId: host.id, sudo, secret, sudoPassword: null });
    }
    case 'sudoPasswordRequired':
    case 'sudoPasswordRejected': {
      const sudoPassword = await askText(
        failure.kind === 'sudoPasswordRejected' ? t('sudo-Passwort falsch') : t('sudo-Passwort'),
        t('Das sudo-Passwort für {host}.', { host: host.name }),
        { value: '', label: t('Passwort'), confirm: t('Verbinden'), secret: true },
      );
      if (sudoPassword === null) return null;
      return () => remoteConnect({ hostId: host.id, sudo: true, secret: null, sudoPassword });
    }
    default:
      return null;
  }
}

/* ── Recently opened ───────────────────────────────────── */

const RECENT_LIMIT = 10;
let recent: RemoteRecent[] = [];

export function recentRemote(): readonly RemoteRecent[] {
  return recent;
}

/** Newest first, one entry per host and path. */
export function withRecent(list: readonly RemoteRecent[], entry: RemoteRecent): RemoteRecent[] {
  return [
    entry,
    ...list.filter((item) => item.hostId !== entry.hostId || item.path !== entry.path),
  ].slice(0, RECENT_LIMIT);
}

export function rememberRemote(entry: RemoteRecent): void {
  recent = withRecent(recent, entry);
}

/** From the session file: anything malformed is dropped. */
export function setRecentRemote(raw: unknown): void {
  recent = (Array.isArray(raw) ? raw : [])
    .filter(
      (item): item is RemoteRecent =>
        typeof item === 'object' &&
        item !== null &&
        typeof (item as RemoteRecent).hostId === 'string' &&
        typeof (item as RemoteRecent).hostName === 'string' &&
        typeof (item as RemoteRecent).path === 'string',
    )
    .map(({ hostId, hostName, path }) => ({ hostId, hostName, path }))
    .slice(0, RECENT_LIMIT);
}

/* ── Origin ────────────────────────────────────────────── */

/** A session entry's `remote`, checked; `undefined` for a local file or junk. */
export function sanitizeRemoteOrigin(raw: unknown): RemoteOrigin | undefined {
  if (typeof raw !== 'object' || raw === null) return undefined;
  const origin = raw as Record<string, unknown>;
  if (
    typeof origin.hostId !== 'string' ||
    typeof origin.path !== 'string' ||
    !origin.hostId ||
    !origin.path
  ) {
    return undefined;
  }
  const stamp = origin.stamp as Record<string, unknown> | null | undefined;
  const validStamp =
    stamp &&
    typeof stamp.mtimeMs === 'number' &&
    typeof stamp.size === 'number' &&
    typeof stamp.sha256 === 'string';
  return {
    hostId: origin.hostId,
    hostName: typeof origin.hostName === 'string' ? origin.hostName : origin.hostId,
    path: origin.path,
    sudo: origin.sudo === true,
    stamp: validStamp
      ? {
          mtimeMs: stamp.mtimeMs as number,
          size: stamp.size as number,
          sha256: stamp.sha256 as string,
        }
      : null,
  };
}

function hostOf(origin: RemoteOrigin): HostRef {
  return { id: origin.hostId, name: origin.hostName };
}

function baseName(path: string): string {
  return path.split('/').filter(Boolean).pop() ?? path;
}

/* ── Opening ───────────────────────────────────────────── */

export type OpenOutcome = 'opened' | 'directory' | 'failed';

/**
 * Opens a server file as a tab. `directory` means the path is a folder; the
 * caller browses it instead, and nothing was reported.
 */
export async function openRemoteFile(host: HostRef, path: string): Promise<OpenOutcome> {
  const already = findByRemote(host.id, path);
  if (already) {
    showDoc(already);
    return 'opened';
  }

  let sudo = false;
  let file: RemoteLoaded | null = null;
  for (let attempt = 0; attempt < 2 && !file; attempt += 1) {
    try {
      file = await withRemote(host, sudo, () => remoteRead(host.id, path, sudo));
    } catch (error) {
      const failure = asRemoteError(error);
      if (failure.kind === 'isDirectory') return 'directory';
      if (failure.kind === 'permission' && !sudo) {
        const choice = await ask(
          t('Keine Leserechte'),
          t('{name} darf mit deinem Login nicht gelesen werden. Mit sudo öffnen?', {
            name: baseName(path),
          }),
          [
            { id: 'sudo', label: t('Mit sudo öffnen'), tone: 'primary' },
            { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
          ],
        );
        if (choice !== 'sudo') return 'failed';
        sudo = true;
        continue;
      }
      if (failure.kind === 'signInRequired') throw failure;
      reportRemoteError(failure, path);
      return 'failed';
    }
  }
  if (!file) return 'failed';

  // The path typed may have been a symlink or `~/…`; the tab keeps the real one.
  const reopened = findByRemote(host.id, file.path);
  if (reopened) {
    showDoc(reopened);
    return 'opened';
  }

  const name = baseName(file.path);
  if (file.binary) {
    const choice = await ask(
      t('Binärdatei öffnen?'),
      t(
        '{name} enthält Nullbytes und ist mit ziemlicher Sicherheit keine Textdatei. Ansehen geht, aber Speichern kann sie unbrauchbar machen.',
        { name },
      ),
      [
        { id: 'open', label: t('Trotzdem öffnen'), tone: 'danger' },
        { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
      ],
    );
    if (choice !== 'open') return 'failed';
  }

  const id = openDoc({
    path: null,
    name,
    text: file.text,
    encoding: file.encoding,
    bom: file.bom,
    eol: file.eol,
    mixedEol: file.mixedEol,
    stamp: file.stamp,
    lossy: file.lossy,
    binary: file.binary,
    remote: { hostId: host.id, hostName: host.name, path: file.path, sudo, stamp: file.remote },
  });
  showDoc(id);
  rememberRemote({ hostId: host.id, hostName: host.name, path: file.path });
  if (!file.lossy && !file.binary) emitNyu('file-opened');
  await applyDocLanguage(id);
  if (file.lossy) {
    toast(
      'error',
      t('{name} ließ sich nicht sauber dekodieren — einzelne Zeichen wurden ersetzt.', { name }),
    );
  }
  return 'opened';
}

/* ── Saving ────────────────────────────────────────────── */

/**
 * Uploads `written` (the text after the save fixups) for a server tab.
 * Called by `saveNow` in `lib/files.ts`, which owns the queue per document.
 */
export async function saveRemote(id: DocId, written: Text): Promise<boolean> {
  const meta = getMeta(id);
  const origin = meta?.remote;
  if (!meta || !origin) return false;
  const text = written.toString();
  let sudo = origin.sudo;
  let expected = origin.stamp;
  let encoding = meta.encoding;
  let allowUnmappable = false;

  // Every extra round is a question the user answered: sudo, overwrite, encoding.
  for (let attempt = 0; attempt < 4; attempt += 1) {
    try {
      const saved = await withRemote(hostOf(origin), sudo, () =>
        remoteWrite(
          {
            hostId: origin.hostId,
            path: origin.path,
            sudo,
            encoding,
            bom: meta.bom,
            eol: meta.eol,
            expected,
            allowUnmappable,
          },
          text,
        ),
      );
      if (encoding !== meta.encoding) patchMeta(id, { encoding });
      markRemoteSaved(id, { ...origin, sudo, stamp: saved.stamp }, written);
      playSaved();
      emitNyu('saved');
      return true;
    } catch (error) {
      const failure = asRemoteError(error);
      const next = await afterWriteFailure(id, origin, failure, sudo, encoding);
      switch (next) {
        case 'sudo':
          sudo = true;
          break;
        case 'overwrite':
          expected = null;
          break;
        case 'utf8':
          encoding = 'UTF-8';
          break;
        case 'anyway':
          allowUnmappable = true;
          break;
        default:
          return false;
      }
    }
  }
  return false;
}

/**
 * What a failed upload turns into: a retry with something changed, or the
 * end (`stop`). The conflict dialog's other two answers act right here.
 */
export async function afterWriteFailure(
  id: DocId,
  origin: RemoteOrigin,
  failure: RemoteError,
  sudo: boolean,
  encoding: string,
): Promise<'sudo' | 'overwrite' | 'utf8' | 'anyway' | 'stop'> {
  const name = getMeta(id)?.name ?? baseName(origin.path);
  switch (failure.kind) {
    case 'unmappable': {
      const answer = await askUnmappable(name, encoding);
      return answer === 'utf8' || answer === 'anyway' ? answer : 'stop';
    }
    case 'permission': {
      if (sudo) break;
      const answer = await ask(
        t('Mit sudo speichern?'),
        t(
          '{name} darf mit deinem Login nicht geschrieben werden. Mit sudo geht es, die Datei gehört danach root.',
          { name },
        ),
        [
          { id: 'sudo', label: t('Mit sudo speichern'), tone: 'primary' },
          { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
        ],
      );
      return answer === 'sudo' ? 'sudo' : 'stop';
    }
    case 'changed': {
      const answer = await ask(
        t('Die Datei auf dem Server hat sich geändert'),
        t('{name} wurde auf {host} verändert, seit sie hier geöffnet wurde.', {
          name,
          host: origin.hostName,
        }),
        [
          { id: 'overwrite', label: t('Trotzdem überschreiben'), tone: 'danger' },
          { id: 'reload', label: t('Server-Version laden'), tone: 'primary' },
          { id: 'diff', label: t('Unterschiede zeigen'), tone: 'primary' },
          { id: 'cancel', label: t('Abbrechen'), tone: 'quiet' },
        ],
      );
      if (answer === 'overwrite') return 'overwrite';
      if (answer === 'reload') await reloadRemote(id, undefined, true);
      else if (answer === 'diff') await showServerVersion(id);
      return 'stop';
    }
    default:
      break;
  }
  reportRemoteError(failure, origin.path);
  return 'stop';
}

/* ── Reloading and comparing ───────────────────────────── */

/**
 * Reads the server file into the tab again. The caller has already asked
 * about unsaved changes; `force` is the conflict dialog, where the user just
 * chose the server's text over their own.
 */
export async function reloadRemote(id: DocId, encoding?: string, force = false): Promise<boolean> {
  const origin = getMeta(id)?.remote;
  if (!origin) return false;
  const before = getDoc(id)?.textVersion;
  try {
    const file = await withRemote(hostOf(origin), origin.sudo, () =>
      remoteRead(origin.hostId, origin.path, origin.sudo, encoding),
    );
    const now = getDoc(id);
    // Typing during the download is somebody working; do not replace it.
    if (!now || (!force && now.textVersion !== before) || now.meta.remote?.path !== origin.path) {
      return false;
    }
    markReloaded(id, file);
    patchMeta(id, { remote: { ...origin, path: file.path, stamp: file.remote } });
    await applyDocLanguage(id);
    return true;
  } catch (error) {
    reportRemoteError(error, origin.path);
    return false;
  }
}

/**
 * The server's version as a tab next to this one, compared side by side.
 * Nothing is saved; the new tab is a clean note that closes without a trace.
 */
export async function showServerVersion(id: DocId): Promise<boolean> {
  const meta = getMeta(id);
  const origin = meta?.remote;
  if (!meta || !origin) return false;
  let file: RemoteLoaded;
  try {
    file = await withRemote(hostOf(origin), origin.sudo, () =>
      remoteRead(origin.hostId, origin.path, origin.sudo, meta.encoding),
    );
  } catch (error) {
    reportRemoteError(error, origin.path);
    return false;
  }
  const other = openDoc({
    path: null,
    name: t('{name} (Server)', { name: meta.name }),
    text: file.text,
    untitled: nextUntitledNumber(),
    encoding: file.encoding,
    eol: file.eol,
    languageOverride: meta.languageOverride,
  });
  showDoc(id);
  const home = getWorkspace().activePane;
  if (paneIds(getWorkspace().layout).length < 2) {
    showDoc(other, home);
    splitActivePane('horizontal');
  } else {
    const pair = comparePair();
    const target = pair ? (pair[0] === home ? pair[1] : pair[0]) : home;
    showDoc(other, target);
  }
  await applyDocLanguage(other);
  startCompare();
  return true;
}
