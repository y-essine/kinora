import { useState } from 'react';
import { ActivityIndicator, StyleSheet, Text, TextInput, View } from 'react-native';
import { ApiError, requestCode, verifyCode } from '../../api/client';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';

/** Kinora account sign-in: an email, then the 6-digit code sent to it. */
export function AccountCard() {
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [step, setStep] = useState<'email' | 'code'>('email');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };

  const send = () =>
    run(async () => {
      await requestCode(email);
      setStep('code');
    });
  const verify = (c = code) => run(() => verifyCode(email, c));

  const emailOk = /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim());
  return (
    <View style={styles.card}>
      <Text style={[type.heading, { color: ink.text, fontSize: 18 }]}>Your Kinora account</Text>
      <Text style={[type.bodyMedium, { color: ink.dim, marginTop: 4 }]}>
        {step === 'email'
          ? 'Sessions need one. It’s separate from YouTube: just an email, no password.'
          : `Enter the 6-digit code sent to ${email.trim()}.`}
      </Text>
      {step === 'email' ? (
        <TextInput
          key="email"
          value={email}
          onChangeText={setEmail}
          placeholder="you@example.com"
          placeholderTextColor={ink.faint}
          autoCapitalize="none"
          autoCorrect={false}
          keyboardType="email-address"
          textContentType="emailAddress"
          autoComplete="email"
          returnKeyType="send"
          onSubmitEditing={() => emailOk && send()}
          style={styles.input}
        />
      ) : (
        <TextInput
          key="code"
          value={code}
          onChangeText={(t) => {
            const c = t.replace(/\D/g, '').slice(0, 6);
            setCode(c);
            if (c.length === 6) verify(c);
          }}
          placeholder="000000"
          placeholderTextColor={ink.faint}
          keyboardType="number-pad"
          textContentType="oneTimeCode"
          autoComplete="one-time-code"
          autoFocus
          style={[styles.input, styles.code]}
        />
      )}
      {error && <Text style={[type.caption, { color: ink.danger, marginTop: space.s }]}>{error}</Text>}
      <View style={{ flexDirection: 'row', gap: space.s, marginTop: space.m }}>
        {step === 'code' && (
          <Press
            onPress={() => {
              setStep('email');
              setCode('');
              setError(null);
            }}
            style={[styles.button, styles.secondary]}
          >
            <Text style={[type.label, { color: ink.text }]}>Back</Text>
          </Press>
        )}
        <Press
          haptic="light"
          disabled={busy || (step === 'email' ? !emailOk : code.length !== 6)}
          onPress={() => (step === 'email' ? send() : verify())}
          style={[styles.button, { flex: 1, opacity: busy || (step === 'email' ? !emailOk : code.length !== 6) ? 0.5 : 1 }]}
        >
          {busy ? (
            <ActivityIndicator color={ink.bg} />
          ) : (
            <Text style={[type.label, { color: ink.bg }]}>{step === 'email' ? 'Send me a code' : 'Sign in'}</Text>
          )}
        </Press>
      </View>
    </View>
  );
}

export function message(e: unknown): string {
  if (!(e instanceof ApiError)) return 'Something went wrong';
  if (e.status === 0) return 'Kinora’s server can’t be reached. Check the connection.';
  if (e.code === 'too_many') return 'Too many tries. Wait a few minutes.';
  if (e.status === 401) return 'That code is wrong or expired.';
  return e.message;
}

const styles = StyleSheet.create({
  card: { padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  input: {
    marginTop: space.m,
    height: 48,
    borderRadius: radius.button,
    paddingHorizontal: space.l,
    backgroundColor: ink.tile,
    color: ink.text,
    fontFamily: 'Figtree_600SemiBold',
    fontSize: 16,
  },
  code: { fontSize: 24, letterSpacing: 8, textAlign: 'center', fontFamily: 'Figtree_800ExtraBold' },
  button: { height: 44, paddingHorizontal: space.l, borderRadius: radius.button, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  secondary: { backgroundColor: ink.tile },
});
