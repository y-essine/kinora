/**
 * How much was listened to on this phone, for Kinora Wrapped: per day, each song's plays and seconds
 * heard, the hours it happened in, and the DJ's transitions (count, style, on the beat or not).
 * Recorded going forward from the engine's reports; what was played before this existed is not known
 * (history.ts keeps its own short "played lately" list, untouched by this).
 */
import { useEffect, useState } from 'react';
import { AppState } from 'react-native';
import * as Kinora from '../../modules/kinora';
import type { Snapshot } from '../../modules/kinora';
import {
  dayOf,
  emptyDay,
  emptyMix,
  emptyMonth,
  monthKey,
  monthOf,
  PLAYS_INDEX,
  validMonth,
  type DayLog,
  type MonthLog,
  type PlaysIndex,
} from './playsFormat';

/** Seconds of a song heard before it counts as played. */
const COUNTS_AFTER = 30;
/** Months of log kept in the index (older files are left behind, unread). */
const MAX_MONTHS = 36;
/** Seconds between writes while music plays (a track change or a pause writes at once). */
const WRITE_EVERY = 30;

let index: PlaysIndex = readIndex();
const months = new Map<string, MonthLog>();
const listeners = new Set<() => void>();
let dirty: string | null = null;
let wroteAt = 0;

function readIndex(): PlaysIndex {
  const kept = Kinora.kept<PlaysIndex>(PLAYS_INDEX);
  return kept && kept.v === 1 && Array.isArray(kept.months) ? kept : { v: 1, months: [], since: 0 };
}

function month(name: string): MonthLog {
  let log = months.get(name);
  if (!log) {
    log = (index.months.includes(name) ? validMonth(Kinora.kept<unknown>(monthKey(name)), name) : null) ?? emptyMonth(name);
    months.set(name, log);
  }
  return log;
}

function day(at: Date): { log: MonthLog; day: DayLog } {
  const log = month(monthOf(at));
  const d = dayOf(at);
  const found = (log.days[d] ??= emptyDay());
  dirty = log.month;
  return { log, day: found };
}

/** Writes what changed (one month file, and the index when a month began). */
export function flushPlays() {
  if (!dirty) return;
  const name = dirty;
  dirty = null;
  wroteAt = Date.now();
  if (!index.months.includes(name)) {
    index = { v: 1, months: [...index.months, name].sort().slice(-MAX_MONTHS), since: index.since || Date.now() };
    Kinora.keep(PLAYS_INDEX, index);
  }
  Kinora.keep(monthKey(name), month(name));
  listeners.forEach((l) => l());
}

/** Forgets the whole log. */
export function clearPlays() {
  for (const name of index.months) Kinora.keep(monthKey(name), null);
  index = { v: 1, months: [], since: 0 };
  Kinora.keep(PLAYS_INDEX, index);
  months.clear();
  dirty = null;
  run = null;
  mixingInto = null;
  listeners.forEach((l) => l());
}

/** Every month there is a log for, oldest first. */
export function allPlays(): MonthLog[] {
  return index.months.map(month);
}

/** When the log began (ms), or 0 before anything was heard. */
export const playsSince = () => index.since;

/** The log, read again whenever it is written. */
export function usePlays(): MonthLog[] {
  const [logs, setLogs] = useState<MonthLog[]>(() => (flushPlays(), allPlays()));
  useEffect(() => {
    const on = () => setLogs(allPlays());
    listeners.add(on);
    return () => {
      listeners.delete(on);
    };
  }, []);
  return logs;
}

// ------------------------------------------------------------------ recording

/** The song playing now, since it became the current one. */
let run: { id: string; heard: number; counted: boolean; position: number; at: number; part: number } | null = null;
/** The song the DJ is fading in, and how. */
let mixingInto: { id: string; style: Snapshot['transition']; matched: boolean; bars: number; punchy: boolean } | null = null;

/**
 * Takes one engine report (ten a second while playing). Time heard is the smaller of the clock's and
 * the song position's advance since the last report: a seek moves only the position, a pause only the
 * clock, and neither counts.
 */
export function observePlay(position: number, snap: Snapshot) {
  const now = Date.now();
  const live = snap.phase === 'playing' || snap.phase === 'mixing';
  const track = snap.current;
  if (snap.phase === 'mixing' && snap.incoming)
    mixingInto = { id: snap.incoming.id, style: snap.transition, matched: !!snap.beat?.matched, bars: snap.fade_bars, punchy: snap.energy === 'punchy' };
  if (!track) {
    if (run) flushPlays();
    run = null;
    return;
  }
  if (!run || run.id !== track.id) {
    run = { id: track.id, heard: 0, counted: false, position, at: now, part: 0 };
    const mixed = mixingInto?.id === track.id ? mixingInto : null;
    if (snap.phase !== 'mixing') mixingInto = null;
    if (live || mixed) {
      const at = new Date(now);
      const { log, day: d } = day(at);
      log.meta[track.id] = [track.title, track.artist, track.cover];
      const t = (d.t[track.id] ??= [0, 0, 0]);
      if (mixed) {
        t[2] += 1;
        const mix = (d.mix ??= emptyMix());
        mix.n += 1;
        if (mixed.matched) mix.matched += 1;
        if (mixed.punchy) mix.punchy += 1;
        mix.bars += mixed.bars;
        mix.styles[mixed.style] = (mix.styles[mixed.style] ?? 0) + 1;
      }
    }
    flushPlays();
    return;
  }
  const heard = live ? Math.min((now - run.at) / 1000, position - run.position) : 0;
  run.at = now;
  run.position = position;
  if (heard > 0 && heard < 900) {
    run.part += heard;
    run.heard += heard;
    // Whole seconds only reach the log.
    const whole = Math.floor(run.part);
    const counts = !run.counted && run.heard >= Math.min(COUNTS_AFTER, (track.duration ?? COUNTS_AFTER) * 0.8);
    if (whole > 0 || counts) {
      run.part -= whole;
      const at = new Date(now);
      const { log, day: d } = day(at);
      if (!log.meta[track.id]) log.meta[track.id] = [track.title, track.artist, track.cover];
      const t = (d.t[track.id] ??= [0, 0, 0]);
      t[1] += whole;
      d.h[at.getHours()] = (d.h[at.getHours()] ?? 0) + whole;
      if (counts) {
        run.counted = true;
        t[0] += 1;
        flushPlays();
      }
    }
  }
  if (!live || now - wroteAt > WRITE_EVERY * 1000) flushPlays();
}

// Leaving the app writes what is pending: iOS may not come back to this JS.
AppState.addEventListener('change', (state) => {
  if (state !== 'active') flushPlays();
});
