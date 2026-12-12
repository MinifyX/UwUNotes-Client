/**
 * Files on servers, page side: the origin a tab keeps, the questions around
 * an upload (conflict, sudo, host key) and a server tab surviving a restart
 * without touching the network. Rust is mocked; `crates/uwunotes-remote` has
 * its own tests against a fake SFTP server.
 */

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import type { RemoteOrigin, RemoteSaved, RemoteWriteMeta, StoredSession } from './api';

const remoteWrite = vi.fn<(meta: RemoteWriteMeta, text: string) => Promise<RemoteSaved>>();
const remoteRead = vi.fn();
const remoteTrustHostKey = vi.fn(async () => undefined);
const remoteConnect = vi.fn(async () => ({ home: null }));
const writeDraft = vi.fn<(docId: string, text: string | Uint8Array) => Promise<void>>(
  async () => undefined,
);
const dropDraft = vi.fn(async () => undefined);
const saveSession = vi.fn<(session: StoredSession, prune: boolean) => Promise<void>>(
  async () => undefined,
);
const loadSession = vi.fn<() => Promise<StoredSession | null>>(async () => null);
const readDraft = vi.fn<(docId: string) => Promise<string | null>>(async () => null);

vi.mock('./api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./api')>()),
  remoteWrite,
  remoteRead,
  remoteTrustHostKey,
  remoteConnect,
  writeDraft,
  dropDraft,
  saveSession,
  loadSession,
  readDraft,
}));

/** The answers the user gives, in order. */
const answers: string[] = [];
const ask = vi.fn(async () => answers.shift() ?? 'cancel');
const askText = vi.fn(async () => answers.shift() ?? null);
vi.mock('./prompt', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./prompt')>()),
  ask,
  askText,
}));
vi.mock('./sound', () => ({ playSaved: vi.fn(), playError: vi.fn() }));
vi.mock('./toast', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./toast')>()),
  toast: vi.fn(() => 0),
}));

// The first import transforms the whole editor; not part of any one test's time.
beforeAll(async () => {
  await import('./files');
}, 60_000);

afterEach(() => {
  vi.clearAllMocks();
  remoteWrite.mockReset();
  answers.length = 0;
});

const STAMP = { mtimeMs: 1, size: 5, sha256: 'aa' };
const ORIGIN: RemoteOrigin = {
  hostId: 'h1',
  hostName: 'web.test',
  path: '/etc/app.conf',
  sudo: false,
  stamp: STAMP,
};

async function fresh() {
  vi.resetModules();
  window.localStorage.clear();
  const remote = await import('./remote');
  const files = await import('./files');
  const documents = await import('./documents');
  const session = await import('./session');
  const workspace = await import('./workspace');
  workspace.resetWorkspace();
  return { remote, files, documents, session, workspace };
}

/** A server tab with unsaved text, as `openRemoteFile` would leave it plus one edit. */
function serverTab(documents: typeof import('./documents'), origin = ORIGIN) {
  const id = documents.openDoc({ path: null, name: 'app.conf', text: 'alt', remote: origin });
  const doc = documents.getDoc(id)!;
  documents.setDocState(id, doc.state.update({ changes: { from: 0, insert: 'neu ' } }).state);
  return id;
}

describe('the origin', () => {
  it('keeps recent entries unique, newest first, at most ten', async () => {
    const { remote } = await fresh();
    let list = remote.withRecent([], { hostId: 'a', hostName: 'a.test', path: '/x' });
    list = remote.withRecent(list, { hostId: 'b', hostName: 'b.test', path: '/x' });
    list = remote.withRecent(list, { hostId: 'a', hostName: 'a.test', path: '/x' });
    expect(list.map((entry) => entry.hostId)).toEqual(['a', 'b']);
    for (let n = 0; n < 20; n += 1) {
      list = remote.withRecent(list, { hostId: 'c', hostName: 'c', path: `/${n}` });
    }
    expect(list).toHaveLength(10);
    expect(list[0]?.path).toBe('/19');
  });

  it('drops junk from the session file', async () => {
    const { remote } = await fresh();
    expect(remote.sanitizeRemoteOrigin({ hostId: 'h1' })).toBeUndefined();
    expect(remote.sanitizeRemoteOrigin('x')).toBeUndefined();
    expect(remote.sanitizeRemoteOrigin({ ...ORIGIN, stamp: { size: 'big' }, sudo: 'yes' })).toEqual(
      { ...ORIGIN, stamp: null, sudo: false },
    );
    remote.setRecentRemote([{ hostId: 'h', hostName: 'n', path: '/p' }, { hostId: 1 }, null]);
    expect(remote.recentRemote()).toEqual([{ hostId: 'h', hostName: 'n', path: '/p' }]);
  });

  it('does not count a server tab as a note', async () => {
    const { documents } = await fresh();
    const id = serverTab(documents);
    expect(documents.isNote(documents.getMeta(id)!)).toBe(false);
    expect(documents.getMeta(id)?.untitled).toBeNull();
    expect(documents.findByRemote('h1', '/etc/app.conf')).toBe(id);
    expect(documents.remoteTitle(ORIGIN)).toBe('web.test: /etc/app.conf');
  });
});

