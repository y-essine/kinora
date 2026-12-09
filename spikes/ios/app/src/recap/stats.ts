/**
 * Kinora Wrapped's numbers, worked out from the play log (src/data/plays.ts). Only what was really
 * recorded: a part with too little behind it says so (`enough`, `mixes.n === 0`, `busiest === null`)
 * and its slide shows a "keep listening" variant instead of a made-up figure.
 */
import type { Transition } from '../../modules/kinora';
import type { MonthLog } from '../data/playsFormat';
import { monthOf } from '../data/playsFormat';

export type Period = 'month' | 'all';

export type TopTrack = { id: string; title: string; artist: string; cover: string | null; plays: number; seconds: number };
export type TopArtist = { name: string; plays: number; seconds: number; covers: string[]; share: number };
export type Daypart = 'morning' | 'afternoon' | 'evening' | 'night';
export type Persona = { label: string; why: string };

export type Recap = {
  period: Period;
  /** "December" or "All time". */
  label: string;
  seconds: number;
  minutes: number;
  plays: number;
  /** Different songs played at least once. */
  tracks: number;
  artists: number;
  /** Days with any listening. */
  days: number;
  topTracks: TopTrack[];
  topArtists: TopArtist[];
  mixes: { n: number; matched: number; style: Transition | null; styleShare: number; bars: number; punchy: number };
  busiest: { date: Date; seconds: number } | null;
  /** Seconds heard in each hour of the day. */
  hours: number[];
  peakHour: number;
  daypart: Daypart;
  /** That part of the day's share of all listening, 0..1. */
  daypartShare: number;
  persona: Persona;
  /** False while there is too little for a recap: the story is then a short "keep listening". */
  enough: boolean;
};

/** Below this, a recap would be numbers about nothing. */
const ENOUGH_SECONDS = 10 * 60;
const ENOUGH_PLAYS = 5;

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** YouTube's auto-made channels are "Artist - Topic". */
const artistName = (raw: string) => raw.split(' · ')[0].replace(/\s+-\s+Topic$/i, '').trim() || 'Unknown';

export const STYLE_NAMES: Record<Transition, string> = { auto: 'Auto', blend: 'Blend', filter: 'Filter', echo: 'Echo' };

const DAYPARTS: { name: Daypart; from: number; to: number }[] = [
  { name: 'morning', from: 5, to: 12 },
  { name: 'afternoon', from: 12, to: 18 },
  { name: 'evening', from: 18, to: 22 },
  { name: 'night', from: 22, to: 29 },
];

