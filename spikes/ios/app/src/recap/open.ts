/**
 * Opening the story screens from anywhere, and the once-per-version "What's new".
 *
 *   openRecap()      Kinora Wrapped (route /recap)
 *   openWhatsNew()   this version's features (route /whatsnew)
 *   useWhatsNew()    once, at the root: opens What's new after an update, one time per WHATS_NEW_ID
 */
import { router } from 'expo-router';
import { useEffect } from 'react';
import { Platform } from 'react-native';
import * as Kinora from '../../modules/kinora';

/**
 * Names the set of features What's new presents (src/recap/whatsNewSlides.tsx). Bump it when those
 * slides change: every phone then sees them once more. JS can update without the app's version moving
 * (dev bundles), so this is its own constant rather than the version number.
 */
export const WHATS_NEW_ID = '2026-12-player-sheet';

const SEEN = 'whatsNewSeen';

// Read before anything else runs at the root: a phone with nothing kept at all is a new install, which
// has nothing "new" to be told about. It only has this version marked as seen.
const seenAtStart = Kinora.kept<string>(SEEN);
const newInstall =
  seenAtStart == null && Kinora.kept('history') == null && Kinora.kept('library') == null && Kinora.kept('mixDefaults') == null;

export function openRecap(period?: 'month' | 'all') {
  router.push(period ? { pathname: '/recap', params: { period } } : '/recap');
}

export function openWhatsNew() {
  Kinora.keep(SEEN, WHATS_NEW_ID);
  router.push('/whatsnew');
}

/** True until this version's What's new was opened (for a "New" dot on a Settings row). */
export const whatsNewUnseen = () => Kinora.kept<string>(SEEN) !== WHATS_NEW_ID;

/**
 * Mount once at the root. After an update that brought new slides, opens What's new shortly after the
 * first frame, once. Not on a new install, and not in the web previews (unless `?whatsnew=1`).
 */
export function useWhatsNew() {
  useEffect(() => {
    if (Platform.OS === 'web' && !new URLSearchParams(location.search).has('whatsnew')) return;
    if (seenAtStart === WHATS_NEW_ID) return;
    if (newInstall) {
      Kinora.keep(SEEN, WHATS_NEW_ID);
      return;
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    // After the first frame is up and the navigator has mounted.
    const frame = requestAnimationFrame(() => {
      timer = setTimeout(() => {
        if (Kinora.kept<string>(SEEN) !== WHATS_NEW_ID) openWhatsNew();
      }, 600);
    });
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  }, []);
}
