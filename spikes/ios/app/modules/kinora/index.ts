import { requireOptionalNativeModule } from 'expo';

export type Phase = 'idle' | 'starting' | 'playing' | 'paused' | 'mixing' | 'error';
export type Transition = 'auto' | 'blend' | 'filter' | 'echo';
export type Energy = 'smooth' | 'punchy';

export type TrackView = {
  id: string;
  title: string;
  artist: string;
  cover: string | null;
  duration: number | null;
};

export type BeatView = {
  bpm_out: number | null;
  bpm_in: number | null;
  stretch_percent: number | null;
  matched: boolean;
  error_ms: number | null;
};

export type Snapshot = {
  phase: Phase;
  current: TrackView | null;
  incoming: TrackView | null;
  queue: TrackView[];
  position: number;
  duration: number | null;
  mix: number;
  master: number;
  fade_bars: number;
  match_beats: boolean;
  start_on_beat: boolean;
  transition: Transition;
  energy: Energy;
  beat: BeatView;
  can_go_back: boolean;
  error: string | null;
};

/** A search result (the core's `library::Item`). */
export type Item = {
  kind: string;
  iid: string;
  title: string;
  subtitle: string;
  cover: string;
  thumb: string;
  seconds: number;
  badge: string;
  wide: boolean;
};

export type Found = { tracks: Item[]; lists: Item[]; corrected: string; error?: undefined } | { error: string };

export type Command =
  | { cmd: 'start'; seed: string }
  | { cmd: 'play' | 'pause' | 'toggle' | 'next' | 'previous' }
  | { cmd: 'seek'; seconds: number }
  | { cmd: 'volume'; level: number }
  | { cmd: 'fadeBars'; bars: number }
  | { cmd: 'matchBeats'; on: boolean }
  | { cmd: 'transition'; transition: Transition }
  | { cmd: 'energy'; energy: Energy }
  | { cmd: 'playNow' | 'playNext' | 'enqueue'; item: Item }
  | { cmd: 'remove'; id: string }
  | { cmd: 'moveTo'; id: string; index: number }
  | { cmd: 'flag'; note: string };

type Native = {
  startError(): string | null;
  command(json: string): string | null;
  snapshot(): string;
  search(query: string): Promise<string>;
  addListener(event: 'onChange', cb: (e: { json: string }) => void): { remove(): void };
};

// null on a binary built without the module (or in a JS-only preview).
const native = requireOptionalNativeModule<Native>('Kinora');

export const available = native != null;

export function startError(): string | null {
  if (!native) return 'This build has no Kinora engine.';
  return native.startError();
}

export function send(command: Command): string | null {
  return native ? native.command(JSON.stringify(command)) : 'no engine';
}

export function snapshot(): Snapshot | null {
  if (!native) return null;
  const parsed = JSON.parse(native.snapshot());
  return parsed && 'phase' in parsed ? (parsed as Snapshot) : null;
}

export async function search(query: string): Promise<Found> {
  if (!native) return { error: 'no engine' };
  return JSON.parse(await native.search(query)) as Found;
}

export function onChange(cb: (snapshot: Snapshot) => void): () => void {
  if (!native) return () => {};
  const sub = native.addListener('onChange', ({ json }) => {
    try {
      cb(JSON.parse(json) as Snapshot);
    } catch {}
  });
  return () => sub.remove();
}