export function summarize(logs: MonthLog[], period: Period, now = new Date()): Recap {
  const thisMonth = monthOf(now);
  const used = period === 'month' ? logs.filter((l) => l.month === thisMonth) : logs;

  const tracks = new Map<string, TopTrack>();
  const hours = new Array<number>(24).fill(0);
  const styles: Partial<Record<Transition, number>> = {};
  const mixes = { n: 0, matched: 0, bars: 0, punchy: 0 };
  let seconds = 0;
  let days = 0;
  let busiest: Recap['busiest'] = null;
  let longestDay = 0;

  for (const log of used) {
    const [year, month] = log.month.split('-').map(Number);
    for (const [dd, day] of Object.entries(log.days)) {
      let daySeconds = 0;
      for (const [id, [plays, heard]] of Object.entries(day.t)) {
        const meta = log.meta[id];
        if (!meta) continue;
        daySeconds += heard;
        const t = tracks.get(id) ?? { id, title: meta[0], artist: artistName(meta[1]), cover: meta[2], plays: 0, seconds: 0 };
        t.plays += plays;
        t.seconds += heard;
        if (!t.cover && meta[2]) t.cover = meta[2];
        tracks.set(id, t);
      }
      for (let h = 0; h < 24; h++) hours[h] += day.h?.[h] ?? 0;
      if (day.mix) {
        mixes.n += day.mix.n;
        mixes.matched += day.mix.matched;
        mixes.bars += day.mix.bars;
        mixes.punchy += day.mix.punchy;
        for (const [style, n] of Object.entries(day.mix.styles)) styles[style as Transition] = (styles[style as Transition] ?? 0) + (n ?? 0);
      }
      if (daySeconds <= 0) continue;
      days += 1;
      seconds += daySeconds;
      longestDay = Math.max(longestDay, daySeconds);
      if (!busiest || daySeconds > busiest.seconds) busiest = { date: new Date(year, month - 1, Number(dd)), seconds: daySeconds };
    }
  }

  const played = [...tracks.values()].filter((t) => t.plays > 0);
  const plays = played.reduce((sum, t) => sum + t.plays, 0);
  const topTracks = [...played].sort((a, b) => b.plays - a.plays || b.seconds - a.seconds).slice(0, 5);

  const byArtist = new Map<string, TopArtist & { list: TopTrack[] }>();
  for (const t of tracks.values()) {
    const a = byArtist.get(t.artist) ?? { name: t.artist, plays: 0, seconds: 0, covers: [], share: 0, list: [] };
    a.plays += t.plays;
    a.seconds += t.seconds;
    a.list.push(t);
    byArtist.set(t.artist, a);
  }
  const topArtists: TopArtist[] = [...byArtist.values()]
    .sort((a, b) => b.seconds - a.seconds)
    .slice(0, 3)
    .map(({ list, ...a }) => ({
      ...a,
      share: seconds > 0 ? a.seconds / seconds : 0,
      covers: [...new Set(list.sort((x, y) => y.seconds - x.seconds).map((t) => t.cover).filter((c): c is string => !!c))].slice(0, 3),
    }));

  let style: Transition | null = null;
  for (const s of Object.keys(styles) as Transition[]) if (!style || (styles[s] ?? 0) > (styles[style] ?? 0)) style = s;

  const peakHour = hours.indexOf(Math.max(...hours));
  const hourSum = hours.reduce((a, b) => a + b, 0);
  const partSeconds = (p: (typeof DAYPARTS)[number]) => {
    let sum = 0;
    for (let h = p.from; h < p.to; h++) sum += hours[h % 24];
    return sum;
  };
  const part = DAYPARTS.reduce((best, p) => (partSeconds(p) > partSeconds(best) ? p : best), DAYPARTS[0]);
  const daypartShare = hourSum > 0 ? partSeconds(part) / hourSum : 0;
  const nightShare = hourSum > 0 ? partSeconds(DAYPARTS[3]) / hourSum : 0;
  const morningShare = hourSum > 0 ? partSeconds(DAYPARTS[0]) / hourSum : 0;

  const base = {
    period,
    label: period === 'month' ? MONTHS[now.getMonth()] : 'All time',
    seconds,
    minutes: Math.round(seconds / 60),
    plays,
    tracks: played.length,
    artists: byArtist.size,
    days,
    topTracks,
    topArtists,
    mixes: { ...mixes, style, styleShare: style && mixes.n > 0 ? (styles[style] ?? 0) / mixes.n : 0 },
    busiest: days >= 2 ? busiest : null,
    hours,
    peakHour,
    daypart: part.name,
    daypartShare,
    enough: seconds >= ENOUGH_SECONDS && plays >= ENOUGH_PLAYS,
  };
  return { ...base, persona: personaOf({ ...base, nightShare, morningShare, longestDay }) };
}

const percent = (share: number) => `${Math.round(share * 100)}%`;

/**
 * A label for how this phone listens, from the habits the log shows. Each candidate scores how strongly
 * it applies (0 = not at all); the strongest wins, and "Selector" is what is left when nothing stands out.
 */
