import * as Haptics from 'expo-haptics';
import { StyleSheet, Switch, Text, View, type StyleProp, type ViewStyle } from 'react-native';
import Animated, { useAnimatedStyle, withTiming } from 'react-native-reanimated';
import * as Kinora from '../../modules/kinora';
import type { Energy, Snapshot, Transition } from '../../modules/kinora';
import { Press } from './Press';
import { ease, ink, motion, radius, space, type } from './tokens';

type Option<T> = { value: T; label: string; recommended?: boolean };

const LENGTHS: Option<number>[] = [
  { value: 0, label: 'Cut' },
  { value: 4, label: '4 bars', recommended: true },
  { value: 8, label: '8 bars' },
  { value: 16, label: '16 bars' },
];
const STYLES: Option<Transition>[] = [
  { value: 'auto', label: 'Auto' },
  { value: 'blend', label: 'Blend', recommended: true },
  { value: 'filter', label: 'Filter' },
  { value: 'echo', label: 'Echo' },
];
const ENERGIES: Option<Energy>[] = [
  { value: 'smooth', label: 'Smooth' },
  { value: 'punchy', label: 'Punchy' },
];

const WHAT: Record<Transition, string> = {
  auto: 'Picks per mix: blend, filter, echo or a drop swap.',
  blend: 'Bass swapped halfway, the cleanest mix.',
  filter: 'The song going out leaves through a rising filter.',
  echo: 'The song going out echoes out on its beat.',
};

/** How the DJ mixes: one card, segmented choices, the recommended ones marked. `style` adjusts the card. */
export function MixSettings({ snap, style }: { snap: Snapshot; style?: StyleProp<ViewStyle> }) {
  const on = snap.fade_bars > 0;
  return (
    <View style={[styles.card, style]}>
      <View style={styles.headRow}>
        <View style={{ flex: 1, gap: 2 }}>
          <Text style={[type.heading, { color: ink.text }]}>DJ</Text>
          <Text style={[type.caption, { color: ink.dim }]}>
            {on ? `Mixes every song into the next over ${snap.fade_bars} bars.` : 'Off: songs cut from one to the next.'}
          </Text>
        </View>
        <Switch
          value={on}
          onValueChange={(v) => {
            Haptics.selectionAsync();
            Kinora.send({ cmd: 'fadeBars', bars: v ? 4 : 0 });
          }}
          accessibilityLabel="DJ mixing"
        />
      </View>

      <Group title="Length">
        <Segments options={LENGTHS} value={snap.fade_bars} onPick={(bars) => Kinora.send({ cmd: 'fadeBars', bars })} />
      </Group>
      <Group title="Style" note={WHAT[snap.transition]} dim={!on}>
        <Segments options={STYLES} value={snap.transition} onPick={(transition) => Kinora.send({ cmd: 'transition', transition })} />
      </Group>
      <Group title="Energy" dim={!on}>
        <Segments options={ENERGIES} value={snap.energy} onPick={(energy) => Kinora.send({ cmd: 'energy', energy })} />
      </Group>
      <View style={[styles.switchRow, !on && styles.dim]}>
        <View style={{ flex: 1, gap: 2 }}>
          <Text style={[type.label, { color: ink.text }]}>Match beats</Text>
          <Text style={[type.caption, { color: ink.dim }]}>Brings the tempos together and lines up the beats.</Text>
        </View>
        <Switch
          value={snap.match_beats}
          onValueChange={(v) => {
            Kinora.send({ cmd: 'matchBeats', on: v });
          }}
        />
      </View>
    </View>
  );
}

function Group({ title, note, dim, children }: { title: string; note?: string; dim?: boolean; children: React.ReactNode }) {
  return (
    <View style={[styles.group, dim && styles.dim]}>
      <Text style={[type.overline, { color: ink.dim }]}>{title}</Text>
      {children}
      {note ? <Text style={[type.caption, { color: ink.dim }]}>{note}</Text> : null}
    </View>
  );
}

function Segments<T extends string | number>({ options, value, onPick }: { options: Option<T>[]; value: T; onPick: (v: T) => void }) {
  return (
    <View style={styles.segments}>
      {options.map((o) => (
        <Segment key={String(o.value)} option={o} on={o.value === value} onPick={() => onPick(o.value)} />
      ))}
    </View>
  );
}

function Segment<T>({ option, on, onPick }: { option: Option<T>; on: boolean; onPick: () => void }) {
  const fill = useAnimatedStyle(() => ({
    backgroundColor: withTiming(on ? ink.text : 'rgba(255,255,255,0)', { duration: motion.fast, easing: ease }),
  }));
  return (
    <Press onPress={onPick} haptic="select" scale={0.96} style={{ flex: 1 }} accessibilityLabel={option.label}>
      <Animated.View style={[styles.segment, fill]}>
        <Text style={[type.label, { color: on ? ink.bg : ink.text }]}>{option.label}</Text>
        {option.recommended ? (
          <Text style={[styles.tag, { color: on ? ink.bg : ink.dim }]}>Recommended</Text>
        ) : null}
      </Animated.View>
    </Press>
  );
}

const styles = StyleSheet.create({
  card: { borderRadius: radius.sheet, backgroundColor: ink.tile, padding: space.l, gap: space.l },
  headRow: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  group: { gap: space.s },
  dim: { opacity: 0.45 },
  segments: { flexDirection: 'row', gap: 4, padding: 4, borderRadius: radius.button + 4, backgroundColor: 'rgba(255,255,255,0.06)' },
  segment: { minHeight: 40, borderRadius: radius.button, alignItems: 'center', justifyContent: 'center', paddingVertical: 6 },
  tag: { fontSize: 9, fontFamily: undefined, fontWeight: '700', letterSpacing: 0.4, textTransform: 'uppercase', marginTop: 1 },
  switchRow: { flexDirection: 'row', alignItems: 'center', gap: space.m },
});
