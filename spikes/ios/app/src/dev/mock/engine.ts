/**
 * A JS stand-in for the native DJ engine (modules/kinora/index.web.ts re-exports it), so the app
 * runs in a browser: fake songs, a session that plays and mixes in real time, Home and search
 * fixtures, beat grids and waveforms for the Decks. The exports match modules/kinora/index.ts
 * (checked by the compiler in index.web.ts).
 *
 * URL query: ?fixture=playing|paused|mixing|empty|signedout|error  ?pos=SECONDS  ?freeze=1
 */
import type {
  BeatView,
  Command,
  Deck,
  Decks,
  FeedPage,
  Found,
  Item,
  Phase,
  Snapshot,
  TrackView,
  Waveform,
} from '../../../modules/kinora/index';
import { chips, feedOf, itemOf, mixes, playlists as playlistItems, songOfItem, songs, type Song } from './catalog';
import { hash } from './art';
import { dayOf, emptyDay, emptyMix, emptyMonth, monthKey, monthOf, PLAYS_INDEX, type MonthLog, type PlaysIndex } from '../../data/playsFormat';

const query = typeof location !== 'undefined' ? new URLSearchParams(location.search) : new URLSearchParams();
const fixture = query.get('fixture') ?? 'playing';
const frozen = query.has('freeze');

type State = {
  current: Song | null;
  queue: Song[];
  history: Song[];
  position: number;
  paused: boolean;
  /** Which deck (0 = A, 1 = B) holds the current track. */
  deck: 0 | 1;
  master: number;
  fade_bars: number;
  match_beats: boolean;
  start_on_beat: boolean;
  transition: Snapshot['transition'];
  energy: Snapshot['energy'];
  error: string | null;
};

const BAR = (bpm: number) => (4 * 60) / bpm;
/** Seconds before the end of a track where the fade is over (the outro that plays on its own). */
const TAIL = 14;

const s: State = {
  current: null,
  queue: [],
  history: [],
  position: 0,
  paused: false,
  deck: 0,
  master: 1,
  fade_bars: 16,
  match_beats: true,
  start_on_beat: true,
  transition: 'auto',
  energy: 'smooth',
  error: null,
};

let signed = fixture !== 'signedout';
let lastAt = Date.now();

function fadeSeconds(out: Song): number {
  return s.fade_bars > 0 ? s.fade_bars * BAR(out.bpm) : 0;
}
const fadeStart = (out: Song) => (out.duration ?? out.seconds) - TAIL - fadeSeconds(out);

function startSession(first: Song, from = 0) {
  s.current = first;
  s.position = from;
  s.paused = false;
  s.deck = 0;
  s.history = [];
  s.queue = songs
    .filter((x) => x.id !== first.id)
    .slice(hash(first.id) % 4)
    .concat(songs)
    .filter((x, i, all) => x.id !== first.id && all.findIndex((y) => y.id === x.id) === i)
    .slice(0, 8);
  s.error = null;
}

function applyFixture() {
  switch (fixture) {
    case 'empty':
    case 'signedout':
      return;
    case 'error':
      startSession(songs[0], 63);
      s.error = 'Could not read the next track: the stream timed out. Skipping it.';
      break;
    case 'mixing': {
      startSession(songs[0], 0);
      s.position = fadeStart(songs[0]) + fadeSeconds(songs[0]) * 0.42;
      break;
    }
    case 'paused':
      startSession(songs[1], 97);
      s.paused = true;
      break;
    default:
      startSession(songs[0], 71);
  }
  const pos = query.get('pos');
  if (pos != null && s.current) s.position = Number(pos) || 0;
}
applyFixture();

/** Brings the session up to the present: the position moves, a mix starts and ends, tracks change. */
function advance() {
  const now = Date.now();
  const dt = (now - lastAt) / 1000;
  lastAt = now;
  if (frozen || s.paused || !s.current) return;
  s.position += Math.min(dt, 2);
  for (let guard = 0; guard < 3; guard++) {
    const out = s.current;
    const next = s.queue[0];
    if (!out) return;
    const dur = out.duration ?? out.seconds;
    const fs = fadeStart(out);
    const end = s.fade_bars > 0 && next ? fs + fadeSeconds(out) : dur;
    if (s.position < end) return;
    if (!next) {
      s.paused = true;
      s.position = dur;
      return;
    }
    // The incoming track has been playing since the fade began.
    const into = s.fade_bars > 0 ? s.position - fs : 0;
    s.history.push(out);
    s.current = s.queue.shift()!;
    s.position = into;
    s.deck = s.deck === 0 ? 1 : 0;
  }
}