describe('saving to a server', () => {
  it('uploads with the stamp from opening and marks the tab clean', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    remoteWrite.mockResolvedValueOnce({ stamp: { mtimeMs: 2, size: 7, sha256: 'bb' } });

    expect(await files.saveDoc(id)).toBe(true);
    expect(remoteWrite).toHaveBeenCalledWith(
      expect.objectContaining({
        hostId: 'h1',
        path: '/etc/app.conf',
        expected: STAMP,
        sudo: false,
      }),
      'neu alt',
    );
    const meta = documents.getMeta(id)!;
    expect(meta.dirty).toBe(false);
    expect(meta.path).toBeNull();
    expect(meta.remote?.stamp?.sha256).toBe('bb');
  });

  it('asks on a conflict and overwrites only when told to', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    remoteWrite
      .mockRejectedValueOnce({ kind: 'changed', message: 'changed', path: '/etc/app.conf' })
      .mockResolvedValueOnce({ stamp: STAMP });
    answers.push('overwrite');

    expect(await files.saveDoc(id)).toBe(true);
    expect(remoteWrite).toHaveBeenCalledTimes(2);
    expect(remoteWrite.mock.calls[1]?.[0].expected).toBeNull();
  });

  it('writes nothing when the conflict is cancelled', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    remoteWrite.mockRejectedValueOnce({ kind: 'changed', message: '', path: null });
    answers.push('cancel');

    expect(await files.saveDoc(id)).toBe(false);
    expect(remoteWrite).toHaveBeenCalledTimes(1);
    expect(documents.getMeta(id)?.dirty).toBe(true);
  });

  it('offers sudo when the login may not write, and remembers it', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    remoteWrite
      .mockRejectedValueOnce({ kind: 'permission', message: '', path: '/etc/app.conf' })
      .mockResolvedValueOnce({ stamp: STAMP });
    answers.push('sudo');

    expect(await files.saveDoc(id)).toBe(true);
    expect(remoteWrite.mock.calls[1]?.[0].sudo).toBe(true);
    expect(documents.getMeta(id)?.remote?.sudo).toBe(true);
  });

  it('trusts an unknown host key only after the user said so', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    const hostKey = {
      algorithm: 'ssh-ed25519',
      fingerprint: 'SHA256:x',
      publicKey: '',
      randomart: '',
    };
    remoteWrite
      .mockRejectedValueOnce({ kind: 'hostKeyUnknown', message: '', path: null, hostKey })
      .mockResolvedValueOnce({ stamp: STAMP });
    answers.push('trust');

    expect(await files.saveDoc(id)).toBe(true);
    expect(remoteTrustHostKey).toHaveBeenCalledWith('h1', 'SHA256:x');
  });

  it('stops on a changed host key and never trusts it', async () => {
    const { files, documents } = await fresh();
    const id = serverTab(documents);
    remoteWrite.mockRejectedValue({
      kind: 'hostKeyChanged',
      message: '',
      path: null,
      hostKey: {
        algorithm: 'ssh-ed25519',
        fingerprint: 'SHA256:new',
        publicKey: '',
        randomart: '',
      },
      trustedFingerprint: 'SHA256:old',
    });

    expect(await files.saveDoc(id)).toBe(false);
    expect(remoteWrite).toHaveBeenCalledTimes(1);
    expect(remoteTrustHostKey).not.toHaveBeenCalled();
  });
});

describe('a restart', () => {
  it('keeps a clean server tab as a draft and brings it back without connecting', async () => {
    const { session, documents, workspace } = await fresh();
    const id = documents.openDoc({ path: null, name: 'app.conf', text: 'inhalt', remote: ORIGIN });
    workspace.showDoc(id);

    await session.persistSession();
    expect(writeDraft).toHaveBeenCalledTimes(1);
    expect(dropDraft).not.toHaveBeenCalled();
    const stored = saveSession.mock.lastCall![0];
    expect(stored.documents[0]?.remote).toEqual(ORIGIN);

    const again = await fresh();
    loadSession.mockResolvedValueOnce(stored);
    readDraft.mockResolvedValueOnce('inhalt');
    await again.session.restoreSession();

    const meta = again.documents.getMeta(id)!;
    expect(meta.remote).toEqual(ORIGIN);
    expect(meta.path).toBeNull();
    expect(meta.dirty).toBe(false);
    expect(again.documents.docText(id)).toBe('inhalt');
    expect(remoteRead).not.toHaveBeenCalled();
  });
});
