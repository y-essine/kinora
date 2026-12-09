import { useEffect, useState } from 'react';
import { AppState } from 'react-native';
import * as Kinora from '../../modules/kinora';
import type { TrackView } from '../../modules/kinora';
import { api, currentUser, useAccount } from '../api/client';

/**
 * Favourites and the user's own playlists. Kept on the phone first (instant, works offline) and, with
 * a Kinora account, synced through the backend's library (kinds `like` and `playlist`): every change
 * is pushed, and other devices' changes are pulled on start, on resume and after each push.
 */

export type Liked = { track: TrackView; at: number };
export type Playlist = { id: string; name: string; tracks: TrackView[]; created: number; updated: number };

type Doc = { kind: string; key: string; body: unknown; deleted: boolean; version: number; seq: number };
type Store = {
  likes: Record<string, Liked>;
  playlists: Record<string, Playlist>;
  /** Server versions, for writes (`kind/key` -> version). */
  versions: Record<string, number>;
  /** Changes not on the server yet (`kind/key`). */
  dirty: string[];
  cursor: number;
  /** The account these were synced with (a different account starts over). */
  user: string | null;
};

const EMPTY: Store = { likes: {}, playlists: {}, versions: {}, dirty: [], cursor: 0, user: null };
let store: Store = { ...EMPTY, ...(Kinora.kept<Store>('library') ?? {}) };
const listeners = new Set<(s: Store) => void>();

function save(next: Store) {
  store = next;
  Kinora.keep('library', next);
  listeners.forEach((l) => l(next));
}

function useStore(): Store {
  const [s, setS] = useState(store);
  useEffect(() => {
    listeners.add(setS);
    setS(store);
    return () => {
      listeners.delete(setS);
    };
  }, []);
  return s;
}

const mark = (s: Store, k: string): string[] => (s.dirty.includes(k) ? s.dirty : [...s.dirty, k]);

// ------------------------------------------------------------------ likes

export const isLiked = (id: string | undefined) => !!id && !!store.likes[id];

export function toggleLike(track: TrackView) {
  const likes = { ...store.likes };
  if (likes[track.id]) delete likes[track.id];
  else likes[track.id] = { track, at: Date.now() };
  save({ ...store, likes, dirty: mark(store, `like/${track.id}`) });
  void sync();
}

/** Favourites, newest first. */
export function useLikes(): Liked[] {
  const s = useStore();
  return Object.values(s.likes).sort((a, b) => b.at - a.at);
}

export function useLiked(id: string | undefined): boolean {
  const s = useStore();
  return !!id && !!s.likes[id];
}

// ------------------------------------------------------------------ playlists

