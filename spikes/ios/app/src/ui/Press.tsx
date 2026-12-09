import * as Haptics from 'expo-haptics';
import { useEffect, useRef, type ReactNode } from 'react';
import { Pressable, type PressableProps, type StyleProp, type ViewStyle } from 'react-native';
import Animated, { useAnimatedStyle, useSharedValue, withSequence, withTiming } from 'react-native-reanimated';
import { registerPress, textOf } from '../dev/registry';
import { ease, motion, PRESS_SCALE } from './tokens';

const AnimatedPressable = Animated.createAnimatedComponent(Pressable);

/** How long a touch rests before the button shrinks (ms). */
const PRESS_DELAY = 110;

/** A Pressable that shrinks a little while held (no bounce) and can tick on press. */
export function Press({
  children,
  style,
  scale = PRESS_SCALE,
  haptic,
  onPress,
  ...rest
}: Omit<PressableProps, 'style' | 'children'> & {
  children: ReactNode;
  style?: StyleProp<ViewStyle>;
  scale?: number;
  haptic?: 'select' | 'light' | 'medium';
}) {
  const s = useSharedValue(1);
  // The dev bridge presses by text (`kdev press TEXT`): keep the latest label and handler reachable.
  const latest = useRef({ children, onPress, label: rest.accessibilityLabel, disabled: rest.disabled });
  latest.current = { children, onPress, label: rest.accessibilityLabel, disabled: rest.disabled };
  useEffect(
    () =>
      registerPress({
        label: () => latest.current.label ?? textOf(latest.current.children),
        press: () => {
          if (!latest.current.disabled) latest.current.onPress?.({} as never);
        },
      }),
    [],
  );
  const animated = useAnimatedStyle(() => ({ transform: [{ scale: s.value }] }));
  // Shrink only once the touch is clearly a press: a finger that starts a scroll is let go (onPressOut)
  // before this fires, so scrolling never makes buttons twitch. iOS waits about as long.
  const hold = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const shrunk = useRef(false);
  useEffect(() => () => clearTimeout(hold.current), []);
  return (
    <AnimatedPressable
      {...rest}
      onPressIn={(e) => {
        clearTimeout(hold.current);
        shrunk.current = false;
        hold.current = setTimeout(() => {
          shrunk.current = true;
          s.value = withTiming(scale, { duration: motion.press, easing: ease });
        }, PRESS_DELAY);
        rest.onPressIn?.(e);
      }}
      onPressOut={(e) => {
        clearTimeout(hold.current);
        if (shrunk.current) s.value = withTiming(1, { duration: motion.fast, easing: ease });
        rest.onPressOut?.(e);
      }}
      onPress={(e) => {
        // A quick tap ends before the shrink: a short dip shows it registered.
        if (!shrunk.current && scale !== 1)
          s.value = withSequence(withTiming(scale, { duration: 70, easing: ease }), withTiming(1, { duration: motion.fast, easing: ease }));
        if (haptic === 'select') Haptics.selectionAsync();
        else if (haptic === 'light') Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
        else if (haptic === 'medium') Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
        onPress?.(e);
      }}
      style={[style, animated]}
    >
      {children}
    </AnimatedPressable>
  );
}
