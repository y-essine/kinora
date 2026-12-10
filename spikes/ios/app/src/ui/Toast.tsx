import { useEffect, useState } from 'react';
import { Pressable, StyleSheet, Text } from 'react-native';
import Animated, { FadeInDown, FadeOutDown } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { ease, ink, motion, radius, space, type } from './tokens';

/** A short confirmation at the bottom ("Added to Liked songs"). `toast(text)` anywhere; <Toasts/> once at the root. */
let show: ((text: string, onPress?: () => void) => void) | null = null;
/** `onPress`: the toast can be tapped (a new message opens its chat). */
export const toast = (text: string, onPress?: () => void) => show?.(text, onPress);

export function Toasts() {
  const insets = useSafeAreaInsets();
  const [text, setText] = useState<{ text: string; n: number; onPress?: () => void } | null>(null);
  useEffect(() => {
    let n = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    show = (t, onPress) => {
      setText({ text: t, n: ++n, onPress });
      clearTimeout(timer);
      timer = setTimeout(() => setText(null), onPress ? 3600 : 2200);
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
      pointerEvents={text.onPress ? 'auto' : 'none'}
      entering={FadeInDown.duration(motion.base).easing(ease)}
      exiting={FadeOutDown.duration(motion.fast).easing(ease)}
      style={[styles.toast, { bottom: insets.bottom + 140 }]}
    >
      <Pressable
        disabled={!text.onPress}
        onPress={() => {
          setText(null);
          text.onPress?.();
        }}
        style={styles.body}
      >
        <Text style={[type.label, { color: ink.bg }]} numberOfLines={1}>
          {text.text}
        </Text>
      </Pressable>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  toast: {
    position: 'absolute',
    alignSelf: 'center',
    maxWidth: '88%',
    height: 40,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
  },
  body: { flex: 1, paddingHorizontal: space.l, justifyContent: 'center' },
});
