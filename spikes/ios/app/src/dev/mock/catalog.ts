import type { Chip, Item, TrackView } from '../../../modules/kinora/index';
import { art, hash } from './art';

/** A made-up library: nothing here exists on YouTube. */
export type Song = TrackView & { bpm: number; seconds: number };

const RAW: [string, string, number, number][] = [
  ['Midnight Circuit', 'Nova Drift', 124, 214],
  ['Glass Hours', 'Pale Harbor', 126, 231],
  ['Low Orbit', 'Kite & Ember', 122, 198],
  ['Velvet Static', 'Marlo Rey', 125, 246],
  ['Afterglow Avenue', 'The Lantern Club', 123, 207],
  ['Paper Moons', 'Sunday Cartel', 127, 223],
  ['Neon Tide', 'Nova Drift', 128, 189],
  ['Slow Burn (Dub)', 'Pale Harbor', 120, 262],
  ['Cathedral of Wires', 'Ash Meridian', 124, 275],
  ['Salt & Static', 'Marlo Rey', 126, 202],
  ['Parallel Summer', 'Kite & Ember', 125, 218],
  ['Hollow Drums', 'Ash Meridian', 130, 194],
  ['Blue Hour Radio', 'The Lantern Club', 122, 241],
  ['Lowlight', 'Sunday Cartel', 124, 229],
  ['Static Bloom', 'Nova Drift', 126, 211],
  ['Harbor Lights (Extended Mix)', 'Pale Harbor', 123, 304],
];

export const songs: Song[] = RAW.map(([title, artist, bpm, seconds]) => ({
  id: `mock-${hash(title).toString(36)}`,
  title,
  artist,
  cover: art(title + artist),
  duration: seconds,
  bpm,
  seconds,
}));

export const byId = new Map(songs.map((s) => [s.id, s]));

export function songOfItem(item: Item): Song {
  const known = byId.get(item.iid);
  if (known) return known;
  const n = hash(item.iid);
  return {
    id: item.iid,
    title: item.title,
    artist: item.subtitle.split(' · ')[0] || 'Unknown',
    cover: item.cover || art(item.title),
    duration: item.seconds || 200,
    bpm: 118 + (n % 14),
    seconds: item.seconds || 200,
  };
}

export const itemOf = (s: Song, kind = 'song'): Item => ({
  kind,
  iid: s.id,
  title: s.title,
  subtitle: s.artist,
  cover: s.cover ?? '',
  thumb: art(s.title + s.artist, 320, 180),
  seconds: s.seconds,
  badge: '',
  wide: false,
});

const VIDEO_TITLES = [
  'Boiler Room style set: Nova Drift live from a warehouse',
  'Deep house for a rainy Sunday | 2 hour mix',
  'How a kick drum is actually made',
  'Marlo Rey - Velvet Static (Official Video)',
  'Pale Harbor in the studio: building Glass Hours',
  'Late night drive, synthwave and city lights',
  'Sunday Cartel - Paper Moons (Live Session)',
  'The history of the 808, in 12 minutes',
  'Ash Meridian: Cathedral of Wires (Visualizer)',
  'Focus music: slow minimal techno, no vocals',
];

export const videos: Item[] = VIDEO_TITLES.map((title, i) => ({
  kind: 'video',
  iid: `vid-${i}`,
  title,
  subtitle: `${['Nova Drift', 'Slow Deep', 'Studio Notes', 'Marlo Rey', 'Pale Harbor', 'Night Drive', 'Sunday Cartel', 'Beat School', 'Ash Meridian', 'Focus Lab'][i]} · ${(2 + i * 3) % 9 + 1}.${i}M views · ${i + 1} days ago`,
  cover: art(title),
  thumb: art(title, 320, 180),
  seconds: [4680, 7200, 720, 233, 1260, 3600, 298, 744, 301, 5400][i],
  badge: '',
  wide: true,
}));

const list = (kind: string, iid: string, title: string, subtitle: string, badge: string, wide: boolean): Item => ({
  kind,
  iid,
  title,
  subtitle,
  cover: art(title),
  thumb: art(title, 320, wide ? 180 : 320),
  seconds: 0,
  badge,
  wide,
});

export const mixes: Item[] = [
  list('mix', 'RDmock1', 'Mix: Midnight Circuit', 'Nova Drift, Pale Harbor and more', '50', true),
  list('mix', 'RDmock2', 'Mix: Deep house essentials', 'Marlo Rey, Kite & Ember and more', '50', true),
  list('mix', 'RDmock3', 'Mix: Late night driving', 'Sunday Cartel, Ash Meridian and more', '50', true),
  list('mix', 'RDmock4', 'Mix: Warehouse techno', 'Ash Meridian, Nova Drift and more', '50', true),
];

export const playlists: Item[] = [
  list('playlist', 'PLmock1', 'Gym, 128 BPM', 'You · 42 songs', '42', false),
  list('playlist', 'PLmock2', 'Sunday morning', 'You · 18 songs', '18', false),
  list('playlist', 'PLmock3', 'Focus', 'You · 64 songs', '64', false),
  list('album', 'MPREmock4', 'Glass Hours (Album)', 'Pale Harbor · 2025', '11', false),
  { ...list('playlist', 'LL', 'Liked music', 'Auto playlist · 311 songs', '311', false), cover: '', thumb: '' },
];

export const chips: Chip[] = [
  { title: 'All', token: null },
  { title: 'Music', token: 'chip-music' },
  { title: 'Mixes', token: 'chip-mixes' },
  { title: 'Workout', token: 'chip-workout' },
  { title: 'Chill', token: 'chip-chill' },
  { title: 'Party', token: 'chip-party' },
  { title: 'Focus', token: 'chip-focus' },
];

/** What a chip's feed holds: a rotation of the songs and videos. */
export function feedOf(token: string | null): Item[] {
  const rot = token ? hash(token) % songs.length : 0;
  const tracks = songs.map((_, i) => songs[(i + rot) % songs.length]).map((s) => ({ ...itemOf(s), wide: true }));
  const out: Item[] = [];
  for (let i = 0; i < Math.max(tracks.length, videos.length); i++) {
    if (videos[(i + rot) % videos.length]) out.push(videos[(i + rot) % videos.length]);
    if (tracks[i]) out.push(tracks[i]);
  }
  return out;
}
