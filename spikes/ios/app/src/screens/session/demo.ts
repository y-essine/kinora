/**
 * Dev only: the Session tab's states without a server, for previews and screenshots.
 * `kdev web-shot session demo=signedout|code|lobby|pair|live|party|guest|catchup|empty [chat=1] [y=PIXELS]`
 * (guest: following the host, in sync; catchup: following, not there yet; chat=1: the whole chat open).
 */
import type { User } from '../../api/client';
import type { LiveState, Mode, Session, SessionEvent } from '../../api/session';
import type { Sync, SyncState } from '../../sync/playbackSync';
import type { Room } from './room';

export type Demo = 'signedout' | 'code' | 'lobby' | 'pair' | 'live' | 'party' | 'guest' | 'catchup' | 'empty';
const DEMOS: Demo[] = ['signedout', 'code', 'lobby', 'pair', 'live', 'party', 'guest', 'catchup', 'empty'];
export const demoOf = (name: string | undefined): Demo | null => (DEMOS.includes(name as Demo) ? (name as Demo) : null);

export const DEMO_USER: User = { id: 'u-me', email: null, name: 'sam' };
const NAMES: Record<string, string> = { 'u-me': 'sam', 'u-mia': 'mia', 'u-leo': 'leo', 'u-ines': 'ines', 'u-kai': 'kai', 'u-zoe': 'zoe', 'u-noor': 'noor' };

const SCRIPT: [string, SessionEvent['body']][] = [
  ['u-mia', { kind: 'chat', text: 'ok this transition was clean' }],
  ['u-mia', { kind: 'chat', text: 'who picked this one?' }],
  ['u-me', { kind: 'chat', text: 'me, it goes even harder after the drop' }],
  ['u-leo', { kind: 'reaction', emoji: '🔥' }],
  ['u-leo', { kind: 'queue.add', id: 'x1', title: 'Glass Horizon', artist: 'Aria Vance', cover: null }],
  ['u-ines', { kind: 'chat', text: 'turn it up' }],
  ['u-me', { kind: 'reaction', emoji: '🙌' }],
  ['u-leo', { kind: 'chat', text: 'next one is mine, trust' }],
];

export function demoSession(demo: Demo): { session: Session; room: Room; sync: Sync | null } {
  const mode: Mode = demo === 'party' ? 'party' : 'listen';
  const guest = demo === 'guest' || demo === 'catchup';
  const host = guest ? 'u-mia' : 'u-me';
  const empty = demo === 'empty';
  const listeners = new Set<(s: LiveState) => void>();
  const events: SessionEvent[] = empty ? [] : SCRIPT.map(([author, body], i) => ({ seq: i + 1, author, body, at: '' }));
  const online = empty ? ['u-me'] : demo === 'party' ? Object.keys(NAMES) : ['u-me', 'u-mia', 'u-leo', 'u-ines'];
  const room: Room = {
    state: { status: 'live', you: 'u-me', host, mode, online, names: NAMES, events, offset: 0, rtt: 38, error: null },
    send(body) {
      const e: SessionEvent = { seq: room.state.events.length + 1, author: 'u-me', body, at: '' };
      room.state = { ...room.state, events: [...room.state.events, e] };
      listeners.forEach((l) => l(room.state));
      return true;
    },
    subscribe(l) {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  };
  const track = { id: 'demo', title: 'Midnight Circuit', artist: 'Nova Drift', cover: null, duration: 214 };
  const syncListeners = new Set<(s: SyncState) => void>();
  const sync: Sync | null =
    mode !== 'listen'
      ? null
      : {
          state: guest
            ? { role: 'guest', following: true, status: demo === 'catchup' ? 'catching' : 'synced', driftMs: demo === 'catchup' ? -1840 : 40, track: null }
            : { role: 'host', following: true, status: 'hosting', driftMs: null, track },
          subscribe(l) {
            syncListeners.add(l);
            return () => syncListeners.delete(l);
          },
          setFollowing(on) {
            if (!sync) return;
            sync.state = { ...sync.state, following: on, status: on ? 'synced' : 'off' };
            syncListeners.forEach((l) => l(sync.state));
          },
        };
  return { session: { id: 'demo', code: 'K7M2QX', mode, host, closed: false }, room, sync };
}
