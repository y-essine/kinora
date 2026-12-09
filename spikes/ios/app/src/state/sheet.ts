import { createContext, useContext, useEffect, useState } from 'react';
import { makeMutable, withTiming, type SharedValue } from 'react-native-reanimated';
import type { PanGesture } from 'react-native-gesture-handler';
import { ease } from '../ui/tokens';

/**
 * The player sheet: one shared amount, 0 (closed, below the screen) to 1 (open), that the mini
 * player's drag, the sheet's own drag and the open/close calls all move. Fingers drive it directly;
 * releases and taps finish it with a short ease-out (no springs).
 */
export const sheetProgress = makeMutable(0);

export const OPEN_MS = 320;
export const CLOSE_MS = 260;

export type PlayerPage = 'player' | 'lyrics' | 'decks';

type Ask = { page: PlayerPage; n: number };
let ask: Ask = { page: 'player', n: 0 };
const listeners = new Set<(a: Ask) => void>();

/** Opens the player (on a page). */
export function openPlayer(page: PlayerPage = 'player') {
  ask = { page, n: ask.n + 1 };
  listeners.forEach((l) => l(ask));
  sheetProgress.value = withTiming(1, { duration: OPEN_MS, easing: ease });
}

export function closePlayer() {
  sheetProgress.value = withTiming(0, { duration: CLOSE_MS, easing: ease });
}

/** The page asked for last (and a counter, so asking for the same page again still moves to it). */
export function usePageAsk(): Ask {
  const [a, setA] = useState(ask);
  useEffect(() => {
    listeners.add(setA);
    return () => {
      listeners.delete(setA);
    };
  }, []);
  return a;
}

/**
 * What the sheet's drag needs from the player inside it: its pan (inner scroll views run with it),
 * how far each page is scrolled (it closes only from a page scrolled to the top), the pager's offset,
 * and a lock while a queue row is being moved.
 */
export type SheetLink = {
  pan: PanGesture | null;
  scrollY: [SharedValue<number>, SharedValue<number>, SharedValue<number>];
  pagerX: SharedValue<number>;
  locked: SharedValue<number>;
};

export const SheetContext = createContext<SheetLink | null>(null);
export const useSheetLink = () => useContext(SheetContext);
