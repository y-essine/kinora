/**
 * Dev-only performance spans: how long native calls (modules/kinora), backend requests
 * (src/api/client.ts) and JS-thread stalls take, read with `kdev perf` (bridge op `perf`).
 *
 * - Only recorded in dev builds (`devEnabled`); anywhere else every helper is a plain pass-through
 *   (one boolean check, no timing, no allocation).
 * - Memory is bounded: per name the last RING durations (for p50/p95) plus count/errors/max since
 *   `clear`, and a worst-10 list; stalls keep their own last STALLS entries. Nothing is sent
 *   anywhere until the laptop asks for a report.
 * - Imports nothing from modules/kinora (which imports this), only ./registry (expo and RN).
 */
import { AppState } from 'react-native';
import { devEnabled } from './registry';

const RING = 256;
const WORST = 10;
const STALLS = 100;
/** A frame this much longer than the previous one is a JS stall (the JS thread was busy). */
const STALL_MS = 50;

export type Span = { name: string; ms: number; ok: boolean; at: number; server?: number };

type Stat = { count: number; errors: number; max: number; total: number; ring: number[]; head: number; server: number[]; serverHead: number };

let on = devEnabled;
let since = Date.now();
const stats = new Map<string, Stat>();
let worst: Span[] = [];
let stalls: { ms: number; at: number }[] = [];
let stallCount = 0;
let stallTotal = 0;
let stallMax = 0;

const now = (): number => (typeof performance !== 'undefined' ? performance.now() : Date.now());

function push(ring: number[], head: number, v: number): number {
  if (ring.length < RING) ring.push(v);
  else ring[head] = v;
  return (head + 1) % RING;
}

/** Records one finished span (`server`: the backend's own time for it, from Server-Timing). */
export function record(name: string, ms: number, ok = true, server?: number) {
  if (!on) return;
  let s = stats.get(name);
  if (!s) stats.set(name, (s = { count: 0, errors: 0, max: 0, total: 0, ring: [], head: 0, server: [], serverHead: 0 }));
  s.count++;
  s.total += ms;
  if (!ok) s.errors++;
  if (ms > s.max) s.max = ms;
  s.head = push(s.ring, s.head, ms);
  if (server !== undefined) s.serverHead = push(s.server, s.serverHead, server);
  if (worst.length < WORST || ms > worst[worst.length - 1].ms) {
    worst.push({ name, ms, ok, at: Date.now(), server });
    worst.sort((a, b) => b.ms - a.ms);
    if (worst.length > WORST) worst.length = WORST;
  }
}

/** An answer that is a failure by this app's convention: `{ error: string }` or `{ status: 'error' }`. */
function failure(v: unknown): boolean {
  if (!v || typeof v !== 'object') return false;
  const o = v as { error?: unknown; status?: unknown };
  return typeof o.error === 'string' || o.status === 'error';
}

/** Runs `fn`, recording how long it took (until the promise settles, if it returns one). */
export function timed<T>(name: string, fn: () => T): T {
  if (!on) return fn();
  const t0 = now();
  let out: T;
  try {
    out = fn();
  } catch (e) {
    record(name, now() - t0, false);
    throw e;
  }
  const then = (out as { then?: unknown } | null)?.then;
  if (typeof then === 'function') {
    return (out as unknown as Promise<unknown>).then(
      (v) => {
        record(name, now() - t0, !failure(v));
        return v;
      },
      (e) => {
        record(name, now() - t0, false);
        throw e;
      },
    ) as unknown as T;
  }
  record(name, now() - t0, !failure(out));
  return out;
}

/** "METHOD /v1/library/song/abc123?x=1" -> "METHOD /v1/library/song/:key" (ids and query out of the name). */
export function routeName(method: string, path: string): string {
  const seg = path.split('?')[0].split('/');
  // seg[0] is '' (the path starts with '/'): the backend's id-carrying routes by position, then a guess.
  const [, v1, area, a, b] = seg;
  if (v1 === 'v1' && area === 'library' && a && a !== 'batch') {
    if (b !== undefined) seg[4] = ':key';
  } else if (v1 === 'v1' && area === 'analysis' && a && a !== 'lookup') seg[3] = ':video';
  else if (v1 === 'v1' && area === 'sessions' && a && a !== 'join') seg[3] = ':id';
  else
    for (let i = 1; i < seg.length; i++) if (/^[0-9a-f-]{8,}$/i.test(seg[i]) || /^\d+$/.test(seg[i])) seg[i] = ':id';
  return `${method.toUpperCase()} ${seg.join('/')}`;
}