const phaseNow = (): Phase => {
  if (!s.current) return 'idle';
  if (s.paused) return 'paused';
  return isMixing() ? 'mixing' : 'playing';
};

function isMixing(): boolean {
  const out = s.current;
  const next = s.queue[0];
  if (!out || !next || s.fade_bars <= 0) return false;
  const fs = fadeStart(out);
  return s.position >= fs && s.position < fs + fadeSeconds(out);
}

function mixProgress(): number {
  const out = s.current;
  if (!out || !isMixing()) return 0;
  return Math.min(1, Math.max(0, (s.position - fadeStart(out)) / fadeSeconds(out)));
}

const view = (t: Song): TrackView => ({ id: t.id, title: t.title, artist: t.artist, cover: t.cover, duration: t.duration });

function beatView(): BeatView {
  const out = s.current;
  const next = s.queue[0];
  if (!out) return { bpm_out: null, bpm_in: null, stretch_percent: null, matched: false, error_ms: null };
  if (!next) return { bpm_out: out.bpm, bpm_in: null, stretch_percent: null, matched: false, error_ms: null };
  const stretch = (out.bpm / next.bpm - 1) * 100;
  const matched = s.match_beats && Math.abs(stretch) < 8;
  return {
    bpm_out: out.bpm,
    bpm_in: next.bpm,
    stretch_percent: stretch,
    matched,
    error_ms: matched ? (hash(next.id) % 9) - 4 : null,
  };
}

// ----------------------------------------------------------------- the module API

export const available = true;

export function startError(): string | null {
  return null;
}

export function snapshot(): Snapshot | null {
  advance();
  const mixing = isMixing();
  const cur = s.current;
  return {
    phase: phaseNow(),
    current: cur ? view(cur) : null,
    incoming: mixing && s.queue[0] ? view(s.queue[0]) : null,
    queue: (mixing ? s.queue.slice(1) : s.queue).map(view),
    position: s.position,
    duration: cur ? (cur.duration ?? cur.seconds) : null,
    mix: mixProgress(),
    master: s.master,
    fade_bars: s.fade_bars,
    match_beats: s.match_beats,
    start_on_beat: s.start_on_beat,
    transition: s.transition,
    energy: s.energy,
    beat: beatView(),
    can_go_back: s.history.length > 0,
    error: s.error,
  };
}

const listeners = new Set<(snapshot: Snapshot) => void>();
let timer: ReturnType<typeof setInterval> | null = null;

function emit() {
  const snap = snapshot();
  if (snap) listeners.forEach((cb) => cb(snap));
}

