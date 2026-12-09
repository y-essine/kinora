import { Canvas, Circle, Path, RoundedRect, Skia } from '@shopify/react-native-skia';
import { useEffect, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import {
  useAnimatedReaction,
  useDerivedValue,
  useFrameCallback,
  useSharedValue,
  withTiming,
  type SharedValue,
} from 'react-native-reanimated';
import { scheduleOnRN } from 'react-native-worklets';
import { sheetProgress } from '../state/sheet';
import { clock } from '../theme';
import { ease, ink, type } from './tokens';

/**
 * The line of the track (the desktop's TFWavyBar, in Material 3's manner): what has played is a wave,
 * then a thin upright handle, then a flat faint track ending in a stop dot. The wave drifts towards the
 * handle while music plays and flattens when paused. Press or drag anywhere: it seeks when let go.
 */

const H = 28;
const MID = H / 2;
const AMP = 3;
const WAVELENGTH = 28;
/** Pixels per second the wave drifts while playing. */
const DRIFT = 16;
const GAP = 5;
const STROKE = 4;

export function WavyBar({
  pos,
  duration,
  playing,
  accent,
  onSeek,
}: {
  pos: SharedValue<number>;
  duration: number;
  playing: boolean;
  accent: SharedValue<string>;
  onSeek: (seconds: number) => void;
}) {
  const [width, setWidth] = useState(0);
  const amp = useSharedValue(playing ? AMP : 0);
  const phase = useSharedValue(0);
  /** -1, or where the finger is (0..1) while it holds the line. */
  const held = useSharedValue(-1);
  const [shownAt, setShownAt] = useState<number | null>(null);

  useEffect(() => {
    amp.value = withTiming(playing ? AMP : 0, { duration: 150, easing: ease });
  }, [playing]);
  useFrameCallback((f) => {
    'worklet';
    if (sheetProgress.value === 0) return; // the player sheet is closed: nothing to draw
    if (amp.value > 0.01) phase.value = (phase.value + (DRIFT * (f.timeSincePreviousFrame ?? 16)) / 1000) % WAVELENGTH;
  });

  const frac = useDerivedValue(() => {
    if (held.value >= 0) return held.value;
    return duration > 0 ? Math.min(1, Math.max(0, pos.value / duration)) : 0;
  }, [duration]);
  const x = useDerivedValue(() => frac.value * width, [width]);

  const wave = useDerivedValue(() => {
    const p = Skia.PathBuilder.Make();
    const end = Math.max(0, x.value - GAP);
    if (end <= 0) return p.detach();
    const a = amp.value;
    p.moveTo(0, MID + a * Math.sin(((0 - phase.value) / WAVELENGTH) * 2 * Math.PI));
    for (let px = 2; px <= end; px += 2) {
      p.lineTo(px, MID + a * Math.sin(((px - phase.value) / WAVELENGTH) * 2 * Math.PI));
    }
    return p.detach();
  });
  const restX = useDerivedValue(() => Math.min(width, x.value + GAP), [width]);
  const restW = useDerivedValue(() => Math.max(0, width - 4 - restX.value), [width]);
  const handleX = useDerivedValue(() => x.value - (held.value >= 0 ? 1 : 2));
  const handleW = useDerivedValue(() => (held.value >= 0 ? 2 : 4));

  // The clock under the line shows where the finger is while it holds it.
  useAnimatedReaction(
    () => (held.value >= 0 ? Math.round(held.value * duration) : null),
    (now, before) => {
      if (now !== before) scheduleOnRN(setShownAt, now);
    },
    [duration],
  );

  const toFrac = (lx: number) => Math.min(1, Math.max(0, lx / Math.max(1, width)));
  return (
    <View>
      <View
        onLayout={(e) => setWidth(e.nativeEvent.layout.width)}
        style={styles.hit}
        onStartShouldSetResponder={() => duration > 0}
        onMoveShouldSetResponder={() => duration > 0}
        onResponderTerminationRequest={() => false}
        onResponderGrant={(e) => {
          held.value = toFrac(e.nativeEvent.locationX);
        }}
        onResponderMove={(e) => {
          held.value = toFrac(e.nativeEvent.locationX);
        }}
        onResponderRelease={() => {
          const f = held.value;
          held.value = -1;
          if (f >= 0) onSeek(f * duration);
        }}
        onResponderTerminate={() => {
          held.value = -1;
        }}
        accessibilityRole="adjustable"
        accessibilityLabel="Position in the track"
      >
        {width > 0 ? (
          <Canvas style={{ width, height: H }} pointerEvents="none">
            <Path path={wave} style="stroke" strokeWidth={STROKE} strokeCap="round" strokeJoin="round" color={accent} />
            <RoundedRect x={restX} y={MID - 2} width={restW} height={4} r={2} color="rgba(255,255,255,0.22)" />
            <Circle cx={width - 2} cy={MID} r={2.5} color={accent} />
            <RoundedRect x={handleX} y={MID - 10} width={handleW} height={20} r={2} color={accent} />
          </Canvas>
        ) : null}
      </View>
      <View style={styles.times}>
        <Clock pos={pos} at={shownAt} />
        <Text style={[type.caption, styles.time]}>{duration > 0 ? clock(duration) : ''}</Text>
      </View>
    </View>
  );
}

/** Elapsed time, one render per second (or where the finger is). */
function Clock({ pos, at }: { pos: SharedValue<number>; at: number | null }) {
  const [sec, setSec] = useState(0);
  useAnimatedReaction(
    () => Math.floor(pos.value),
    (now, before) => {
      if (now !== before) scheduleOnRN(setSec, now);
    },
  );
  return <Text style={[type.caption, styles.time]}>{clock(at ?? sec)}</Text>;
}

const styles = StyleSheet.create({
  hit: { height: H + 12, justifyContent: 'center' },
  times: { flexDirection: 'row', justifyContent: 'space-between', marginTop: -4 },
  time: { color: ink.dim, fontVariant: ['tabular-nums'] },
});

