import type { SymbolViewProps } from 'expo-symbols';
import { useState } from 'react';
import { ActivityIndicator, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeIn, FadeOut } from 'react-native-reanimated';
import { ApiError, claimPair, register } from '../../api/client';
import { Icon } from '../../Icon';
import { CodeField } from '../../ui/CodeField';
import { Field } from '../../ui/Field';
import { Mark } from '../../ui/Mark';
import { Press } from '../../ui/Press';
import { ease, ink, motion, radius, space, type } from '../../ui/tokens';

const fade = FadeIn.duration(motion.base).easing(ease);
const out = FadeOut.duration(motion.fast).easing(ease);

const PERKS: { icon: SymbolViewProps['name']; title: string; body: string }[] = [
  { icon: 'paperplane', title: 'Friends', body: 'See what they play and send each other songs.' },
  { icon: 'headphones', title: 'Listen together', body: 'The same mix, on everyone’s phone at once.' },
  { icon: 'person.3', title: 'Party', body: 'Friends add songs to one queue.' },
  { icon: 'appletvremote.gen4', title: 'Remote', body: 'Run Kinora from another device.' },
];

/** Kinora's own account: just a name. Another device joins the same account with a code. */
export function AccountCard({ initialMode = 'name', accent = ink.text }: { initialMode?: 'name' | 'code'; accent?: string }) {
  const [mode, setMode] = useState<'name' | 'code'>(initialMode);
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
      <Mark size={84} left="rgba(255,255,255,0.16)" right="rgba(255,255,255,0.34)" lens={accent} />
      <Text style={[type.display, styles.center, styles.title]}>{mode === 'name' ? 'Mix with friends' : 'Same account, new device'}</Text>
      <Text style={[type.bodyMedium, styles.center, styles.body]}>
        {mode === 'name'
          ? 'Pick a name. That’s your Kinora account: no email, no password.'
          : 'On a device that’s signed in, open Friends and tap “Add a device”. Enter the code it shows.'}
      </Text>

      <Animated.View key={mode} entering={fade} exiting={out} style={styles.form}>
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
            style={styles.name}
          />
        ) : (
          <CodeField
            name="code"
            value={code}
            onChange={(c) => {
              setCode(c);
              setError(null);
            }}
            onSubmit={go}
            autoFocus
          />
        )}
      </Animated.View>

      {error ? (
        <Animated.Text entering={fade} style={[type.caption, styles.center, styles.error]}>
          {error}
        </Animated.Text>
      ) : null}

      <Press haptic="light" disabled={!ready || busy} onPress={go} style={[styles.primary, !ready && styles.primaryOff]}>
        {busy ? (
          <ActivityIndicator color={ink.bg} />
        ) : (
          <Text style={[type.body, { color: ready ? ink.bg : ink.faint }]}>{mode === 'name' ? 'Continue' : 'Sign in'}</Text>
        )}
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

      {mode === 'name' ? (
        <View style={styles.perks}>
          {PERKS.map((p) => (
            <View key={p.title} style={styles.perk}>
              <View style={styles.perkIcon}>
                <Icon name={p.icon} size={18} />
              </View>
              <View style={{ flex: 1 }}>
                <Text style={[type.body, { color: ink.text }]}>{p.title}</Text>
                <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>{p.body}</Text>
              </View>
            </View>
          ))}
        </View>
      ) : null}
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
  wrap: { alignItems: 'center', paddingTop: space.huge },
  center: { textAlign: 'center' },
  title: { color: ink.text, marginTop: space.xxl },
  body: { color: ink.dim, marginTop: space.s, maxWidth: 310, lineHeight: 21 },
  form: { alignSelf: 'stretch', marginTop: space.xxl },
  name: { height: 56, textAlign: 'center' },
  error: { color: ink.danger, marginTop: space.m },
  primary: {
    alignSelf: 'stretch',
    height: 54,
    marginTop: space.l,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    alignItems: 'center',
    justifyContent: 'center',
  },
  primaryOff: { backgroundColor: 'rgba(255,255,255,0.1)' },
  link: { marginTop: space.s, height: 44, paddingHorizontal: space.l, justifyContent: 'center' },
  perks: {
    alignSelf: 'stretch',
    marginTop: space.xxl,
    paddingTop: space.xl,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: ink.line,
    gap: space.l,
  },
  perk: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  perkIcon: { width: 40, height: 40, borderRadius: 20, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
});
