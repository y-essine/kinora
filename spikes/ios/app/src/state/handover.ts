import { useEffect, useRef } from 'react';
import { useFrameCallback, useSharedValue, type SharedValue } from 'react-native-reanimated';
import * as Kinora from '../../modules/kinora';
import type { Snapshot, TrackView } from '../../modules/kinora';
import { onPosition, playing } from '../useDj';

/**
 * What the screens show as "playing" during a mix. The engine's `current` stays the old song until
 * the mix is over, which on a 4-bar blend is long after it stopped being what you hear: the screens
 * hand over at the middle of the mix (where the blend swaps the bass), to the incoming song, its
 * cover, colours, lyrics and its own position on its deck.
 */
export const HANDOVER_AT = 0.5;

export const handedOver = (snap: Snapshot | null | undefined): boolean =>
  !!snap && snap.phase === 'mixing' && !!snap.incoming && snap.mix >= HANDOVER_AT;

export function shownTrack(snap: Snapshot | null | undefined): TrackView | null {
  if (!snap) return null;
  return handedOver(snap) ? snap.incoming : snap.current;
}

// The deck view costs the engine a little: on while anyone needs it (the Decks page, a mix on screen).
let holders = 0;
export function holdDecks(): () => void {
  if (holders++ === 0) Kinora.watchDecks(true);
  let released = false;
  return () => {
    if (released) return;
    released = true;
    if (--holders === 0) Kinora.watchDecks(false);
  };
}

/**
 * The shown song's position, moving every frame between snapshots (progress bars and lyrics glide
 * without React renders). After the handover it follows the incoming deck, at its playback rate.
 */
export function useShownPosition(snap: Snapshot | null): SharedValue<number> {
  const over = handedOver(snap);
  const pos = useSharedValue(snap?.position ?? 0);
  const base = useSharedValue(snap?.position ?? 0);
  const at = useSharedValue(0);
  const rate = useSharedValue(1);
  const running = useSharedValue(playing(snap));
  const latest = useRef(snap);
  latest.current = snap;

  useEffect(() => {
    if (over) return; // the incoming deck drives it
    base.value = snap?.position ?? 0;
    at.value = Date.now();
    rate.value = 1;
    running.value = playing(snap) && snap?.phase !== 'starting';
    pos.value = base.value;
  }, [snap?.position, snap?.current?.id, snap?.phase, over]);

  // The engine's own position, ten times a second while playing (outside React).
  useEffect(
    () =>
      onPosition((p, s) => {
        if (handedOver(s)) return;
        base.value = p;
        at.value = Date.now();
        if (!running.value) pos.value = p; // paused: a seek still shows
      }),
    [],
  );

  const mixing = snap?.phase === 'mixing';
  useEffect(() => {
    if (!mixing) return;
    const release = holdDecks();
    const tick = () => {
      if (!handedOver(latest.current)) return;
      const deck = Kinora.decks()?.decks.find((d) => d.role === 'incoming');
      if (!deck) return;
      base.value = deck.position;
      at.value = Date.now();
      rate.value = deck.rate || 1;
      running.value = deck.state === 'playing';
      pos.value = deck.position;
    };
    tick();
    const timer = setInterval(tick, 250);
    return () => {
      clearInterval(timer);
      release();
    };
  }, [mixing]);

  useFrameCallback(() => {
    if (!running.value) return;
    const t = base.value + ((Date.now() - at.value) / 1000) * rate.value;
    // Never more than a second ahead of the engine: a stall shows as a stop, not a run-away.
    pos.value = Math.min(t, base.value + 1);
  });
  return pos;
}

/** The shown song's length. */
export function shownDuration(snap: Snapshot | null | undefined): number {
  if (!snap) return 0;
  if (handedOver(snap)) return snap.incoming?.duration ?? 0;
  return snap.duration ?? snap.current?.duration ?? 0;
}
