import * as Haptics from 'expo-haptics';
import { useEffect, useState, type ReactNode } from 'react';
import { StyleSheet, Text, View, type StyleProp, type TextStyle, type ViewStyle } from 'react-native';
import Animated, { useAnimatedStyle, useSharedValue, withDelay, withTiming } from 'react-native-reanimated';
import { ease, font, motion, radius, space } from '../ui/tokens';

/**
 * The story screens' own pieces. Their type is far larger than the app's scale (ui/tokens `type`) on
 * purpose: a slide is a poster, read in a second.
 */

/** Comes in once, a little from below: ease-out, no overshoot. `i` staggers siblings. */
export function Rise({ i = 0, children, style }: { i?: number; children: ReactNode; style?: StyleProp<ViewStyle> }) {
  const shown = useSharedValue(0);
  useEffect(() => {
    shown.value = withDelay(100 + i * 80, withTiming(1, { duration: motion.slow, easing: ease }));
  }, []);
  const animated = useAnimatedStyle(() => ({ opacity: shown.value, transform: [{ translateY: (1 - shown.value) * 14 }] }));
  return <Animated.View style={[style, animated]}>{children}</Animated.View>;
}

/** Bold "sticker" text: a line on its own solid block, so it reads on any shader. */
export function Sticker({
  children,
  bg,
  color,
  size = 26,
  i = 0,
  lines = 1,
  style,
}: {
  children: ReactNode;
  bg: string;
  color: string;
  size?: number;
  i?: number;
  lines?: number;
  style?: StyleProp<ViewStyle>;
}) {
  return (
    <Rise i={i} style={[styles.sticker, { backgroundColor: bg }, style]}>
      <Text numberOfLines={lines} style={[styles.stickerText, { color, fontSize: size, lineHeight: Math.round(size * 1.08) }]}>
        {children}
      </Text>
    </Rise>
  );
}

/** A size for `text` that keeps it on about `lines` lines of a slide: long names get smaller type. */
export function fit(text: string, base: number, perLine = 9, lines = 2): number {
  const room = perLine * lines;
  return text.length <= room ? base : Math.max(Math.round(base * 0.45), Math.round((base * room) / text.length));
}

/** Counts up to `to`, slowing into it, then one tick of haptics. */
export function CountUp({ to, ms = 1100, format = String }: { to: number; ms?: number; format?: (n: number) => string }) {
  const [n, setN] = useState(0);
  useEffect(() => {
    let raf = 0;
    const start = Date.now() + 250;
    const tick = () => {
      const t = Math.min(1, Math.max(0, (Date.now() - start) / ms));
      setN(Math.round(to * (1 - Math.pow(1 - t, 4))));
      if (t < 1) raf = requestAnimationFrame(tick);
      else Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [to, ms]);
  return <>{format(n)}</>;
}

/** Small text under the stickers, on a dark veil so it reads on bright shaders too. */
export function Note({ children, i = 0, style }: { children: ReactNode; i?: number; style?: StyleProp<ViewStyle> }) {
  return (
    <Rise i={i} style={[styles.note, style]}>
      <Text style={styles.noteText}>{children}</Text>
    </Rise>
  );
}

export const story = StyleSheet.create({
  content: { flex: 1, paddingHorizontal: space.xl, gap: space.xs },
  giant: { color: '#FFFFFF', fontFamily: font.heavy, fontSize: 104, lineHeight: 104, letterSpacing: -5 } as TextStyle,
  hint: { color: 'rgba(255,255,255,0.78)', fontFamily: font.semibold, fontSize: 14 } as TextStyle,
  bottom: { marginTop: 'auto', gap: space.m },
  /** A dark glass panel for lists and cards. */
  panel: {
    borderRadius: radius.sheet,
    backgroundColor: 'rgba(8,8,11,0.72)',
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: 'rgba(255,255,255,0.16)',
    padding: space.l,
  },
});

const styles = StyleSheet.create({
  sticker: { alignSelf: 'flex-start', paddingHorizontal: 10, paddingVertical: 5, maxWidth: '100%' },
  stickerText: { fontFamily: font.heavy, letterSpacing: -0.8, fontVariant: ['tabular-nums'] },
  note: { alignSelf: 'flex-start', backgroundColor: 'rgba(0,0,0,0.42)', borderRadius: radius.card, paddingHorizontal: space.m, paddingVertical: space.s, maxWidth: '100%' },
  noteText: { color: 'rgba(255,255,255,0.92)', fontFamily: font.semibold, fontSize: 15, lineHeight: 21 },
});
