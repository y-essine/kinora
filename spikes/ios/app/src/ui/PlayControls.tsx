import * as Haptics from 'expo-haptics';
import { useEffect } from 'react';
import { Pressable, StyleSheet, View } from 'react-native';
import Animated, { useAnimatedStyle, useSharedValue, withTiming, type SharedValue } from 'react-native-reanimated';
import { Icon } from '../Icon';
import { registerPress } from '../dev/registry';
import { ease, ink, motion } from './tokens';

/**
 * Previous, Play/Pause, Next in Material 3's expressive manner (the desktop DJ page's): previous and
 * next are tonal circles; the middle one says what plays by its shape as well as its icon: paused it is
 * round and tonal, playing it is a rounded square filled with the accent. Under a press, all three
 * square up a little.
 */
export function PlayControls({
  playing,
  accent,
  canGoBack,
  onPrevious,
  onToggle,
  onNext,
}: {
  playing: boolean;
  accent: SharedValue<string>;
  canGoBack: boolean;
  onPrevious: () => void;
  onToggle: () => void;
  onNext: () => void;
}) {
  return (
    <View style={styles.row}>
      <Morph size={64} round={32} pressed={18} label="Previous" icon="backward.fill" disabled={!canGoBack} onPress={onPrevious} />
      <PlayButton playing={playing} accent={accent} onPress={onToggle} />
      <Morph size={64} round={32} pressed={18} label="Next" icon="forward.fill" onPress={onNext} />
    </View>
  );
}

function useDevPress(label: string, onPress: () => void) {
  useEffect(() => registerPress({ label: () => label, press: onPress }), [label, onPress]);
}

function Morph({
  size,
  round,
  pressed,
  label,
  icon,
  disabled,
  onPress,
}: {
  size: number;
  round: number;
  pressed: number;
  label: string;
  icon: 'backward.fill' | 'forward.fill';
  disabled?: boolean;
  onPress: () => void;
}) {
  const r = useSharedValue(round);
  const style = useAnimatedStyle(() => ({ borderRadius: r.value }));
  useDevPress(label, onPress);
  return (
    <Pressable
      // Morph only once it is clearly a press, not the start of a scroll.
      unstable_pressDelay={100}
      disabled={disabled}
      accessibilityLabel={label}
      onPressIn={() => (r.value = withTiming(pressed, { duration: motion.press, easing: ease }))}
      onPressOut={() => (r.value = withTiming(round, { duration: motion.base, easing: ease }))}
      onPress={() => {
        Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
        onPress();
      }}
    >
      <Animated.View style={[styles.tonal, { width: size, height: size, opacity: disabled ? 0.4 : 1 }, style]}>
        <Icon name={icon} size={24} />
      </Animated.View>
    </Pressable>
  );
}

function PlayButton({ playing, accent, onPress }: { playing: boolean; accent: SharedValue<string>; onPress: () => void }) {
  const on = useSharedValue(playing ? 1 : 0);
  const down = useSharedValue(0);
  useEffect(() => {
    on.value = withTiming(playing ? 1 : 0, { duration: motion.base, easing: ease });
  }, [playing]);
  useDevPress(playing ? 'Pause' : 'Play', onPress);
  // Paused: round (42); playing: a rounded square (26); pressed: squarer still (18).
  const shape = useAnimatedStyle(() => ({ borderRadius: down.value > 0 ? 18 : 42 - 16 * on.value }));
  const fill = useAnimatedStyle(() => ({ backgroundColor: accent.value, opacity: 0.28 + 0.72 * on.value }));
  return (
    <Pressable
      unstable_pressDelay={100}
      accessibilityLabel={playing ? 'Pause' : 'Play'}
      onPressIn={() => (down.value = 1)}
      onPressOut={() => (down.value = 0)}
      onPress={() => {
        Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
        onPress();
      }}
    >
      <Animated.View style={[styles.play, shape]}>
        <Animated.View style={[styles.fill, fill]} />
        <Icon name={playing ? 'pause.fill' : 'play.fill'} size={32} tint={playing ? '#0B0B0D' : ink.text} />
      </Animated.View>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  row: { flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 20 },
  tonal: { backgroundColor: 'rgba(255,255,255,0.12)', alignItems: 'center', justifyContent: 'center' },
  fill: { position: 'absolute', top: 0, left: 0, right: 0, bottom: 0 },
  play: { width: 96, height: 84, overflow: 'hidden', alignItems: 'center', justifyContent: 'center' },
});
