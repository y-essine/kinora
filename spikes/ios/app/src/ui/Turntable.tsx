import {
  Canvas,
  Circle,
  Group,
  Image,
  LinearGradient,
  RadialGradient,
  RoundedRect,
  Shadow,
  Skia,
  SweepGradient,
  rect,
  rrect,
  useImage,
  vec,
  type SkRRect,
} from '@shopify/react-native-skia';
import { useEffect } from 'react';
import { Easing, useDerivedValue, useFrameCallback, useSharedValue, withTiming, type SharedValue } from 'react-native-reanimated';
import { sheetProgress } from '../state/sheet';
import { squareCover } from './Cover';
import { Press } from './Press';

/**
 * The record player (a port of the desktop's TFTurntable, src/gui/turntable.rs): a platter, a record
 * whose label is the cover, and a tonearm. Playing, the label turns (one calm turn in 5 s) and the arm
 * lies on the record, moving inwards as the track goes on; paused, the record eases to a stop and the
 * arm goes back to its rest. A new track drops in as a new record. Tap: play/pause.
 */

// Geometry, in parts of the deck's side (as on the desktop).
const RECORD_X = 0.45;
const RECORD_Y = 0.54;
const RECORD_R = 0.4;
const PLATTER_R = 0.415;
const LABEL = 0.42;
const PIVOT_X = 0.885;
const PIVOT_Y = 0.17;
// The arm's angles from straight down, in degrees: at rest, on the first groove, on the last.
const ARM_REST = -2;
const ARM_FIRST = 8.5;
const ARM_LAST = 29.7;
/** Degrees per second: a turn every 5 s (a real 33 rpm would blur the artwork). */
const SPIN = 72;
/** Time constants of the record's run-up/stop and of the arm, in seconds. */
const SPIN_TC = 0.15;
const ARM_TC = 0.12;
const DROP_MS = 350;

const LIGHT = [0, 0, 0.16, 0, 0, 0.12, 0, 0].map((a) => `rgba(255,255,255,${a})`);
const LIGHT_AT = [0, 0.06, 0.125, 0.19, 0.56, 0.625, 0.69, 1];

function ring(cx: number, cy: number, r: number, width: number, color: string) {
  return <Circle cx={cx} cy={cy} r={r} style="stroke" strokeWidth={width} color={color} />;
}

