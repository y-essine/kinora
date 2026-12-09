import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { Field } from './Field';
import { font, ink, radius, space } from './tokens';

/** What Kinora's codes are made of: A-Z and 2-9. */
export const cleanCode = (text: string, length = 6) => text.toUpperCase().replace(/[^A-Z2-9]/g, '').slice(0, length);

/** A code shown one character per cell. */
export function CodeCells({ value, length = 6, active = -1 }: { value: string; length?: number; active?: number }) {
  return (
    <View style={styles.row}>
      {Array.from({ length }, (_, i) => (
        <View key={i} style={[styles.cell, value[i] ? styles.filled : null, i === active ? styles.active : null]}>
          <Text style={styles.char}>{value[i] ?? ''}</Text>
        </View>
      ))}
    </View>
  );
}

/**
 * Typing a code: the cells, with one invisible Field over them (so paste, the keyboard and the dev
 * bridge's `kdev type NAME` all work as for any field).
 */
export function CodeField({
  name,
  value,
  onChange,
  onSubmit,
  autoFocus,
  length = 6,
}: {
  name: string;
  value: string;
  onChange: (code: string) => void;
  onSubmit?: () => void;
  autoFocus?: boolean;
  length?: number;
}) {
  const [focused, setFocused] = useState(false);
  return (
    <View>
      <CodeCells value={value} length={length} active={focused ? Math.min(value.length, length - 1) : -1} />
      <Field
        name={name}
        accessibilityLabel="Code"
        value={value}
        onChangeText={(t) => onChange(cleanCode(t, length))}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onSubmitEditing={onSubmit}
        autoFocus={autoFocus}
        autoCapitalize="characters"
        autoCorrect={false}
        spellCheck={false}
        caretHidden
        selectionColor="transparent"
        returnKeyType="go"
        style={styles.input}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  row: { flexDirection: 'row', gap: space.s },
  cell: {
    flex: 1,
    height: 58,
    borderRadius: radius.button,
    borderWidth: 1.5,
    borderColor: 'transparent',
    backgroundColor: 'rgba(255,255,255,0.07)',
    alignItems: 'center',
    justifyContent: 'center',
  },
  filled: { backgroundColor: 'rgba(255,255,255,0.12)' },
  active: { borderColor: ink.text },
  char: { fontFamily: font.heavy, fontSize: 26, color: ink.text },
  input: {
    position: 'absolute',
    top: 0,
    left: 0,
    right: 0,
    bottom: 0,
    height: undefined,
    backgroundColor: 'transparent',
    color: 'transparent',
  },
});
