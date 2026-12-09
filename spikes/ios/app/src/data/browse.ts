import type { TrackView } from '../../modules/kinora';

/** A genre or mood to browse: tapping it runs `query` as a YouTube search. Curated, static. */
export type Genre = { label: string; query: string; tone: string };

/** Deep tones white text reads on (the family GeneratedCover uses). */
export const GENRES: Genre[] = [
  { label: 'Deep house', query: 'deep house', tone: '#1F5F8B' },
  { label: 'Phonk', query: 'phonk', tone: '#8B1E2D' },
  { label: 'Funk', query: 'funk', tone: '#7A4A12' },
  { label: 'Hip-hop', query: 'hip hop', tone: '#5B2A86' },
  { label: 'Lo-fi', query: 'lofi beats', tone: '#0F5C4A' },
  { label: 'Techno', query: 'techno', tone: '#2D3A8C' },
  { label: 'R&B', query: 'r&b', tone: '#6B2346' },
  { label: 'Afro house', query: 'afro house', tone: '#8A4320' },
  { label: 'Drum & bass', query: 'drum and bass', tone: '#3A4A1E' },
  { label: 'Pop', query: 'pop hits', tone: '#8C2A66' },
  { label: 'Rock', query: 'rock', tone: '#474B55' },
  { label: 'Chill', query: 'chill mix', tone: '#1B6068' },
];

export type TopArtist = { name: string; cover: string | null; songs: number };

/** YouTube's auto-made channels are "Artist - Topic"; a song's line can be "Artist · Album". */
function artistName(raw: string): string {
  return raw.split(' · ')[0].replace(/\s+-\s+Topic$/i, '').trim();
}

/**
 * The artists heard most on this phone, from the local history (newest first, each song once): most
 * songs first, the more recently heard first among equals. The picture is their newest song's cover.
 */
export function topArtists(tracks: TrackView[], max = 10): TopArtist[] {
  const found = new Map<string, TopArtist>();
  for (const t of tracks) {
    const name = artistName(t.artist ?? '');
    if (!name || name.toLowerCase() === 'unknown') continue;
    const key = name.toLowerCase();
    const known = found.get(key);
    if (known) {
      known.songs += 1;
      known.cover ??= t.cover;
    } else found.set(key, { name, cover: t.cover, songs: 1 });
  }
  // Map keeps first-seen (newest) order, and sort is stable: equals stay newest first.
  return [...found.values()].sort((a, b) => b.songs - a.songs).slice(0, max);
}
