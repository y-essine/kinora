import { router } from 'expo-router';
import * as Haptics from 'expo-haptics';
import type { Item, TrackView } from '../../modules/kinora';

/**
 * The song sheet (src/app/song.tsx): what can be done with one song, from anywhere a song is shown.
 * The caller says where it is, so the sheet adds what only makes sense there (remove from the queue,
 * from this playlist).
 */
export type SongPlace =
  | { kind: 'queue' }
  | { kind: 'playlist'; id: string; name: string }
  | { kind: 'liked' }
  | { kind: 'playing' }
  | { kind: 'other' };

export type SongAsk = { track: TrackView; place: SongPlace };

let pending: SongAsk | null = null;

/** Opens the sheet for a song (a TrackView or a search/home Item). */
export function showSong(song: TrackView | Item, place: SongPlace = { kind: 'other' }) {
  Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
  pending = { track: toTrack(song), place };
  router.push('/song');
}

/** What the sheet was opened for (read once by the sheet). */
export const songAsk = () => pending;

export function toTrack(song: TrackView | Item): TrackView {
  if ('iid' in song) {
    return { id: song.iid, title: song.title, artist: song.subtitle, cover: song.thumb || song.cover || null, duration: song.seconds || null };
  }
  return song;
}

/** Whether an Item is one song (not a mix, playlist or album). */
export const isSong = (item: Item) => item.kind === 'song' || item.kind === 'video';
