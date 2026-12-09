import { useEffect, useState } from 'react';
import * as Kinora from '../modules/kinora';
import type { Snapshot } from '../modules/kinora';

/**
 * The engine's newest state, for React. The engine reports ten times a second while playing, mostly
 * because the position moved, which the screens animate themselves (usePosition): React gets a new
 * snapshot only when something else changed (the mix's progress counts in 2 % steps); every report's
 * position goes to `onPosition` listeners, outside React.
 */
export function useDj(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(() => Kinora.snapshot());
  useEffect(() => {
    let last = '';
    const take = (s: Snapshot | null) => {
      if (!s) return;
      positionListeners.forEach((l) => l(s.position, s));
      const key = keyOf(s);
      if (key === last) return;
      last = key;
      setSnap(s);
    };
    take(Kinora.snapshot());
    return Kinora.onChange(take);
  }, []);
  return snap;
}

function keyOf(s: Snapshot): string {
  return JSON.stringify({ ...s, position: 0, mix: Math.round(s.mix * 50) });
}

const positionListeners = new Set<(position: number, snap: Snapshot) => void>();

/** Every engine report's position (ten times a second while playing), outside React. */
export function onPosition(cb: (position: number, snap: Snapshot) => void): () => void {
  positionListeners.add(cb);
  return () => {
    positionListeners.delete(cb);
  };
}

export const playing = (s: Snapshot | null) =>
  !!s && (s.phase === 'playing' || s.phase === 'mixing' || s.phase === 'starting');

export const hasSession = (s: Snapshot | null) => !!s && s.phase !== 'idle' && !!s.current;
