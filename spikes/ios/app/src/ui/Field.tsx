import { useEffect, useRef, useState } from 'react';
import { StyleSheet, TextInput, type TextInputProps } from 'react-native';
import { registerField } from '../dev/registry';
import { font, ink, radius, space } from './tokens';

/**
 * Kinora's text field: a quiet filled pill that lightens a little while focused. Pass `name` (else the
 * placeholder) to reach it from the dev bridge (`kdev type NAME TEXT`).
 */
export function Field({ name, big, style, onFocus, onBlur, ...props }: TextInputProps & { name?: string; big?: boolean }) {
  const [focused, setFocused] = useState(false);
  const latest = useRef(props);
  latest.current = props;
  useEffect(
    () =>
      registerField({
        name: () => name ?? latest.current.placeholder ?? 'field',
        set: (t) => latest.current.onChangeText?.(t),
        submit: () => latest.current.onSubmitEditing?.({ nativeEvent: { text: '' } } as never),
      }),
    [name],
  );
  return (
    <TextInput
      placeholderTextColor={ink.dim}
      selectionColor={ink.text}
      cursorColor={ink.text}
      keyboardAppearance="dark"
      onFocus={(e) => {
        setFocused(true);
        onFocus?.(e);
      }}
      onBlur={(e) => {
        setFocused(false);
        onBlur?.(e);
      }}
      {...props}
      style={[styles.field, big && styles.big, focused && styles.focused, style]}
    />
  );
}

const styles = StyleSheet.create({
  field: {
    height: 52,
    borderRadius: radius.button,
    paddingHorizontal: space.l,
    backgroundColor: 'rgba(255,255,255,0.07)',
    color: ink.text,
    fontFamily: font.semibold,
    fontSize: 17,
    // Set even when 0: iOS reuses text fields, and a reused one keeps its old spacing otherwise.
    letterSpacing: 0,
    textAlign: 'left',
  },
  big: { height: 64, fontFamily: font.heavy, fontSize: 26, letterSpacing: 4, textAlign: 'center' },
  focused: { backgroundColor: 'rgba(255,255,255,0.12)' },
});
