import { createContext, useContext, type ReactNode } from 'react';
import type { Snapshot } from '../../modules/kinora';
import { useHistoryRecorder } from '../data/history';
import { useDj } from '../useDj';

const Dj = createContext<Snapshot | null>(null);

/** One subscription to the engine for the whole app. */
export function DjProvider({ children }: { children: ReactNode }) {
  const snap = useDj();
  useHistoryRecorder(snap);
  return <Dj.Provider value={snap}>{children}</Dj.Provider>;
}

export const useSnap = () => useContext(Dj);