/** The `app;dur=12.3` part of a Server-Timing header, in ms. */
export function serverTime(header: string | null | undefined): number | undefined {
  if (!header) return undefined;
  const m = /(?:^|,)\s*app\s*;[^,]*?dur=([0-9.]+)/.exec(header) ?? /dur=([0-9.]+)/.exec(header);
  const v = m ? Number(m[1]) : NaN;
  return Number.isFinite(v) ? v : undefined;
}

// ------------------------------------------------------------------ JS stalls and app start

let loop = false;
let frameAt = 0;

function frame() {
  if (!on) {
    loop = false;
    frameAt = 0;
    return;
  }
  const t = now();
  if (frameAt && t - frameAt > STALL_MS) {
    const ms = t - frameAt;
    stallCount++;
    stallTotal += ms;
    if (ms > stallMax) stallMax = ms;
    stalls.push({ ms, at: Date.now() });
    if (stalls.length > STALLS) stalls.shift();
  }
  frameAt = t;
  requestAnimationFrame(frame);
}

function startLoop() {
  if (loop || !on || typeof requestAnimationFrame !== 'function') return;
  loop = true;
  frameAt = 0; // The first frame has nothing to compare with.
  requestAnimationFrame(frame);
}

// A backgrounded app stops drawing frames; the gap is not a stall.
try {
  AppState.addEventListener('change', () => {
    frameAt = 0;
  });
} catch {}

/** When this module was evaluated, in ms since the JS runtime's time origin (about when the bundle started). */
const loadedAt = now();
let rootAt: number | null = null;

/** Call once the root has rendered (the dev bridge does, from the root's effect). */
export function markRoot() {
  if (rootAt === null) rootAt = now();
}

if (on) startLoop();

// ------------------------------------------------------------------ control and report

export function setRecording(value: boolean) {
  on = value && devEnabled;
  if (on) startLoop();
}

export function clear() {
  stats.clear();
  worst = [];
  stalls = [];
  stallCount = stallTotal = stallMax = 0;
  since = Date.now();
}

function pct(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0;
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1))];
}

const r1 = (n: number) => Math.round(n * 10) / 10;

export type Row = {
  name: string;
  count: number;
  p50: number;
  p95: number;
  max: number;
  mean: number;
  errors: number;
  /** Backend's own time (Server-Timing), when the responses carried it. */
  serverP50?: number;
  serverP95?: number;
};

export function report() {
  const rows: Row[] = [];
  for (const [name, s] of stats) {
    const sorted = [...s.ring].sort((a, b) => a - b);
    const row: Row = { name, count: s.count, p50: r1(pct(sorted, 50)), p95: r1(pct(sorted, 95)), max: r1(s.max), mean: r1(s.total / s.count), errors: s.errors };
    if (s.server.length) {
      const sv = [...s.server].sort((a, b) => a - b);
      row.serverP50 = r1(pct(sv, 50));
      row.serverP95 = r1(pct(sv, 95));
    }
    rows.push(row);
  }
  rows.sort((a, b) => b.p95 - a.p95);
  const ordered = [...stalls].sort((a, b) => b.ms - a.ms);
  return {
    recording: on,
    since,
    now: Date.now(),
    app: {
      jsLoadedAtMs: r1(loadedAt),
      rootRenderedAtMs: rootAt === null ? null : r1(rootAt),
      bundleToRootMs: rootAt === null ? null : r1(rootAt - loadedAt),
    },
    rows,
    worst: worst.map((w) => ({ ...w, ms: r1(w.ms), server: w.server === undefined ? undefined : r1(w.server) })),
    stalls: {
      thresholdMs: STALL_MS,
      count: stallCount,
      totalMs: r1(stallTotal),
      maxMs: r1(stallMax),
      p95Ms: r1(pct([...stalls.map((s) => s.ms)].sort((a, b) => a - b), 95)),
      worst: ordered.slice(0, 10).map((s) => ({ ms: r1(s.ms), at: s.at })),
    },
  };
}

export type Report = ReturnType<typeof report>;

/** The bridge op: `{ op: 'perf', action: 'on' | 'off' | 'clear' | 'report' }` (report is the default). */
export function perfOp(action: string | undefined): unknown {
  switch (action ?? 'report') {
    case 'on':
      setRecording(true);
      return { recording: on };
    case 'off':
      setRecording(false);
      return { recording: on };
    case 'clear':
      clear();
      return { cleared: true, recording: on };
    case 'report':
      return report();
    default:
      throw new Error(`unknown perf action ${action}`);
  }
}
