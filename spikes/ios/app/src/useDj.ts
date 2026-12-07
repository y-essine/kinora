import { useEffect, useState } from 'react';
import * as Kinora from '../modules/kinora';
import type { Snapshot } from '../modules/kinora';

/** The engine's newest state, updated as it changes. */
export function useDj(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(() => Kinora.snapshot());
  useEffect(() => {
    setSnap(Kinora.snapshot());
    return Kinora.onChange(setSnap);
  }, []);
  return snap;
}

export const playing = (s: Snapshot | null) =>
  !!s && (s.phase === 'playing' || s.phase === 'mixing' || s.phase === 'starting');

export const hasSession = (s: Snapshot | null) => !!s && s.phase !== 'idle' && !!s.current;
