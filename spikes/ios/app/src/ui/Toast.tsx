import { useEffect, useState } from 'react';
import { StyleSheet, Text } from 'react-native';
import Animated, { FadeInDown, FadeOutDown } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { ease, ink, motion, radius, space, type } from './tokens';

/** A short confirmation at the bottom ("Added to Liked songs"). `toast(text)` anywhere; <Toasts/> once at the root. */
let show: ((text: string) => void) | null = null;
export const toast = (text: string) => show?.(text);

export function Toasts() {
  const insets = useSafeAreaInsets();
  const [text, setText] = useState<{ text: string; n: number } | null>(null);
  useEffect(() => {
    let n = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    show = (t) => {
      setText({ text: t, n: ++n });
      clearTimeout(timer);
      timer = setTimeout(() => setText(null), 2200);
    };
    return () => {
      show = null;
      clearTimeout(timer);
    };
  }, []);
  if (!text) return null;
  return (
    <Animated.View
      key={text.n}
      pointerEvents="none"
      entering={FadeInDown.duration(motion.base).easing(ease)}
      exiting={FadeOutDown.duration(motion.fast).easing(ease)}
      style={[styles.toast, { bottom: insets.bottom + 140 }]}
    >
      <Text style={[type.label, { color: ink.bg }]}>{text.text}</Text>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  toast: {
    position: 'absolute',
    alignSelf: 'center',
    paddingHorizontal: space.l,
    height: 40,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    justifyContent: 'center',
  },
});
