import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';
import { ApiError } from './client';
import { PlaybackSync } from '../sync/playbackSync';
import { LiveSession, closeSession, createSession, joinSession, sessionInfo, type Mode, type Session } from './session';

/** The session this phone is in (one at a time), kept across restarts so the app rejoins by itself. */
type Active = { session: Session; live: LiveSession; sync: PlaybackSync } | null;

let active: Active = null;
const listeners = new Set<(a: Active) => void>();

function set(next: Active) {
  active?.sync.stop();
  active?.live.stop();
  active = next;
  Kinora.keep('session', next?.session ?? null);
  listeners.forEach((l) => l(next));
}

function enter(session: Session) {
  const live = new LiveSession(session.id);
  // In a listen session the host's playback is published and guests follow it (src/sync).
  set({ session, live, sync: new PlaybackSync(live, session) });
  return session;
}

export const startSession = async (mode: Mode) => enter(await createSession(mode));
export const enterCode = async (code: string) => enter(await joinSession(code));

/** Leaves (and, for the host, closes it for everyone). */
export async function leaveSession(closeForAll: boolean) {
  const a = active;
  set(null);
  if (a && closeForAll) await closeSession(a.session.id).catch(() => {});
}

/** At start: back into the kept session if it is still open. */
export async function resumeSession() {
  const kept = Kinora.kept<Session>('session');
  if (!kept || active) return;
  try {
    const info = await sessionInfo(kept.id);
    if (info.closed) set(null);
    else enter(info);
  } catch (e) {
    // Gone or no longer ours; offline keeps it for the next start.
    if (e instanceof ApiError && e.status !== 0) set(null);
  }
}

export function useActiveSession(): Active {
  const [a, setA] = useState(active);
  useEffect(() => {
    listeners.add(setA);
    setA(active);
    return () => {
      listeners.delete(setA);
    };
  }, []);
  return a;
}
