import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';
import type { Item, Snapshot, TrackView } from '../../modules/kinora';
import { onPosition } from '../useDj';
import { observePlay } from './plays';

/** What was played on this phone, newest first: songs heard, and the mixes/playlists started. */
type History = { tracks: TrackView[]; sources: Item[] };

const MAX_TRACKS = 60;
const MAX_SOURCES = 20;
let history: History = Kinora.kept<History>('history') ?? { tracks: [], sources: [] };
const listeners = new Set<(h: History) => void>();

function save(next: History) {
  history = next;
  Kinora.keep('history', next);
  listeners.forEach((l) => l(next));
}

/** Notes a song the engine started playing. */
export function noteTrack(track: TrackView | null | undefined) {
  if (!track || history.tracks[0]?.id === track.id) return;
  save({ ...history, tracks: [track, ...history.tracks.filter((t) => t.id !== track.id)].slice(0, MAX_TRACKS) });
}

/** Notes a mix, playlist or album that was started. */
export function noteSource(item: Item) {
  if (item.kind === 'song' || item.kind === 'video') return;
  save({ ...history, sources: [item, ...history.sources.filter((s) => s.iid !== item.iid)].slice(0, MAX_SOURCES) });
}

/** Forgets everything played here (Home's "Played lately", Library's list, Search's artists). */
export const clearHistory = () => save({ tracks: [], sources: [] });

export function useHistory(): History {
  const [h, setH] = useState(history);
  useEffect(() => {
    listeners.add(setH);
    return () => {
      listeners.delete(setH);
    };
  }, []);
  return h;
}

/** Keeps the history from the engine's snapshots (mount once, at the root). */
export function useHistoryRecorder(snap: Snapshot | null) {
  const id = snap?.current?.id;
  useEffect(() => {
    if (snap?.current && (snap.phase === 'playing' || snap.phase === 'mixing')) noteTrack(snap.current);
  }, [id, snap?.phase === 'playing' || snap?.phase === 'mixing']);
  // Every report, outside React: how long each song was heard and what the DJ mixed (plays.ts, for Wrapped).
  useEffect(() => onPosition(observePlay), []);
}