export function onChange(cb: (snapshot: Snapshot) => void): () => void {
  listeners.add(cb);
  if (!timer && !frozen) timer = setInterval(emit, 250);
  return () => {
    listeners.delete(cb);
    if (listeners.size === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}

const changed = () => emit();

export function send(command: Command): string | null {
  advance();
  switch (command.cmd) {
    case 'start': {
      const seed = command.seed;
      const found = songs.find((x) => x.id === seed);
      startSession(found ?? songs[hash(seed) % songs.length]);
      break;
    }
    case 'play':
      s.paused = false;
      break;
    case 'pause':
      s.paused = true;
      break;
    case 'toggle':
      s.paused = !s.paused;
      break;
    case 'next': {
      const next = s.queue.shift();
      if (s.current && next) {
        s.history.push(s.current);
        s.current = next;
        s.position = 0;
        s.deck = s.deck === 0 ? 1 : 0;
      }
      break;
    }
    case 'previous': {
      const back = s.history.pop();
      if (back && s.current) {
        s.queue.unshift(s.current);
        s.current = back;
        s.position = 0;
        s.deck = s.deck === 0 ? 1 : 0;
      }
      break;
    }
    case 'seek':
      s.position = Math.max(0, command.seconds);
      break;
    case 'volume':
      s.master = command.level;
      break;
    case 'fadeBars':
      s.fade_bars = command.bars;
      break;
    case 'matchBeats':
      s.match_beats = command.on;
      break;
    case 'transition':
      s.transition = command.transition;
      break;
    case 'energy':
      s.energy = command.energy;
      break;
    case 'playNow': {
      const song = songOfItem(command.item);
      if (s.current) s.history.push(s.current);
      s.current = song;
      s.position = 0;
      s.paused = false;
      s.deck = s.deck === 0 ? 1 : 0;
      break;
    }
    case 'playNext':
      s.queue.unshift(songOfItem(command.item));
      break;
    case 'enqueue':
      s.queue.push(songOfItem(command.item));
      break;
    case 'remove':
      s.queue = s.queue.filter((x) => x.id !== command.id);
      break;
    case 'moveTo': {
      const at = s.queue.findIndex((x) => x.id === command.id);
      if (at >= 0) {
        const [song] = s.queue.splice(at, 1);
        s.queue.splice(Math.max(0, Math.min(s.queue.length, command.index)), 0, song);
      }
      break;
    }
    case 'flag':
      break;
  }
  changed();
  return null;
}

export async function search(q: string): Promise<Found> {
  await new Promise((r) => setTimeout(r, 60));
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = songs.filter((x) => words.some((w) => `${x.title} ${x.artist}`.toLowerCase().includes(w)));
  const pool = hits.length > 0 ? hits : songs.slice(hash(q) % 6);
  // A few more rows, as a real search returns: the same songs again as other uploads.
  const extra = pool.slice(0, 4).map((x, i) => ({
    ...itemOf(x),
    iid: `${x.id}-live${i}`,
    title: `${x.title} (Live)`,
    seconds: x.seconds + 40,
  }));
  return { tracks: [...pool.map((x) => itemOf(x)), ...extra], lists: [], corrected: '' };
}

export function watchDecks(_on: boolean) {}

function analysis(song: Song) {
  const d = song.duration ?? song.seconds;
  const at = (f: number) => Math.round(f * d);
  const sections = [
    { start: 0, end: at(0.12), kind: 'intro' },
    { start: at(0.12), end: at(0.2), kind: 'build' },
    { start: at(0.2), end: at(0.45), kind: 'drop' },
    { start: at(0.45), end: at(0.57), kind: 'break' },
    { start: at(0.57), end: at(0.85), kind: 'drop' },
    { start: at(0.85), end: d, kind: 'outro' },
  ];
  return {
    bpm: song.bpm,
    downbeat: 0.18,
    bars_sure: true,
    phrase_bars: 8,
    sections,
    drop: sections[2].start,
    outro: sections[5].start,
  };
}

function emptyDeck(): Deck {
  return {
    track: null,
    role: 'idle',
    state: 'empty',
    ready: false,
    position: 0,
    duration: null,
    rate: 1,
    gain: 0,
    grid: null,
    grid_from: '',
    beats_pending: false,
    entry: null,
    start: 0,
    fade: null,
    sync: { kind: 'none' },
    wave: 'waiting',
    wave_seconds: 0,
    analysis: null,
  };
}

function deckOf(song: Song, over: Partial<Deck>): Deck {
  const a = analysis(song);
  return {
    ...emptyDeck(),
    track: view(song),
    state: 'playing',
    ready: true,
    duration: song.duration,
    grid: { bpm: song.bpm, anchor: a.downbeat, confidence: 0.92 },
    grid_from: 'analysis',
    wave: 'whole',
    wave_seconds: song.seconds,
    analysis: a,
    ...over,
  };
}

export function decks(): Decks | null {
  advance();
  const out = s.current;
  if (!out) return { phase: 'idle', mix: 0, beat: beatView(), fader: null, decks: [emptyDeck(), emptyDeck()] };
  const next = s.queue[0];
  const mixing = isMixing();
  const beat = beatView();
  const rate = beat.matched && next ? out.bpm / next.bpm : 1;
  const fs = fadeStart(out);
  const mix = mixProgress();
  const playingState = s.paused ? 'paused' : 'playing';
  const outDeck = deckOf(out, {
    role: mixing ? 'outgoing' : 'live',
    state: playingState,
    position: s.position,
    gain: mixing ? Math.cos(mix * Math.PI * 0.5) : 1,
    fade: s.fade_bars > 0 && next ? [fs, fs + fadeSeconds(out)] : null,
  });
  const inDeck = next
    ? deckOf(next, {
        role: mixing ? 'incoming' : 'next',
        state: mixing ? playingState : 'paused',
        position: mixing ? (s.position - fs) * rate : 0,
        rate,
        gain: mixing ? Math.sin(mix * Math.PI * 0.5) : 0,
        entry: { start: 0 },
        sync: beat.matched
          ? { kind: 'matched', rate, multiple: 1, forecast: !mixing }
          : { kind: 'too-far', stretch: (out.bpm / next.bpm - 1) },
      })
    : emptyDeck();
  const pair: Deck[] = s.deck === 0 ? [outDeck, inDeck] : [inDeck, outDeck];
  return { phase: phaseNow(), mix, beat, fader: mixing ? (s.deck === 0 ? mix : 1 - mix) : null, decks: pair };
}

const waves = new Map<string, Waveform>();

function wave(id: string): Waveform | null {
  const have = waves.get(id);
  if (have) return have;
  const song = songs.find((x) => x.id === id) ?? null;
  const dur = song?.seconds ?? 200;
  const bpm = song?.bpm ?? 124;
  const perSecond = 10;
  const count = Math.floor(dur * perSecond);
  const bins = new Uint8Array(count * 4);
  const energyAt = (f: number) =>
    f < 0.12 ? 0.35 : f < 0.2 ? 0.35 + ((f - 0.12) / 0.08) * 0.35 : f < 0.45 ? 1 : f < 0.57 ? 0.4 : f < 0.85 ? 1 : 0.5;
  for (let i = 0; i < count; i++) {
    const t = i / perSecond;
    const e = energyAt(t / dur);
    const phase = ((t * bpm) / 60) % 1;
    const kick = Math.exp(-phase * 7);
    const noise = ((Math.sin(i * 12.9898 + hash(id) * 0.001) * 43758.5453) % 1 + 1) % 1;
    const amp = Math.min(1, 0.22 + 0.5 * e + 0.28 * kick * e + 0.08 * noise);
    bins[i * 4] = Math.max(1, Math.round(amp * 255));
    bins[i * 4 + 1] = Math.round(Math.min(1, kick * e + 0.15 * e) * 255);
    bins[i * 4 + 2] = Math.round(Math.min(1, 0.35 * e + 0.2 * noise) * 255);
    bins[i * 4 + 3] = Math.round(Math.min(1, e * (0.18 + 0.25 * (i % 2) + 0.2 * noise)) * 255);
  }
  const made = { id, bins, count, whole: true, perSecond };
  waves.set(id, made);
  return made;
}

export async function waveform(id: string): Promise<Waveform | null> {
  return wave(id);
}

type Answer<T> = T | { error: string };

export async function home(chip: string | null): Promise<Answer<FeedPage>> {
  await new Promise((r) => setTimeout(r, 80));
  if (!signed) return { error: 'Not signed in' };
  if (chip == null) return { videos: feedOf(null), lists: mixes, chips, next: 'more' };
  return { videos: feedOf(chip), lists: [], chips: [], next: 'more' };
}

export async function homeMore(_token: string): Promise<Answer<FeedPage>> {
  return { videos: [], lists: [], chips: [], next: null };
}

export async function playlists(): Promise<Answer<{ items: Item[] }>> {
  return { items: signed ? playlistItems : [] };
}

export async function album(id: string): Promise<Answer<{ playlist: string }>> {
  return { playlist: id };
}

export const signedIn = () => signed;
export const signIn = async () => {
  signed = true;
  return true;
};
export const signOut = async () => {
  signed = false;
  return true;
};

/**
 * Seven weeks of listening for Kinora Wrapped's preview (the play log's format, src/data/playsFormat.ts):
 * most evenings and nights, a few favourites played again and again, most songs mixed into by the DJ.
 * The same on every load for a given day (seeded by hash, not Math.random).
 */
function seedPlays(): [string, string][] {
  const logs = new Map<string, MonthLog>();
  const now = new Date();
  // Favourites first: the earlier a song is in this list, the more often it comes up.
  const weights = songs.map((_, i) => 1 / (1 + i * 0.35));
  const total = weights.reduce((a, b) => a + b, 0);
  const pick = (n: number) => {
    let at = ((n % 10000) / 10000) * total;
    for (let i = 0; i < songs.length; i++) if ((at -= weights[i]) <= 0) return songs[i];
    return songs[0];
  };
  for (let back = 48; back >= 0; back--) {
    const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - back);
    const seed = hash(`day-${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`);
    if (seed % 5 === 0) continue;
    const month = monthOf(date);
    const log = logs.get(month) ?? emptyMonth(month);
    logs.set(month, log);
    const day = (log.days[dayOf(date)] = emptyDay());
    const weekend = date.getDay() === 6 || date.getDay() === 5;
    const plays = 4 + (seed % 9) + (weekend ? 14 : 0);
    const mix = (day.mix = emptyMix());
    for (let p = 0; p < plays; p++) {
      const n = hash(`${seed}-${p}`);
      const song = pick(n);
      const heard = Math.round(song.seconds * (0.55 + ((n >>> 6) % 40) / 100));
      // Late hours mostly: 9 PM to 2 AM, with some afternoons.
      const hour = (n >>> 3) % 10 < 7 ? (21 + ((n >>> 9) % 6)) % 24 : 13 + ((n >>> 9) % 6);
      const mixed = p > 0 && (n >>> 12) % 10 < 8;
      log.meta[song.id] = [song.title, song.artist, song.cover];
      const t = (day.t[song.id] ??= [0, 0, 0]);
      t[0] += 1;
      t[1] += heard;
      day.h[hour] += heard;
      if (mixed) {
        t[2] += 1;
        const style = (['blend', 'blend', 'blend', 'filter', 'echo', 'auto'] as const)[(n >>> 15) % 6];
        mix.n += 1;
        mix.matched += (n >>> 18) % 10 < 8 ? 1 : 0;
        mix.bars += style === 'blend' ? 4 : 8;
        mix.punchy += (n >>> 21) % 10 < 3 ? 1 : 0;
        mix.styles[style] = (mix.styles[style] ?? 0) + 1;
      }
    }
  }
  const index: PlaysIndex = { v: 1, months: [...logs.keys()].sort(), since: now.getTime() - 48 * 86400000 };
  return [[PLAYS_INDEX, JSON.stringify(index)], ...[...logs].map(([month, log]): [string, string] => [monthKey(month), JSON.stringify(log)])];
}

// Seeded so previews show a phone that has been used (Search's artists and recent searches); not `empty`.
const kept_ = new Map<string, string>(
  query.get('fixture') === 'empty'
    ? []
    : [
        ['history', JSON.stringify({ tracks: songs.slice(0, 14), sources: [] })],
        ...seedPlays(),
        ['recent-searches', JSON.stringify(['nova drift', 'deep house', 'slow burn dub'])],
      ],
);
export function keep(name: string, value: unknown) {
  kept_.set(name, JSON.stringify(value));
}
export function kept<T>(name: string): T | null {
  const text = kept_.get(name);
  return text ? (JSON.parse(text) as T) : null;
}

// App updates: none in a browser, unless `?ota=update|pending` asks for a pretend one (Settings > About).
export type { OtaStatus, OtaUpdate } from '../../../modules/kinora/index';
export function otaStatus(): import('../../../modules/kinora/index').OtaStatus | null {
  const demo = query.get('ota');
  if (!demo) return null;
  const update = { id: '20261209-143200-0a1b2c3d', created: Date.UTC(2026, 11, 9, 13, 32) };
  return { enabled: false, runtime: '3fa9c1d2e4b5a697', channel: 'main', running: demo === 'builtin' ? null : update, pending: demo === 'pending' ? { id: 'next', created: update.created + 86400000 } : null, reverting: false, applied: update.id };
}
export function otaMarkGood() {}
export function otaInstall(_manifest: string, _signature: string, _base: string): Promise<import('../../../modules/kinora/index').OtaStatus> {
  return Promise.reject(new Error('no updates in the web preview'));
}

export function failed<T extends object>(answer: Answer<T>): answer is { error: string } {
  return 'error' in answer && typeof (answer as { error: unknown }).error === 'string';
}
