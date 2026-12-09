import { useMemo, useState } from 'react';
import { StyleSheet, useWindowDimensions, View } from 'react-native';
import { GestureDetector, usePanGesture } from 'react-native-gesture-handler';
import Animated, {
  Extrapolation,
  interpolate,
  useAnimatedReaction,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
} from 'react-native-reanimated';
import { scheduleOnRN } from 'react-native-worklets';
import { PlayerScreen } from '../screens/PlayerScreen';
import { useSnap } from '../state/dj';
import { CLOSE_MS, OPEN_MS, SheetContext, sheetProgress, usePageAsk, type SheetLink } from '../state/sheet';
import { ease, ink } from './tokens';

/** How far down from the sheet's top a touch counts as the header (closes from any page). */
const HEADER = 110;

/**
 * The full player as a sheet over the app, moved by `sheetProgress`: dragged up from the mini
 * player, dragged down from anywhere on a page scrolled to the top (the record included), or opened
 * and closed by a tap. It stays mounted once something played, so opening never waits for it.
 */
export function PlayerSheet() {
  const snap = useSnap();
  const { height } = useWindowDimensions();
  const ask = usePageAsk();
  const [shown, setShown] = useState(false);
  useAnimatedReaction(
    () => sheetProgress.value > 0.001,
    (on, was) => {
      if (on !== was) scheduleOnRN(setShown, on);
    },
  );

  const scroll0 = useSharedValue(0);
  const scroll1 = useSharedValue(1); // lyrics: closes from the header only (they scroll themselves)
  const scroll2 = useSharedValue(0);
  const pagerX = useSharedValue(0);
  const locked = useSharedValue(0);
  const width = useWindowDimensions().width;

  // The drag's state: whether it moves the sheet, and from which finger offset.
  const tracking = useSharedValue(0);
  const from = useSharedValue(0);
  const startY = useSharedValue(0);

  const pan = usePanGesture({
    activeOffsetY: [-1000, 10],
    failOffsetX: [-14, 14],
    onBegin: (e) => {
      'worklet';
      startY.value = e.y;
      tracking.value = 0;
    },
    onUpdate: (e) => {
      'worklet';
      if (locked.value) return;
      if (!tracking.value) {
        const page = Math.round(pagerX.value / Math.max(width, 1));
        const y = page === 0 ? scroll0.value : page === 1 ? scroll1.value : scroll2.value;
        const atTop = startY.value < HEADER || y <= 0.5;
        if (!atTop || e.translationY <= 0) return;
        tracking.value = 1;
        from.value = e.translationY;
      }
      const down = Math.max(0, e.translationY - from.value);
      sheetProgress.value = 1 - down / height;
    },
    onDeactivate: (e) => {
      'worklet';
      if (!tracking.value) return;
      tracking.value = 0;
      const close = e.velocityY > 700 || sheetProgress.value < 0.8;
      sheetProgress.value = withTiming(close ? 0 : 1, { duration: close ? CLOSE_MS : OPEN_MS, easing: ease });
    },
  });

  const link = useMemo<SheetLink>(
    () => ({ pan, scrollY: [scroll0, scroll1, scroll2], pagerX, locked }),
    [pan],
  );

  const sheet = useAnimatedStyle(() => ({
    transform: [{ translateY: (1 - sheetProgress.value) * height }],
    borderTopLeftRadius: interpolate(sheetProgress.value, [0.9, 1], [24, 0], Extrapolation.CLAMP),
    borderTopRightRadius: interpolate(sheetProgress.value, [0.9, 1], [24, 0], Extrapolation.CLAMP),
  }));
  const dim = useAnimatedStyle(() => ({ opacity: sheetProgress.value * 0.6 }));

  // Nothing played yet: nothing to show (and no drag to start).
  if (!snap?.current) return null;

  return (
    <View pointerEvents={shown ? 'auto' : 'none'} style={StyleSheet.absoluteFill}>
      <Animated.View pointerEvents="none" style={[StyleSheet.absoluteFill, styles.dim, dim]} />
      <GestureDetector gesture={pan}>
        <Animated.View style={[StyleSheet.absoluteFill, styles.sheet, sheet]}>
          <SheetContext.Provider value={link}>
            <PlayerScreen initial={ask.page} ask={ask.n} />
          </SheetContext.Provider>
        </Animated.View>
      </GestureDetector>
    </View>
  );
}

const styles = StyleSheet.create({
  dim: { backgroundColor: '#000' },
  sheet: { overflow: 'hidden', backgroundColor: ink.bg },
});
