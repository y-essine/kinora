import { useState } from 'react';
import { ActivityIndicator, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeIn, FadeOut } from 'react-native-reanimated';
import { ApiError, claimPair, register } from '../../api/client';
import { Field } from '../../ui/Field';
import { Mark } from '../../ui/Mark';
import { Press } from '../../ui/Press';
import { ease, ink, motion, radius, space, type } from '../../ui/tokens';

const fade = FadeIn.duration(motion.base).easing(ease);
const out = FadeOut.duration(motion.fast).easing(ease);

/** Kinora's own account: just a name. Another device joins the same account with a code. */
export function AccountCard() {
  const [mode, setMode] = useState<'name' | 'code'>('name');
  const [name, setName] = useState('');
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const nameOk = /^[\p{L}\p{N}_.]{2,24}$/u.test(name.trim());
  const codeOk = code.length === 6;
  const ready = mode === 'name' ? nameOk : codeOk;

  const go = async () => {
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      if (mode === 'name') await register(name);
      else await claimPair(code);
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <View style={styles.wrap}>
      <Mark size={64} />
      <Text style={[type.display, styles.center, { color: ink.text, marginTop: space.xl }]}>
        {mode === 'name' ? 'Mix with friends' : 'Same account, new device'}
      </Text>
      <Text style={[type.bodyMedium, styles.center, { color: ink.dim, marginTop: space.s, maxWidth: 300 }]}>
        {mode === 'name'
          ? 'Pick a name. That’s your Kinora account: no email, no password.'
          : 'On a device that’s signed in, open Session and tap “Add a device”. Enter the code it shows.'}
      </Text>

      <Animated.View key={mode} entering={fade} exiting={out} style={{ alignSelf: 'stretch', marginTop: space.xxl }}>
        {mode === 'name' ? (
          <Field
            name="name"
            value={name}
            onChangeText={(t) => {
              setName(t.replace(/\s/g, '').slice(0, 24));
              setError(null);
            }}
            placeholder="Your name"
            autoCapitalize="none"
            autoCorrect={false}
            textContentType="username"
            returnKeyType="go"
            onSubmitEditing={go}
            style={styles.center}
          />
        ) : (
          <Field
            name="code"
            big
            value={code}
            onChangeText={(t) => {
              setCode(t.toUpperCase().replace(/[^A-Z2-9]/g, '').slice(0, 6));
              setError(null);
            }}
            placeholder="······"
            autoCapitalize="characters"
            autoCorrect={false}
            autoFocus
            returnKeyType="go"
            onSubmitEditing={go}
          />
        )}
      </Animated.View>

      <Text style={[type.caption, styles.center, { color: ink.danger, marginTop: space.s, minHeight: 16 }]}>{error ?? ''}</Text>

      <Press haptic="light" disabled={!ready || busy} onPress={go} style={[styles.primary, { opacity: ready ? 1 : 0.35 }]}>
        {busy ? <ActivityIndicator color={ink.bg} /> : <Text style={[type.body, { color: ink.bg }]}>{mode === 'name' ? 'Continue' : 'Sign in'}</Text>}
      </Press>

      <Press
        onPress={() => {
          setMode(mode === 'name' ? 'code' : 'name');
          setError(null);
        }}
        style={styles.link}
      >
        <Text style={[type.label, { color: ink.dim }]}>
          {mode === 'name' ? 'Already have an account? Use a code' : 'New here? Pick a name'}
        </Text>
      </Press>
    </View>
  );
}

export function message(e: unknown): string {
  if (!(e instanceof ApiError)) return 'Something went wrong';
  if (e.status === 0) return 'Kinora’s server can’t be reached. Check the connection.';
  if (e.status === 409) return 'That name is taken. Try another one.';
  if (e.code === 'too_many') return 'Too many tries. Wait a little.';
  if (e.status === 401) return 'That code is wrong or expired.';
  return e.message;
}

const styles = StyleSheet.create({
  wrap: { alignItems: 'center', paddingTop: space.huge, paddingHorizontal: space.s },
  center: { textAlign: 'center' },
  primary: {
    alignSelf: 'stretch',
    height: 52,
    marginTop: space.s,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    alignItems: 'center',
    justifyContent: 'center',
  },
  link: { marginTop: space.l, padding: space.s },
});
