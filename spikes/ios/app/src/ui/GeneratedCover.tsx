import type { SymbolViewProps } from 'expo-symbols';
import { StyleSheet, Text, View } from 'react-native';
import { Icon } from '../Icon';
import { font, ink } from './tokens';

/** Deep tones white text reads on, picked by the title so a mix keeps its colour. */
const TONES = ['#1F5F8B', '#5B2A86', '#8B1E2D', '#0F5C4A', '#7A4A12', '#2D3A8C', '#6B2346', '#3A4A1E'];

function tone(title: string): string {
  let h = 0;
  for (let i = 0; i < title.length; i++) h = (h * 31 + title.charCodeAt(i)) >>> 0;
  return TONES[h % TONES.length];
}

/** A cover for what YouTube gives none: a colour block, a disc and the title (or a glyph when small). */
export function GeneratedCover({
  title,
  size,
  radius,
  glyph,
}: {
  title: string;
  size: number;
  radius: number;
  glyph?: SymbolViewProps['name'];
}) {
  const small = size < 90;
  return (
    <View style={{ width: size, height: size, borderRadius: radius, backgroundColor: tone(title), overflow: 'hidden' }}>
      <View
        style={{
          position: 'absolute',
          width: size * 0.8,
          height: size * 0.8,
          borderRadius: size * 0.4,
          right: -size * 0.2,
          bottom: -size * 0.2,
          backgroundColor: 'rgba(255,255,255,0.14)',
        }}
      />
      {small || glyph ? (
        <View style={StyleSheet.absoluteFill}>
          <View style={styles.centre}>
            <Icon name={glyph ?? 'infinity'} size={size * 0.4} tint={ink.text} />
          </View>
        </View>
      ) : (
        <Text numberOfLines={3} style={[styles.title, { fontSize: size * 0.13, lineHeight: size * 0.14 }]}>
          {title}
        </Text>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  centre: { flex: 1, alignItems: 'center', justifyContent: 'center' },
  title: { position: 'absolute', left: 12, right: 12, bottom: 12, color: ink.text, fontFamily: font.heavy, letterSpacing: -0.3 },
});
