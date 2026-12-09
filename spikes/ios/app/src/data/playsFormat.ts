/**
 * The play log's shape on disk (see plays.ts, which writes it). Kept apart from the store so the web
 * mock (src/dev/mock/engine.ts) can seed the same format without importing the engine.
 *
 * One kept file a month (`plays-2026-12`), so a write stays small however long the app is used, and an
 * index (`plays`) naming the months there are. Everything is whole numbers, added up as the music plays:
 * nothing is stored per play.
 */
import type { Transition } from '../../modules/kinora';

/** A song on one day: times played (30 s heard counts as one), seconds heard, times the DJ mixed into it. */
export type TrackLog = [plays: number, seconds: number, mixedInto: number];

/** The DJ's transitions on one day. */
export type MixLog = {
  n: number;
  /** How many landed on the beat. */
  matched: number;
  /** Bars of fade, summed (the average is `bars / n`). */
  bars: number;
  /** How many ran with Punchy energy. */
  punchy: number;
  /** By mix style, as set when the mix began. */
  styles: Partial<Record<Transition, number>>;
};

export type DayLog = {
  /** By track id. */
  t: Record<string, TrackLog>;
  /** Seconds heard in each hour of the day (24, local time). */
  h: number[];
  mix?: MixLog;
};

export type MonthLog = {
  v: 1;
  /** `2026-12`. */
  month: string;
  /** By day of the month, `01`..`31`. */
  days: Record<string, DayLog>;
  /** What the track ids are: title, artist, cover. */
  meta: Record<string, [title: string, artist: string, cover: string | null]>;
};

export type PlaysIndex = { v: 1; months: string[]; since: number };

export const PLAYS_INDEX = 'plays';
/** Kept names are letters, digits, - and _ only. */
export const monthKey = (month: string) => `plays-${month}`;

const two = (n: number) => String(n).padStart(2, '0');
/** `2026-12` and `09` for a moment, in the phone's own time. */
export const monthOf = (at: Date) => `${at.getFullYear()}-${two(at.getMonth() + 1)}`;
export const dayOf = (at: Date) => two(at.getDate());

export const emptyMonth = (month: string): MonthLog => ({ v: 1, month, days: {}, meta: {} });
export const emptyDay = (): DayLog => ({ t: {}, h: new Array(24).fill(0) });
export const emptyMix = (): MixLog => ({ n: 0, matched: 0, bars: 0, punchy: 0, styles: {} });

/** A month file as read back: anything that is not this version's shape reads as nothing. */
export function validMonth(log: unknown, month: string): MonthLog | null {
  const m = log as MonthLog | null;
  if (!m || m.v !== 1 || typeof m.days !== 'object' || !m.days || typeof m.meta !== 'object' || !m.meta) return null;
  return { ...m, month };
}
