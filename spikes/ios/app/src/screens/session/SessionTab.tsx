import type { SymbolViewProps } from 'expo-symbols';
import { useEffect, useState } from 'react';
import { ActivityIndicator, ScrollView, StyleSheet, Text, View } from 'react-native';
import { Field } from '../../ui/Field';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { enterCode, resumeSession, startSession, useActiveSession } from '../../api/activeSession';
import { pairCode, signOut, useAccount } from '../../api/client';
import type { Mode } from '../../api/session';
import { Icon } from '../../Icon';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { AccountCard, message } from './AccountCard';
import { LiveView } from './LiveView';

const MODES: { mode: Mode; icon: SymbolViewProps['name']; title: string; body: string }[] = [
  { mode: 'party', icon: 'person.3', title: 'Party', body: 'Friends add songs to one queue and vote; this phone plays the mix.' },
  { mode: 'listen', icon: 'headphones', title: 'Listen together', body: 'Everyone hears the same mix at the same time, each on their own phone.' },
  { mode: 'remote', icon: 'appletvremote.gen4', title: 'Remote', body: 'Run this phone’s Kinora from another of your devices.' },
];

/** The Session tab: sign in to Kinora, start or join a session, then the live room. */
export function SessionTab() {
  const insets = useSafeAreaInsets();
  const user = useAccount();
  const active = useActiveSession();
  const [busy, setBusy] = useState<Mode | 'join' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState('');

  useEffect(() => {
    if (user) void resumeSession();
  }, [user?.id]);

  const run = async (what: Mode | 'join', f: () => Promise<unknown>) => {
    setBusy(what);
    setError(null);
    try {
      await f();
      setCode('');
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <ScrollView
      style={{ backgroundColor: ink.bg }}
      keyboardShouldPersistTaps="handled"
      keyboardDismissMode="on-drag"
      contentContainerStyle={{ paddingTop: insets.top + space.s, paddingHorizontal: space.l, paddingBottom: 160 }}
    >
      <Text style={[type.display, { color: ink.text, marginTop: space.s }]}>Session</Text>
      {user && <Text style={[type.bodyMedium, { color: ink.dim, marginTop: space.s, marginBottom: space.xl }]}>Mix with other people.</Text>}

      {!user ? (
        <AccountCard />
      ) : active ? (
        <LiveView session={active.session} live={active.live} />
      ) : (
        <View style={{ gap: space.m }}>
          <View style={[styles.card, { gap: space.m }]}>
            <Text style={[type.heading, { color: ink.text, fontSize: 18 }]}>Join with a code</Text>
            <View style={{ flexDirection: 'row', gap: space.s }}>
              <Field
                name="join"
                value={code}
                onChangeText={(t) => setCode(t.toUpperCase().replace(/[^A-Z2-9]/g, '').slice(0, 6))}
                placeholder="K7M2QX"
                placeholderTextColor={ink.faint}
                autoCapitalize="characters"
                autoCorrect={false}
                returnKeyType="join"
                onSubmitEditing={() => code.length === 6 && run('join', () => enterCode(code))}
                style={{ flex: 1, letterSpacing: 6, fontFamily: 'Figtree_800ExtraBold', fontSize: 22 }}
              />
              <Press
                haptic="light"
                disabled={code.length !== 6 || busy !== null}
                onPress={() => run('join', () => enterCode(code))}
                style={[styles.join, { opacity: code.length === 6 ? 1 : 0.5 }]}
              >
                {busy === 'join' ? <ActivityIndicator color={ink.bg} /> : <Text style={[type.label, { color: ink.bg }]}>Join</Text>}
              </Press>
            </View>
          </View>
          {error && <Text style={[type.caption, { color: ink.danger }]}>{error}</Text>}
          <Text style={[type.overline, { color: ink.dim, marginTop: space.s }]}>Start one</Text>
          {MODES.map((m) => (
            <Press key={m.mode} haptic="light" disabled={busy !== null} onPress={() => run(m.mode, () => startSession(m.mode))} style={styles.mode}>
              <View style={styles.icon}>
                {busy === m.mode ? <ActivityIndicator color={ink.text} /> : <Icon name={m.icon} size={22} />}
              </View>
              <View style={{ flex: 1 }}>
                <Text style={[type.heading, { color: ink.text, fontSize: 18 }]}>{m.title}</Text>
                <Text style={[type.bodyMedium, { color: ink.dim, marginTop: 4 }]}>{m.body}</Text>
              </View>
            </Press>
          ))}
          <AccountRow name={user.name ?? user.email ?? 'you'} />
        </View>
      )}
    </ScrollView>
  );
}

/** Who is signed in, a code to sign in another device, and signing out. */
function AccountRow({ name }: { name: string }) {
  const [pair, setPair] = useState<{ code: string; until: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const show = async () => {
    setError(null);
    try {
      const p = await pairCode();
      setPair({ code: p.code, until: Date.now() + p.expires_in * 1000 });
    } catch (e) {
      setError(message(e));
    }
  };
  return (
    <View style={[styles.card, { marginTop: space.l, gap: space.m }]}>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: space.m }}>
        <View style={styles.avatar}>
          <Text style={[type.body, { color: ink.text }]}>{name.slice(0, 1).toUpperCase()}</Text>
        </View>
        <View style={{ flex: 1 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {name}
          </Text>
          <Text style={[type.caption, { color: ink.dim }]}>Your Kinora account</Text>
        </View>
        <Press onPress={() => signOut()} style={styles.chip}>
          <Text style={[type.label, { color: ink.dim }]}>Sign out</Text>
        </Press>
      </View>
      {pair && pair.until > Date.now() ? (
        <View style={{ alignItems: 'center', paddingVertical: space.s }}>
          <Text style={[type.caption, { color: ink.dim }]}>On the other device: Session → “Already have an account? Use a code”</Text>
          <Text style={styles.pair}>{pair.code}</Text>
          <Text style={[type.caption, { color: ink.faint }]}>Works once, for 5 minutes</Text>
        </View>
      ) : (
        <Press onPress={show} style={[styles.chip, { alignSelf: 'flex-start' }]}>
          <Text style={[type.label, { color: ink.text }]}>Add a device</Text>
        </Press>
      )}
      {error && <Text style={[type.caption, { color: ink.danger }]}>{error}</Text>}
    </View>
  );
}

const styles = StyleSheet.create({
  avatar: { width: 40, height: 40, borderRadius: 20, backgroundColor: ink.elevated, alignItems: 'center', justifyContent: 'center' },
  chip: { height: 34, paddingHorizontal: space.m, borderRadius: radius.pill, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  pair: { fontFamily: 'Figtree_800ExtraBold', fontSize: 40, letterSpacing: 8, color: ink.text, marginVertical: space.s },
  card: { padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  mode: { flexDirection: 'row', gap: space.l, padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  icon: { width: 44, height: 44, borderRadius: 22, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  code: {
    flex: 1,
    height: 48,
    borderRadius: radius.button,
    paddingHorizontal: space.l,
    backgroundColor: ink.tile,
    color: ink.text,
    fontFamily: 'Figtree_800ExtraBold',
    fontSize: 22,
    letterSpacing: 6,
  },
  join: { width: 72, height: 48, borderRadius: radius.button, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
});
