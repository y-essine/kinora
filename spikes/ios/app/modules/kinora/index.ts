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

export type BeatGrid = { bpm: number; anchor: number; confidence: number };
export type Section = { start: number; end: number; kind: string };
export type DeckRole = 'idle' | 'live' | 'outgoing' | 'incoming' | 'next' | string;

export type Deck = {
  track: TrackView | null;
  role: DeckRole;
  state: string;
  ready: boolean;
  position: number;
  duration: number | null;
  rate: number;
  gain: number;
  grid: BeatGrid | null;
  grid_from: string;
  beats_pending: boolean;
  entry: { start: number } | null;
  start: number;
  fade: [number, number] | null;
  wave: 'waiting' | 'decoding' | 'whole' | 'metered' | 'no-stream' | 'too-long' | 'failed';
  wave_seconds: number;
  analysis: {
    bpm: number;
    downbeat: number;
    bars_sure: boolean;
    phrase_bars: number;
    sections: Section[];
    drop: number | null;
    outro: number | null;
  } | null;
};

export type Decks = { phase: Phase; mix: number; beat: BeatView; fader: number | null; decks: Deck[] };

/** Four bytes a bin (peak, low, mid, high; peak 0 = not known yet), `perSecond` bins a second. */
export type Waveform = { id: string; bins: Uint8Array; count: number; whole: boolean; perSecond: number };

type Native = {
  startError(): string | null;
  command(json: string): string | null;
  snapshot(): string;
  search(query: string): Promise<string>;
  watchDecks(on: boolean): void;
  decks(): string;
  waveform(id: string): Promise<string>;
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

export function watchDecks(on: boolean) {
  native?.watchDecks(on);
}

export function decks(): Decks | null {
  if (!native) return null;
  const parsed = JSON.parse(native.decks());
  return parsed && Array.isArray(parsed.decks) ? (parsed as Decks) : null;
}

export async function waveform(id: string): Promise<Waveform | null> {
  if (!native) return null;
  const raw = JSON.parse(await native.waveform(id)) as { id: string; bins: string; count: number; whole: boolean; per_second: number };
  const text = raw.bins ? atob(raw.bins) : '';
  const bins = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bins[i] = text.charCodeAt(i);
  return { id: raw.id, bins, count: raw.count, whole: raw.whole, perSecond: raw.per_second };
}