const newId = () => `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;

export function createPlaylist(name: string, first?: TrackView): Playlist {
  const now = Date.now();
  const p: Playlist = { id: newId(), name: name.trim() || 'New playlist', tracks: first ? [first] : [], created: now, updated: now };
  save({ ...store, playlists: { ...store.playlists, [p.id]: p }, dirty: mark(store, `playlist/${p.id}`) });
  void sync();
  return p;
}

function editPlaylist(id: string, f: (p: Playlist) => Playlist | null) {
  const p = store.playlists[id];
  if (!p) return;
  const next = f(p);
  const playlists = { ...store.playlists };
  if (next) playlists[id] = { ...next, updated: Date.now() };
  else delete playlists[id];
  save({ ...store, playlists, dirty: mark(store, `playlist/${id}`) });
  void sync();
}

/** Adds a song (once) at the end; false when it was there already. */
export function addToPlaylist(id: string, track: TrackView): boolean {
  if (store.playlists[id]?.tracks.some((t) => t.id === track.id)) return false;
  editPlaylist(id, (p) => ({ ...p, tracks: [...p.tracks, track] }));
  return true;
}

export const removeFromPlaylist = (id: string, trackId: string) =>
  editPlaylist(id, (p) => ({ ...p, tracks: p.tracks.filter((t) => t.id !== trackId) }));
export const renamePlaylist = (id: string, name: string) => editPlaylist(id, (p) => ({ ...p, name: name.trim() || p.name }));
export const deletePlaylist = (id: string) => editPlaylist(id, () => null);
export const movePlaylistTrack = (id: string, from: number, to: number) =>
  editPlaylist(id, (p) => {
    const tracks = [...p.tracks];
    const [t] = tracks.splice(from, 1);
    tracks.splice(to, 0, t);
    return { ...p, tracks };
  });

/** Playlists, last changed first. */
export function usePlaylists(): Playlist[] {
  const s = useStore();
  return Object.values(s.playlists).sort((a, b) => b.updated - a.updated);
}

export function usePlaylist(id: string | undefined): Playlist | null {
  const s = useStore();
  return (id && s.playlists[id]) || null;
}

// ------------------------------------------------------------------ sync

let running: Promise<void> | null = null;
let again = false;

/** Pushes what changed here, then pulls what changed elsewhere. Safe to call often. */
export function sync(): Promise<void> {
  if (running) {
    again = true;
    return running;
  }
  running = (async () => {
    try {
      do {
        again = false;
        await syncOnce();
      } while (again);
    } catch {
      // Offline or signed out: the changes stay marked, the next sync takes them.
    } finally {
      running = null;
    }
  })();
  return running;
}

function bodyOf(key: string): unknown | null {
  const [kind, k] = [key.slice(0, key.indexOf('/')), key.slice(key.indexOf('/') + 1)];
  if (kind === 'like') return store.likes[k] ?? null;
  if (kind === 'playlist') return store.playlists[k] ?? null;
  return null;
}

async function syncOnce() {
  const user = currentUser();
  if (!user) return;
  if (store.user !== user.id) {
    // Another account (or the first sync): everything here goes up to it, and its cursor starts at 0.
    const all = [...Object.keys(store.likes).map((k) => `like/${k}`), ...Object.keys(store.playlists).map((k) => `playlist/${k}`)];
    save({ ...store, user: user.id, versions: {}, cursor: 0, dirty: all });
  }

  // Push, last writer wins: a stale write is retried on the version the server has.
  const dirty = [...store.dirty];
  if (dirty.length) {
    const writes = dirty.map((key) => {
      const [kind, k] = [key.slice(0, key.indexOf('/')), key.slice(key.indexOf('/') + 1)];
      return { kind, key: k, body: bodyOf(key), if_version: store.versions[key] ?? null };
    });
    for (let i = 0; i < writes.length; i += 200) {
      const chunk = writes.slice(i, i + 200);
      const r = await api<{ written: Doc[]; conflicts: (Doc | null)[] }>('POST', '/v1/library/batch', {
        writes: chunk.map((w) => (w.if_version == null ? { kind: w.kind, key: w.key, body: w.body } : w)),
      });
      const versions = { ...store.versions };
      for (const d of r.written) versions[`${d.kind}/${d.key}`] = d.version;
      for (const c of r.conflicts) if (c) versions[`${c.kind}/${c.key}`] = c.version;
      const retry = r.conflicts.filter(Boolean).map((c) => `${c!.kind}/${c!.key}`);
      const done = new Set(chunk.map((w) => `${w.kind}/${w.key}`).filter((k) => !retry.includes(k)));
      save({ ...store, versions, dirty: store.dirty.filter((k) => !done.has(k)) });
      if (retry.length) again = true;
    }
  }

  // Pull.
  let more = true;
  while (more) {
    const page = await api<{ changes: Doc[]; cursor: number; more: boolean }>('GET', `/v1/library?since=${store.cursor}&limit=500`);
    const likes = { ...store.likes };
    const playlists = { ...store.playlists };
    const versions = { ...store.versions };
    for (const d of page.changes) {
      const key = `${d.kind}/${d.key}`;
      versions[key] = d.version;
      if (store.dirty.includes(key)) continue; // ours is newer: it goes up next
      const gone = d.deleted || d.body == null;
      if (d.kind === 'like') {
        if (gone) delete likes[d.key];
        else likes[d.key] = d.body as Liked;
      } else if (d.kind === 'playlist') {
        if (gone) delete playlists[d.key];
        else playlists[d.key] = d.body as Playlist;
      }
    }
    save({ ...store, likes, playlists, versions, cursor: page.cursor });
    more = page.more;
  }
}

/** Syncs at start, on signing in, and whenever the app comes back (mount once, at the root). */
export function useLibrarySync() {
  const user = useAccount();
  useEffect(() => {
    void sync();
  }, [user?.id]);
  useEffect(() => {
    const sub = AppState.addEventListener('change', (s) => {
      if (s === 'active') void sync();
    });
    return () => sub.remove();
  }, []);
}

