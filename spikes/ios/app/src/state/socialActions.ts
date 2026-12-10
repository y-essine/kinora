import { router } from 'expo-router';
import * as Haptics from 'expo-haptics';
import type { TrackView } from '../../modules/kinora';

/**
 * The social sheets, opened from anywhere (like the song sheet, state/songActions.ts): the friend picker
 * (send a song, or start a conversation) and the song picker of a chat's composer.
 */

let sending: TrackView | null = null;

/** The friend picker for a song: each friend tapped gets it as a message. */
export function sendSong(track: TrackView, replace = false) {
  sending = track;
  if (replace) router.replace('/send');
  else router.push('/send');
}

/** The friend picker without a song: the friend tapped opens their conversation. */
export function newMessage() {
  Haptics.selectionAsync();
  sending = null;
  router.push('/send');
}

/** What the friend picker was opened with (null: a new message). */
export const sendAsk = () => sending;

let picked: ((track: TrackView) => void) | null = null;

/** The song picker: playing now, played lately, liked, or a search. `onPick` gets the song chosen. */
export function pickSong(onPick: (track: TrackView) => void) {
  Haptics.selectionAsync();
  picked = onPick;
  router.push('/pick-song');
}

export const pickAsk = () => picked;
