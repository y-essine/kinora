import { useEffect } from 'react';
import { useFrameCallback, useSharedValue, type SharedValue } from 'react-native-reanimated';
import type { Snapshot } from '../../modules/kinora';
import { onPosition, playing } from '../useDj';

/**
 * The playing song's position as a shared value that moves every frame between snapshots
 * (so progress bars and lyrics glide without React renders).
 */
export function usePosition(snap: Snapshot | null): SharedValue<number> {
  const pos = useSharedValue(snap?.position ?? 0);
  const base = useSharedValue(snap?.position ?? 0);
  const at = useSharedValue(0);
  const running = useSharedValue(playing(snap));
  useEffect(() => {
    base.value = snap?.position ?? 0;
    at.value = Date.now();
    running.value = playing(snap) && snap?.phase !== 'starting';
    pos.value = base.value;
  }, [snap?.position, snap?.current?.id, snap?.phase]);
  // The engine's own position, ten times a second while playing (outside React).
  useEffect(
    () =>
      onPosition((p) => {
        base.value = p;
        at.value = Date.now();
        if (!running.value) pos.value = p; // paused: a seek still shows
      }),
    [],
  );
  useFrameCallback(() => {
    if (!running.value) return;
    const t = base.value + (Date.now() - at.value) / 1000;
    // Never more than a second ahead of the engine: a stall shows as a stop, not a run-away.
    pos.value = Math.min(t, base.value + 1);
  });
  return pos;
}
