import type { SymbolViewProps } from 'expo-symbols';
import { Children, type ReactNode } from 'react';
import { StyleSheet, Text, View, type StyleProp, type ViewStyle } from 'react-native';
import { Icon } from '../Icon';
import { Press } from './Press';
import { ink, radius, space, type } from './tokens';

/** Grouped inset lists, as in iOS Settings, in Kinora's glass: a titled section of rounded groups of rows. */
export function Section({ title, note, children }: { title: string; note?: ReactNode; children: ReactNode }) {
  return (
    <View style={styles.section}>
      <Text style={[type.overline, styles.sectionTitle]}>{title}</Text>
      <View style={{ gap: space.m }}>{children}</View>
      {typeof note === 'string' ? <Text style={[type.caption, styles.note]}>{note}</Text> : note}
    </View>
  );
}

/** One rounded group: its children are rows, a hairline between them (inset past the icon). */
export function Group({ children, style }: { children: ReactNode; style?: StyleProp<ViewStyle> }) {
  const rows = Children.toArray(children);
  return (
    <View style={[styles.group, style]}>
      {rows.map((row, i) => (
        <View key={i}>
          {i > 0 ? <View style={styles.line} /> : null}
          {row}
        </View>
      ))}
    </View>
  );
}

/** A small rounded square holding a symbol, tinted with `tint`. */
export function Glyph({ name, tint = ink.text }: { name: SymbolViewProps['name']; tint?: string }) {
  return (
    <View style={styles.glyph}>
      <View style={[StyleSheet.absoluteFill, { backgroundColor: tint, opacity: 0.16 }]} />
      <Icon name={name} size={16} tint={tint} />
    </View>
  );
}

/**
 * A row: an icon square (or any `leading`), a title with an optional line under it, and something at the
 * end (`trailing`, else a chevron when `chevron`). Pressable when `onPress` is given.
 */
export function Row({
  icon,
  tint,
  leading,
  title,
  sub,
  trailing,
  chevron,
  danger,
  disabled,
  onPress,
  label,
}: {
  icon?: SymbolViewProps['name'];
  tint?: string;
  leading?: ReactNode;
  title: string;
  sub?: string;
  trailing?: ReactNode;
  chevron?: boolean;
  danger?: boolean;
  disabled?: boolean;
  onPress?: () => void;
  /** Accessibility label, when the title alone doesn't say it. */
  label?: string;
}) {
  const body = (
    <>
      {leading ?? (icon ? <Glyph name={icon} tint={danger ? ink.danger : tint} /> : null)}
      <View style={styles.text}>
        <Text style={[type.body, { color: danger ? ink.danger : ink.text }]} numberOfLines={1}>
          {title}
        </Text>
        {sub ? (
          <Text style={[type.caption, { color: ink.dim }]} numberOfLines={2}>
            {sub}
          </Text>
        ) : null}
      </View>
      {trailing ?? (chevron ? <Icon name="chevron.right" size={13} tint={ink.faint} weight="bold" /> : null)}
    </>
  );
  if (!onPress) return <View style={[styles.row, disabled && styles.off]}>{body}</View>;
  return (
    <Press
      onPress={onPress}
      disabled={disabled}
      haptic="select"
      scale={0.985}
      accessibilityRole="button"
      accessibilityLabel={label ?? title}
      style={[styles.row, disabled && styles.off]}
    >
      {body}
    </Press>
  );
}

const styles = StyleSheet.create({
  section: { marginTop: space.xxl, paddingHorizontal: space.l },
  sectionTitle: { color: ink.dim, marginLeft: space.xs, marginBottom: space.s },
  note: { color: ink.faint, marginTop: space.s, marginHorizontal: space.xs, lineHeight: 16 },
  group: { borderRadius: radius.card, borderCurve: 'continuous', backgroundColor: ink.tile, overflow: 'hidden' },
  line: { height: StyleSheet.hairlineWidth, backgroundColor: ink.line, marginLeft: space.l + 30 + space.m },
  row: { minHeight: 56, flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, paddingVertical: 10 },
  off: { opacity: 0.45 },
  text: { flex: 1, minWidth: 0, gap: 2 },
  glyph: { width: 30, height: 30, borderRadius: 7, borderCurve: 'continuous', overflow: 'hidden', alignItems: 'center', justifyContent: 'center' },
});
