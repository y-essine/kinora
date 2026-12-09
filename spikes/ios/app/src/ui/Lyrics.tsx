import { memo, useEffect, useRef, useState } from 'react';
import { ScrollView, StyleSheet, Text, View, type LayoutChangeEvent, type ScrollViewInstance } from 'react-native';
import Animated, { useAnimatedReaction, useAnimatedStyle, useSharedValue, withTiming, type SharedValue } from 'react-native-reanimated';
import { scheduleOnRN } from 'react-native-worklets';
import * as Kinora from '../../modules/kinora';
import { lineAt } from '../data/lyrics';
import { Press } from './Press';
import { ease, space, type } from './tokens';

/** Light a line a touch early: the eye needs a moment, and the scroll takes one. */
const LEAD = 0.25;
/** After a drag, the lyrics stay where the finger left them this long. */
const HOLD_MS = 3500;

export type Line = [number, string];

/** The index of the line playing, updated only when it changes (one render per line). */
export function useLineIndex(lines: Line[], pos: SharedValue<number>): number {
  const [index, setIndex] = useState(-1);
  useAnimatedReaction(
    () => lineAt(lines, pos.value + LEAD),
    (now, before) => {
      if (now !== before) scheduleOnRN(setIndex, now);
    },
    [lines],
  );
  return index;
}

const isGap = (text: string) => text.trim() === '' || /^[♪♫\s.…]+$/.test(text);

/** Full-screen synced lyrics: the line playing bright, those done half, those to come dark. Tap a line to go there. */
export const LyricsLines = memo(function LyricsLines({
  lines,
  pos,
  colors,
  topInset = 0,
  bottomInset = 0,
}: {
  lines: Line[];
  pos: SharedValue<number>;
  colors: { past: string; now: string; next: string };
  topInset?: number;
  bottomInset?: number;
}) {
  const index = useLineIndex(lines, pos);
  const scroll = useRef<ScrollViewInstance>(null);
  const tops = useRef<number[]>([]);
  const [height, setHeight] = useState(0);
  const heldUntil = useRef(0);

  useEffect(() => {
    if (index < 0 || Date.now() < heldUntil.current) return;
    const y = tops.current[index];
    if (y == null) return;
    // The playing line sits a third of the way down.
    scroll.current?.scrollTo({ y: Math.max(0, y - height * 0.3), animated: true });
  }, [index, height]);

  return (
    <ScrollView
      ref={scroll}
      onLayout={(e) => setHeight(e.nativeEvent.layout.height)}
      onScrollBeginDrag={() => (heldUntil.current = Date.now() + 60_000)}
      onScrollEndDrag={() => (heldUntil.current = Date.now() + HOLD_MS)}
      showsVerticalScrollIndicator={false}
      contentContainerStyle={{ paddingTop: topInset + space.xl, paddingBottom: bottomInset + height * 0.5, paddingHorizontal: space.xxl }}
    >
      {lines.map(([t, text], i) => {
        const tone = i === index ? colors.now : i < index ? colors.past : colors.next;
        return (
          <Press
            key={i}
            scale={0.99}
            onPress={() => Kinora.send({ cmd: 'seek', seconds: Math.max(0, t - 0.05) })}
            onLayout={(e: LayoutChangeEvent) => (tops.current[i] = e.nativeEvent.layout.y)}
            style={styles.line}
          >
            <Text style={[type.lyric, { color: tone }, isGap(text) && styles.gap]}>{isGap(text) ? '• • •' : text}</Text>
          </Press>
        );
      })}
    </ScrollView>
  );
});

/**
 * A window on the lyrics for a card under the player: every line is laid out once, and the column
 * glides (no jumps) so the line playing sits second from the top.
 */
export const LyricsPeek = memo(function LyricsPeek({
  lines,
  pos,
  colors,
  height = 168,
}: {
  lines: Line[];
  pos: SharedValue<number>;
  colors: { past: string; now: string; next: string };
  height?: number;
}) {
  const index = useLineIndex(lines, pos);
  const tops = useRef<number[]>([]);
  const y = useSharedValue(0);
  useEffect(() => {
    const at = tops.current[Math.max(0, index - 1)] ?? 0;
    y.value = withTiming(-at, { duration: 420, easing: ease });
  }, [index]);
  const column = useAnimatedStyle(() => ({ transform: [{ translateY: y.value }] }));
  return (
    <View style={{ height, overflow: 'hidden' }}>
      <Animated.View style={[{ gap: 10 }, column]}>
        {lines.map(([, text], i) => {
          const tone = i === index ? colors.now : i < index ? colors.past : colors.next;
          return (
            <Text
              key={i}
              onLayout={(e) => (tops.current[i] = e.nativeEvent.layout.y)}
              style={[type.heading, { color: tone, lineHeight: 27 }]}
            >
              {isGap(text) ? '• • •' : text}
            </Text>
          );
        })}
      </Animated.View>
    </View>
  );
});

/** For loading and "no lyrics" states. */
export function LyricsNote({ title, sub, color }: { title: string; sub?: string; color: string }) {
  return (
    <View style={{ gap: 4 }}>
      <Text style={[type.heading, { color }]}>{title}</Text>
      {sub ? <Text style={[type.bodyMedium, { color, opacity: 0.75 }]}>{sub}</Text> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  line: { paddingVertical: 9 },
  gap: { letterSpacing: 4 },
});

