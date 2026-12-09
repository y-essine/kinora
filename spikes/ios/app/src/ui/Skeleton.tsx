import { useEffect } from 'react';
import type { DimensionValue, StyleProp, ViewStyle } from 'react-native';
import Animated, {
  Easing,
  useAnimatedStyle,
  useSharedValue,
  withRepeat,
  withTiming,
} from 'react-native-reanimated';
import { ink, radius as radii } from './tokens';

/** A grey block that breathes while its content loads (instead of a spinner). */
export function Skeleton({
  width,
  height,
  radius = radii.tile,
  style,
}: {
  width: DimensionValue;
  height: DimensionValue;
  radius?: number;
  style?: StyleProp<ViewStyle>;
}) {
  const o = useSharedValue(0.5);
  useEffect(() => {
    o.value = withRepeat(withTiming(1, { duration: 850, easing: Easing.inOut(Easing.sin) }), -1, true);
  }, []);
  const animated = useAnimatedStyle(() => ({ opacity: o.value }));
  return (
    <Animated.View style={[{ width, height, borderRadius: radius, backgroundColor: ink.raised }, style, animated]} />
  );
}