export function Turntable({
  size,
  cover,
  trackId,
  playing,
  progress,
  accent,
  onPress,
}: {
  size: number;
  cover: string | null | undefined;
  trackId: string | undefined;
  playing: boolean;
  /** 0..1 through the track (the arm follows it). */
  progress: SharedValue<number>;
  /** The headshell, and the label until the artwork is there. */
  accent: SharedValue<string>;
  onPress?: () => void;
}) {
  const s = size;
  const image = useImage(squareCover(cover) ?? null);
  const fallback = useImage(squareCover(cover, true) ?? null);
  const art = image ?? fallback;

  const target = useSharedValue(playing ? 1 : 0);
  const speed = useSharedValue(playing ? 1 : 0);
  const arm = useSharedValue(playing ? 1 : 0);
  const angle = useSharedValue(0);
  const dropped = useSharedValue(1);

  useEffect(() => {
    target.value = playing ? 1 : 0;
  }, [playing]);
  useEffect(() => {
    dropped.value = 0;
    dropped.value = withTiming(1, { duration: DROP_MS, easing: Easing.out(Easing.cubic) });
  }, [trackId]);

  // Only what moves changes from frame to frame; settled, nothing is written (and nothing redrawn).
  useFrameCallback((f) => {
    'worklet';
    if (sheetProgress.value === 0) return; // the player sheet is closed: nothing to draw
    const dt = Math.min(0.05, (f.timeSincePreviousFrame ?? 16) / 1000);
    const t = target.value;
    if (speed.value !== t) {
      const v = speed.value + (t - speed.value) * (1 - Math.exp(-dt / SPIN_TC));
      speed.value = Math.abs(t - v) < 0.002 ? t : v;
    }
    if (arm.value !== t) {
      const v = arm.value + (t - arm.value) * (1 - Math.exp(-dt / ARM_TC));
      arm.value = Math.abs(t - v) < 0.002 ? t : v;
    }
    if (speed.value > 0) angle.value = (angle.value + SPIN * dt * speed.value) % 360;
  });

  const cx = RECORD_X * s;
  const cy = RECORD_Y * s;
  const r = RECORD_R * s;
  const labelR = r * LABEL;
  const px = PIVOT_X * s;
  const py = PIVOT_Y * s;
  const hair = Math.max(1, s * 0.004);

  const recordT = useDerivedValue(() => {
    const e = 1 - Math.pow(1 - dropped.value, 3);
    const k = 1.08 - 0.08 * e;
    return [{ translateX: cx }, { translateY: cy }, { scale: k }];
  });
  const recordOpacity = useDerivedValue(() => dropped.value);
  const labelT = useDerivedValue(() => [{ rotate: (angle.value * Math.PI) / 180 }]);
  const armDeg = useDerivedValue(() => {
    const on = ARM_FIRST + (ARM_LAST - ARM_FIRST) * Math.min(1, Math.max(0, progress.value));
    return ARM_REST + (on - ARM_REST) * arm.value;
  });
  const armT = useDerivedValue(() => [{ translateX: px }, { translateY: py }, { rotate: (armDeg.value * Math.PI) / 180 }]);
  const shadowT = useDerivedValue(() => [
    { translateX: px + s * 0.012 },
    { translateY: py + s * 0.018 },
    { rotate: (armDeg.value * Math.PI) / 180 },
  ]);

  const R = (x: number, y: number, w: number, h: number) => rect(x * s, y * s, w * s, h * s);
  const RR = (x: number, y: number, w: number, h: number, c: number): SkRRect => rrect(R(x, y, w, h), c * s, c * s);
  const labelClip = Skia.Path.Circle(0, 0, labelR);
  const period = Math.max(s * 0.009, 2.5);

  const armParts = (shadow: boolean) => (
    <>
      <RoundedRect rect={RR(-0.036, -0.13, 0.072, 0.078, 0.012)} color={shadow ? 'rgba(0,0,0,0.3)' : '#3B404B'} />
      <RoundedRect rect={RR(-0.01, -0.06, 0.02, 0.49, 0.01)} color={shadow ? 'rgba(0,0,0,0.3)' : undefined}>
        {shadow ? null : <LinearGradient start={vec(-0.01 * s, 0)} end={vec(0.01 * s, 0)} colors={['#E6E8EE', '#8B909B']} />}
      </RoundedRect>
      <RoundedRect rect={RR(0.028, 0.452, 0.034, 0.011, 0.004)} color={shadow ? 'rgba(0,0,0,0.3)' : '#C4C8D0'} />
      <RoundedRect rect={RR(-0.03, 0.415, 0.06, 0.1, 0.01)} color={shadow ? 'rgba(0,0,0,0.3)' : accent} />
    </>
  );

  return (
    <Press onPress={onPress} scale={0.985} haptic="light" accessibilityLabel={playing ? 'Pause' : 'Play'}>
      <Canvas style={{ width: s, height: s }}>
        {/* The plinth. */}
        <RoundedRect rect={RR(0, 0, 1, 1, 0.06)}>
          <LinearGradient start={vec(0, 0)} end={vec(0, s)} colors={['rgba(42,46,56,0.86)', 'rgba(20,22,28,0.9)']} />
        </RoundedRect>
        <RoundedRect rect={RR(0, 0, 1, 1, 0.06)} style="stroke" strokeWidth={1} color="rgba(255,255,255,0.08)" />

        {/* The platter. */}
        <Circle cx={cx} cy={cy} r={PLATTER_R * s} color="#333843">
          <Shadow dx={0} dy={s * 0.012} blur={s * 0.04} color="rgba(0,0,0,0.55)" />
        </Circle>

        {/* The record: it drops in, a little large and faint at first. */}
        <Group transform={recordT} opacity={recordOpacity}>
          <Circle cx={0} cy={0} r={r} color="#08080A" />
          <Circle cx={0} cy={0} r={r}>
            <RadialGradient c={vec(0, 0)} r={period} colors={['#0A0A0C', '#1D1E24', '#0A0A0C']} mode="repeat" />
          </Circle>
          {[0.62, 0.78, 0.9].map((g) => (
            <Group key={g}>{ring(0, 0, r * g, hair, 'rgba(0,0,0,0.55)')}</Group>
          ))}
          <Circle cx={0} cy={0} r={r * (LABEL + 0.06)} color="#0C0C0F" />
          {/* The light lying across the grooves: it does not turn. */}
          <Circle cx={0} cy={0} r={r}>
            <SweepGradient c={vec(0, 0)} colors={LIGHT} positions={LIGHT_AT} transform={[{ rotate: (28 * Math.PI) / 180 }]} />
          </Circle>
          {ring(0, 0, r, 1, 'rgba(255,255,255,0.06)')}

          {/* The label: the artwork, turning. */}
          <Group clip={labelClip} transform={labelT}>
            <Circle cx={0} cy={0} r={labelR} color={accent} />
            {art ? <Image image={art} x={-labelR} y={-labelR} width={labelR * 2} height={labelR * 2} fit="cover" /> : null}
          </Group>
          {ring(0, 0, labelR, hair, 'rgba(0,0,0,0.45)')}
          <Circle cx={0} cy={0} r={s * 0.022} color="#101013" />
          <Circle cx={0} cy={0} r={s * 0.011} color="#D8DAE0" />
        </Group>

        {/* The tonearm on its pivot. */}
        <Circle cx={px} cy={py} r={s * 0.062} color="#1C1F26" />
        {ring(px, py, s * 0.062, 1, 'rgba(255,255,255,0.10)')}
        <Group transform={shadowT}>{armParts(true)}</Group>
        <Group transform={armT}>{armParts(false)}</Group>
        <Circle cx={px} cy={py} r={s * 0.034} color="#4A505C" />
        <Circle cx={px} cy={py} r={s * 0.014} color="#D8DAE0" />
      </Canvas>
    </Press>
  );
}
