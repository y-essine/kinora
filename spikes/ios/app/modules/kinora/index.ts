import { requireOptionalNativeModule } from 'expo';
import { timed } from '../../src/dev/perf';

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

export type SyncView =
  | { kind: 'none' | 'off' | 'cut' | 'pending' | 'late' | 'no-beat-out' | 'no-beat-in' | 'out-gone' }
  | { kind: 'out-of-range'; bpm: number }
  | { kind: 'too-far'; stretch: number }
  | { kind: 'matched'; rate: number; multiple: number; forecast: boolean };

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
  sync: SyncView;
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

export type Chip = { title: string; token: string | null };
export type FeedPage = { videos: Item[]; lists: Item[]; chips: Chip[]; next: string | null };

type Native = {
  startError(): string | null;
  command(json: string): string | null;
  snapshot(): string;
  search(query: string): Promise<string>;
  lyrics(request: string): Promise<string>;
  watchDecks(on: boolean): void;
  home(chip: string | null): Promise<string>;
  homeMore(token: string): Promise<string>;
  playlists(): Promise<string>;
  album(id: string): Promise<string>;
  signedIn(): boolean;
  signIn(): Promise<boolean>;
  signOut(): Promise<boolean>;
  keep(name: string, text: string): void;
  kept(name: string): string | null;
  decks(): string;
  waveform(id: string): Promise<string>;
  // Missing in builds from before app updates existed.
  otaStatus?(): OtaStatus;
  otaMarkGood?(): void;
  otaInstall?(manifest: string, signature: string, base: string): Promise<OtaStatus>;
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
  return native ? timed(`native.command ${command.cmd}`, () => native.command(JSON.stringify(command))) : 'no engine';
}

export function snapshot(): Snapshot | null {
  if (!native) return null;
  const parsed = timed('native.snapshot', () => JSON.parse(native.snapshot()));
  return parsed && 'phase' in parsed ? (parsed as Snapshot) : null;
}

export async function search(query: string): Promise<Found> {
  if (!native) return { error: 'no engine' };
  return timed('native.search', async () => JSON.parse(await native.search(query)) as Found);
}

/** Which LRCLIB record the lyrics are from. */
export type LyricsMatch = {
  trackName: string | null;
  artistName: string | null;
  albumName: string | null;
  duration: number | null;
};

/** `lines` are `[seconds, text]`, sorted; an empty text is a gap. `cached` is set when read from disk. */
export type LyricsResult =
  | { status: 'synced'; lines: [number, string][]; plain: string; match: LyricsMatch; cached?: boolean }
  | { status: 'plain'; plain: string; match: LyricsMatch; cached?: boolean }
  | { status: 'instrumental'; match: LyricsMatch; cached?: boolean }
  | { status: 'none'; cached?: boolean }
  | { status: 'error'; message: string };

/**
 * Lyrics for a track from LRCLIB (YouTube-style titles and channel names are cleaned up in the
 * core). Found lyrics are cached for good, misses for a day, errors never. Only artist, title,
 * album and duration (seconds) leave the phone.
 */
export async function lyrics(track: { title: string; artist: string; album?: string | null; duration: number | null }): Promise<LyricsResult> {
  if (!native) return { status: 'error', message: 'no engine' };
  try {
    const request = JSON.stringify({ title: track.title, artist: track.artist, album: track.album ?? null, duration: track.duration ?? 0 });
    return await timed('native.lyrics', async () => JSON.parse(await native.lyrics(request)) as LyricsResult);
  } catch (e) {
    return { status: 'error', message: String(e) };
  }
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
  const parsed = timed('native.decks', () => JSON.parse(native.decks()));
  return parsed && Array.isArray(parsed.decks) ? (parsed as Decks) : null;
}

export async function waveform(id: string): Promise<Waveform | null> {
  if (!native) return null;
  const raw = (await timed('native.waveform', async () => JSON.parse(await native.waveform(id)))) as { id: string; bins: string; count: number; whole: boolean; per_second: number };
  const text = raw.bins ? atob(raw.bins) : '';
  const bins = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bins[i] = text.charCodeAt(i);
  return { id: raw.id, bins, count: raw.count, whole: raw.whole, perSecond: raw.per_second };
}

type Answer<T> = T | { error: string };

export async function home(chip: string | null): Promise<Answer<FeedPage>> {
  if (!native) return { error: 'no engine' };
  return timed('native.home', async () => JSON.parse(await native.home(chip)));
}

export async function homeMore(token: string): Promise<Answer<FeedPage>> {
  if (!native) return { error: 'no engine' };
  return timed('native.homeMore', async () => JSON.parse(await native.homeMore(token)));
}

export async function playlists(): Promise<Answer<{ items: Item[] }>> {
  if (!native) return { error: 'no engine' };
  return timed('native.playlists', async () => JSON.parse(await native.playlists()));
}

export async function album(id: string): Promise<Answer<{ playlist: string }>> {
  if (!native) return { error: 'no engine' };
  return timed('native.album', async () => JSON.parse(await native.album(id)));
}

export const signedIn = () => native?.signedIn() ?? false;
export const signIn = () => native?.signIn() ?? Promise.resolve(false);
export const signOut = () => native?.signOut() ?? Promise.resolve(false);

export function keep(name: string, value: unknown) {
  native?.keep(name, JSON.stringify(value));
}

export function kept<T>(name: string): T | null {
  const text = native?.kept(name);
  if (!text) return null;
  try {
    return JSON.parse(text) as T;
  } catch {
    return null;
  }
}

/** An installed app update: its id and when it was published (ms since 1970). */
export type OtaUpdate = { id: string; created: number };
/**
 * App updates over the air (ios/Ota.swift). `running` is the update whose JS this is (null: the JS built
 * into the app), `pending` one that is installed for the next launch, `applied` the id to tell the server.
 */
export type OtaStatus = {
  enabled: boolean;
  /** The native build; an update is made for exactly one. */
  runtime: string;
  channel: string;
  running: OtaUpdate | null;
  pending: OtaUpdate | null;
  /** The next launch goes back to the built-in JS. */
  reverting: boolean;
  applied: string | null;
};

/** Null in a build without app updates (an older binary, the web preview). */
export function otaStatus(): OtaStatus | null {
  return native?.otaStatus?.() ?? null;
}

/** Tells the app the JS came up: an update on trial is kept from now on. */
export function otaMarkGood() {
  native?.otaMarkGood?.();
}

/** Verifies (signature, every file's hash), downloads and installs an update for the next launch. */
export function otaInstall(manifest: string, signature: string, base: string): Promise<OtaStatus> {
  return native?.otaInstall ? native.otaInstall(manifest, signature, base) : Promise.reject(new Error('no updates in this build'));
}

export function failed<T extends object>(answer: Answer<T>): answer is { error: string } {
  return 'error' in answer && typeof (answer as { error: unknown }).error === 'string';
}
