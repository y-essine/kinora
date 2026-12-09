import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';
import type { LyricsResult, TrackView } from '../../modules/kinora';

const known = new Map<string, LyricsResult>();
const asked = new Map<string, Promise<LyricsResult>>();

/** Asks once per song (the core caches on disk too); errors are not kept, so they retry. */
export function lyricsOf(track: TrackView): Promise<LyricsResult> {
  const hit = known.get(track.id);
  if (hit) return Promise.resolve(hit);
  let p = asked.get(track.id);
  if (!p) {
    p = Kinora.lyrics({ title: track.title, artist: track.artist, duration: track.duration }).then((r) => {
      asked.delete(track.id);
      if (r.status !== 'error') known.set(track.id, r);
      return r;
    });
    asked.set(track.id, p);
  }
  return p;
}

export type LyricsState = { loading: true } | ({ loading: false } & LyricsResult);

export function useLyrics(track: TrackView | null | undefined): LyricsState | null {
  const [state, setState] = useState<LyricsState | null>(() => {
    const hit = track && known.get(track.id);
    return hit ? { loading: false, ...hit } : track ? { loading: true } : null;
  });
  useEffect(() => {
    if (!track) return setState(null);
    let live = true;
    const hit = known.get(track.id);
    setState(hit ? { loading: false, ...hit } : { loading: true });
    if (!hit) lyricsOf(track).then((r) => live && setState({ loading: false, ...r }));
    return () => {
      live = false;
    };
  }, [track?.id]);
  return state;
}

/** Warms the next song's lyrics, so they are there when the mix hands over. */
export function prefetchLyrics(track: TrackView | null | undefined) {
  if (track && !known.has(track.id)) lyricsOf(track);
}

/** The line playing at `t` (the last one started), or -1 before the first. */
export function lineAt(lines: [number, string][], t: number): number {
  'worklet';
  let lo = 0;
  let hi = lines.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid][0] <= t) {
      found = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return found;
}