function personaOf(r: Omit<Recap, 'persona'> & { nightShare: number; morningShare: number; longestDay: number }): Persona {
  const top = r.topTracks[0];
  const artist = r.topArtists[0];
  const mixRate = r.plays > 0 ? r.mixes.n / r.plays : 0;
  const repeat = r.tracks > 0 ? r.plays / r.tracks : 0;
  const candidates: (Persona & { score: number })[] = [
    {
      label: 'Night Drifter',
      why: `${percent(r.nightShare)} of your listening happened after 10 PM.`,
      score: r.nightShare >= 0.35 ? r.nightShare * 2 : 0,
    },
    {
      label: 'Dawn Patrol',
      why: `${percent(r.morningShare)} of your listening happened before noon.`,
      score: r.morningShare >= 0.45 ? r.morningShare * 1.6 : 0,
    },
    {
      label: 'Bass Chaser',
      why: `${percent(r.mixes.n ? r.mixes.punchy / r.mixes.n : 0)} of your mixes ran on Punchy energy.`,
      score: r.mixes.n >= 8 && r.mixes.punchy / r.mixes.n >= 0.5 ? 0.5 + r.mixes.punchy / r.mixes.n / 2 : 0,
    },
    {
      label: 'Loop Devotee',
      why: top ? `You played "${top.title}" ${top.plays} times. It still isn't enough.` : '',
      score: top && r.plays >= 12 && (top.plays / r.plays >= 0.18 || repeat >= 3.5) ? 0.55 + top.plays / r.plays : 0,
    },
    {
      label: 'Day One',
      why: artist ? `${percent(artist.share)} of your time went to ${artist.name}. Loyal.` : '',
      score: artist && artist.share >= 0.4 ? 0.3 + artist.share : 0,
    },
    {
      label: 'Crate Digger',
      why: `${r.tracks} different songs, and you rarely played one twice.`,
      score: r.tracks >= 25 && repeat <= 1.3 ? 0.85 : 0,
    },
    {
      label: 'Seamless Operator',
      why: `The DJ blended ${r.mixes.n} songs into the next for you: you never let the music stop.`,
      score: r.mixes.n >= 10 && mixRate >= 0.7 ? 0.45 + Math.min(mixRate, 1) / 2 : 0,
    },
    {
      label: 'Marathoner',
      why: `Your longest day ran ${Math.round(r.longestDay / 60)} minutes of music.`,
      score: r.longestDay >= 3 * 3600 ? 0.6 + Math.min(r.longestDay / (10 * 3600), 0.4) : 0,
    },
  ];
  const best = candidates.reduce((a, b) => (b.score > a.score ? b : a));
  if (best.score > 0) return { label: best.label, why: best.why };
  return { label: 'Selector', why: `${r.tracks} songs by ${r.artists} artists: you play a bit of everything.` };
}

/** "11 PM", "9 AM". */
export function hourLabel(h: number): string {
  const n = h % 12 === 0 ? 12 : h % 12;
  return `${n} ${h < 12 ? 'AM' : 'PM'}`;
}

/** "1,204". */
export const count = (n: number) => String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ',');

/** "3 h 12 min" or "47 min". */
export function span(seconds: number): string {
  const m = Math.round(seconds / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;
}

const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
/** "Saturday, December 5". */
export const dayLabel = (d: Date) => `${WEEKDAYS[d.getDay()]}, ${MONTHS[d.getMonth()]} ${d.getDate()}`;

/** The recap as a few lines of text, for the share sheet. */
export function shareText(r: Recap): string {
  const lines = [`My Kinora Wrapped · ${r.label}`, `${count(r.minutes)} minutes of music, ${count(r.plays)} plays`];
  if (r.topArtists[0]) lines.push(`Top artist: ${r.topArtists[0].name}`);
  if (r.topTracks[0]) lines.push(`Top song: ${r.topTracks[0].title} by ${r.topTracks[0].artist}`);
  if (r.mixes.n > 0) lines.push(`${count(r.mixes.n)} transitions mixed by the DJ`);
  lines.push(`DJ persona: ${r.persona.label}`);
  return lines.join('\n');
}
