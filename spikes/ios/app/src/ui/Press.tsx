import * as Haptics from 'expo-haptics';
import { useEffect, useRef, type ReactNode } from 'react';
import { Pressable, type PressableProps, type StyleProp, type ViewStyle } from 'react-native';
import Animated, { useAnimatedStyle, useSharedValue, withTiming } from 'react-native-reanimated';
import { registerPress, textOf } from '../dev/registry';
import { ease, motion, PRESS_SCALE } from './tokens';

const AnimatedPressable = Animated.createAnimatedComponent(Pressable);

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
  return (
    <AnimatedPressable
      {...rest}
      onPressIn={(e) => {
        s.value = withTiming(scale, { duration: motion.press, easing: ease });
        rest.onPressIn?.(e);
      }}
      onPressOut={(e) => {
        s.value = withTiming(1, { duration: motion.fast, easing: ease });
        rest.onPressOut?.(e);
      }}
      onPress={(e) => {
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
