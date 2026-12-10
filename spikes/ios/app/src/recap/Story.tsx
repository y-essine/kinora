import * as Haptics from 'expo-haptics';
import { router } from 'expo-router';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Pressable, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import Animated, {
  cancelAnimation,
  Easing,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
  ReduceMotion,
  type SharedValue,
} from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { scheduleOnRN } from 'react-native-worklets';
import { Icon } from '../Icon';
import { Mark } from '../ui/Mark';
import { Press } from '../ui/Press';
import { ShaderView } from '../ui/shader/ShaderView';
import type { Palette } from '../ui/shader/shaders';
import { ease, font, motion, radius, space } from '../ui/tokens';

/** How long a slide stays (ms), unless it says otherwise. */
export const SLIDE_MS = 6500;

export type StoryControls = { close: () => void; replay: () => void; next: () => void };

export type StorySlide = {
  key: string;
  shader: string;
  palette: Palette;
  speed?: number;
  /** Render resolution of the background (see ShaderView); soft ones take 0.34. */
  res?: number;
  ms?: number;
  render: (controls: StoryControls) => ReactNode;
};

/** Leaves a story: back to where it was opened from, or Home when it was opened by its own link. */
export function closeStory() {
  if (router.canGoBack()) router.back();
  else router.replace('/');
}

/**
 * Story slides (ported from Orbit's Recap): a live shader behind each slide, progress bars on top,
 * tap the right side for the next slide and the left for the one before, hold to pause. The last slide
 * stays until it is closed. `hold` stops the clock (previews).
 */
export function Story({
  slides,
  brand,
  start = 0,
  hold = false,
  onClose = closeStory,
}: {
  slides: StorySlide[];
  brand: string;
  start?: number;
  hold?: boolean;
  onClose?: () => void;
}) {
  const insets = useSafeAreaInsets();
  const { width } = useWindowDimensions();
  const last = slides.length - 1;
  const [index, setIndex] = useState(() => Math.max(0, Math.min(last, start)));
  const [under, setUnder] = useState<StorySlide | null>(null);
  const progress = useSharedValue(0);
  const slide = slides[Math.min(index, last)];

  const show = (next: number) => {
    if (next > last) return onClose();
    const to = Math.max(0, next);
    if (to === index) return run(0);
    Haptics.selectionAsync();
    setUnder(slide);
    setIndex(to);
  };
  const advance = () => {
    if (index >= last) return;
    setUnder(slide);
    setIndex(index + 1);
  };
  const run = (from: number) => {
    cancelAnimation(progress);
    progress.value = from;
    if (hold) return;
    // A clock, not decoration: with Reduce Motion on, Reanimated would finish it at once and the story
    // would run straight to its last slide (it did, on an iPhone with Reduce Motion).
    progress.value = withTiming(1, { duration: (1 - from) * (slide.ms ?? SLIDE_MS), easing: Easing.linear, reduceMotion: ReduceMotion.Never }, (done) => {
      if (done) scheduleOnRN(advance);
    });
  };
  const controls: StoryControls = { close: onClose, replay: () => show(0), next: () => show(index + 1) };

  useEffect(() => {
    run(0);
    return () => cancelAnimation(progress);
  }, [index, slides]);

  // The slide before stays under the new one while that fades in.
  useEffect(() => {
    if (!under) return;
    const t = setTimeout(() => setUnder(null), motion.slow + 80);
    return () => clearTimeout(t);
  }, [under]);

  return (
    <View style={[styles.root, { backgroundColor: slide.palette[0] }]}>
      {under && under.key !== slide.key ? <Backdrop key={under.key} slide={under} still /> : null}
      <Backdrop key={slide.key} slide={slide} />

      <Pressable
        style={StyleSheet.absoluteFill}
        delayLongPress={220}
        onPressIn={() => cancelAnimation(progress)}
        onPressOut={() => run(progress.value)}
        // A long press is a pause, not a tap: with a handler here, letting go does not also press.
        onLongPress={() => {}}
        onPress={(e) => show(e.nativeEvent.pageX < width * 0.3 ? index - 1 : index + 1)}
        accessibilityLabel="Next"
      >
        <View key={slide.key} style={[StyleSheet.absoluteFill, { paddingTop: insets.top + 78, paddingBottom: insets.bottom + space.xxl }]}>
          {slide.render(controls)}
        </View>
      </Pressable>

      <View style={[styles.top, { top: insets.top + space.s }]} pointerEvents="box-none">
        <View style={styles.segments} pointerEvents="none">
          {slides.map((s, i) => (
            <Segment key={s.key} state={i < index ? 'done' : i === index ? 'active' : 'todo'} progress={progress} />
          ))}
        </View>
        <View style={styles.topRow} pointerEvents="box-none">
          <View style={styles.brand} pointerEvents="none">
            <Mark size={22} left="rgba(255,255,255,0.45)" right="rgba(255,255,255,0.75)" lens="#FFFFFF" />
            <Text style={styles.brandText}>{brand}</Text>
          </View>
          <Press onPress={onClose} hitSlop={14} haptic="light" style={styles.close} accessibilityLabel="Close">
            <Icon name="xmark" size={13} tint="#FFFFFF" weight="bold" />
          </Press>
        </View>
      </View>
    </View>
  );
}

/** A slide's shader, faded in over the one before. */
function Backdrop({ slide, still }: { slide: StorySlide; still?: boolean }) {
  const shown = useSharedValue(still ? 1 : 0);
  useEffect(() => {
    shown.value = withTiming(1, { duration: motion.slow, easing: ease });
  }, []);
  const style = useAnimatedStyle(() => ({ opacity: shown.value }));
  return (
    <Animated.View style={[StyleSheet.absoluteFill, style]} pointerEvents="none">
      <ShaderView source={slide.shader} palette={slide.palette} speed={slide.speed} res={slide.res ?? 0.5} style={StyleSheet.absoluteFill} />
    </Animated.View>
  );
}

function Segment({ state, progress }: { state: 'done' | 'active' | 'todo'; progress: SharedValue<number> }) {
  const fill = useAnimatedStyle(() => ({ width: `${(state === 'done' ? 1 : state === 'active' ? progress.value : 0) * 100}%` }));
  return (
    <View style={styles.segment}>
      <Animated.View style={[styles.segmentFill, fill]} />
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  top: { position: 'absolute', left: space.m, right: space.m, gap: space.m },
  segments: { flexDirection: 'row', gap: space.xs },
  segment: { flex: 1, height: 3, borderRadius: 2, backgroundColor: 'rgba(255,255,255,0.3)', overflow: 'hidden' },
  segmentFill: { height: 3, backgroundColor: '#FFFFFF' },
  topRow: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: space.xs },
  brand: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: space.s,
    height: 30,
    paddingHorizontal: space.m,
    borderRadius: radius.pill,
    backgroundColor: 'rgba(0,0,0,0.35)',
  },
  brandText: { color: '#FFFFFF', fontFamily: font.heavy, fontSize: 14, letterSpacing: -0.2 },
  close: { width: 30, height: 30, borderRadius: radius.pill, backgroundColor: 'rgba(0,0,0,0.35)', alignItems: 'center', justifyContent: 'center' },
});
