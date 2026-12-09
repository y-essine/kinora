import { StyleSheet, Text, View } from 'react-native';
import { font, ink } from './tokens';

function hueOf(seed: string): number {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0) % 360;
}

/** A person as a coloured initial: the colour comes from `seed` (their id), so it never changes. */
export function Avatar({ name, seed, size = 36, ring }: { name: string; seed?: string; size?: number; ring?: string }) {
  const hue = hueOf(seed ?? name);
  return (
    <View
      style={[
        styles.avatar,
        { width: size, height: size, borderRadius: size / 2, backgroundColor: `hsl(${hue}, 58%, 44%)` },
        ring ? { borderWidth: 2, borderColor: ring } : null,
      ]}
    >
      <Text style={[styles.initial, { fontSize: Math.round(size * 0.4) }]}>{(name.trim()[0] ?? '?').toUpperCase()}</Text>
    </View>
  );
}

/** People overlapping in a row; past `max`, a "+N". */
export function AvatarStack({
  people,
  size = 36,
  max = 5,
  ring = ink.bg,
}: {
  people: { id: string; name: string }[];
  size?: number;
  max?: number;
  ring?: string;
}) {
  const shown = people.slice(0, max);
  const more = people.length - shown.length;
  const overlap = -Math.round(size * 0.28);
  return (
    <View style={styles.stack}>
      {shown.map((p, i) => (
        <View key={p.id} style={{ marginLeft: i ? overlap : 0, zIndex: shown.length - i }}>
          <Avatar name={p.name} seed={p.id} size={size} ring={ring} />
        </View>
      ))}
      {more > 0 ? (
        <View style={[styles.avatar, styles.more, { width: size, height: size, borderRadius: size / 2, marginLeft: overlap, borderColor: ring }]}>
          <Text style={[styles.initial, { fontSize: Math.round(size * 0.33) }]}>+{more}</Text>
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  stack: { flexDirection: 'row', alignItems: 'center' },
  avatar: { alignItems: 'center', justifyContent: 'center' },
  more: { backgroundColor: ink.elevated, borderWidth: 2 },
  initial: { fontFamily: font.bold, color: '#FFFFFF' },
});
