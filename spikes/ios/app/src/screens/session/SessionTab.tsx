import type { SymbolViewProps } from 'expo-symbols';
import { useEffect, useMemo, useRef, useState, type ComponentRef } from 'react';
import { ActivityIndicator, Platform, ScrollView, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeIn, useAnimatedStyle } from 'react-native-reanimated';
import { enterCode, leaveSession, resumeSession, startSession, useActiveSession } from '../../api/activeSession';
import { pairCode, signOut, useAccount } from '../../api/client';
import type { Mode } from '../../api/session';
import { useDevScreens } from '../../dev/devNav';
import { Icon } from '../../Icon';
import { useSnap } from '../../state/dj';
import { Avatar } from '../../ui/Avatar';
import { CodeCells, CodeField } from '../../ui/CodeField';
import { Fade } from '../../ui/Fade';
import { Press } from '../../ui/Press';
import { ease, font, ink, motion, radius, space, type } from '../../ui/tokens';
import { useAnimatedPalette, usePalette } from '../../ui/usePalette';
import { AccountCard, message } from './AccountCard';
import { DEMO_USER, demoOf, demoSession, type Demo } from './demo';
import { LiveView } from './LiveView';

const MODES: { mode: Mode; icon: SymbolViewProps['name']; title: string; body: string }[] = [
  { mode: 'listen', icon: 'headphones', title: 'Listen together', body: 'Everyone hears the same mix at the same time, each on their own phone.' },
  { mode: 'party', icon: 'person.3', title: 'Party', body: 'Friends add songs to one queue and vote; this phone plays the mix.' },
  { mode: 'remote', icon: 'appletvremote.gen4', title: 'Remote', body: 'Run this phone’s Kinora from another of your devices.' },
];

const fade = FadeIn.duration(motion.base).easing(ease);

/** The Session tab: sign in to Kinora, start or join a session, then the live room. */
export function SessionTab() {
  const account = useAccount();
  const real = useActiveSession();
  const cover = useSnap()?.current?.cover;
  const accent = usePalette(cover).accent;
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  const [busy, setBusy] = useState<Mode | 'join' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState('');

  // Dev: `?screen=session&demo=live` (or `kdev nav session demo=live`) shows a state without a server.
  const [demo, setDemo] = useState<Demo | null>(null);
  useDevScreens({
    session: (p) => {
      if (!__DEV__) return;
      setDemo(demoOf(p.demo));
      if (p.y) setTimeout(() => scroll.current?.scrollTo({ y: Number(p.y), animated: false }), 300);
    },
  });
  const demoRoom = useMemo(() => (demo && !['signedout', 'code', 'lobby', 'pair'].includes(demo) ? demoSession(demo) : null), [demo]);

  const user = demo ? (demo === 'signedout' || demo === 'code' ? null : DEMO_USER) : account;
  const active = demo ? demoRoom : real ? { session: real.session, room: real.live } : null;

  useEffect(() => {
    if (account) void resumeSession();
  }, [account?.id]);

  const run = async (what: Mode | 'join', f: () => Promise<unknown>) => {
    if (busy) return;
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
  const join = () => {
    if (code.length === 6) void run('join', () => enterCode(code));
  };

  return (
    // The tab bar's screen insets the scroll view under the status bar by itself: no top inset here.
    <ScrollView
      ref={scroll}
      style={styles.root}
      contentInsetAdjustmentBehavior="automatic"
      automaticallyAdjustKeyboardInsets
      keyboardShouldPersistTaps="handled"
      keyboardDismissMode="interactive"
      showsVerticalScrollIndicator={false}
      contentContainerStyle={styles.content}
    >
      <Glow cover={cover} />
      <View style={styles.top}>
        <Text style={[type.display, { color: ink.text, flex: 1 }]}>Session</Text>
        {user ? <Avatar name={user.name ?? user.email ?? 'you'} seed={user.id} size={32} /> : null}
      </View>

      <View style={styles.body}>
        {!user ? (
          <AccountCard key={demo ?? 'account'} initialMode={demo === 'code' ? 'code' : 'name'} accent={accent} />
        ) : active ? (
          <Animated.View key="live" entering={fade}>
            <LiveView
              session={active.session}
              room={active.room}
              me={user.id}
              onLeave={(all) => (demo ? setDemo('lobby') : void leaveSession(all))}
            />
          </Animated.View>
        ) : (
          <Animated.View key="lobby" entering={fade} style={{ gap: space.xxl }}>
            <View style={styles.join}>
              <Text style={[type.heading, { color: ink.text }]}>Join a session</Text>
              <Text style={[type.bodyMedium, { color: ink.dim, marginTop: space.xs, marginBottom: space.l }]}>
                Enter the code a friend shared with you.
              </Text>
              <CodeField
                name="join"
                value={code}
                onChange={(c) => {
                  setCode(c);
                  setError(null);
                }}
                onSubmit={join}
              />
              {error ? (
                <Animated.Text entering={fade} style={[type.caption, { color: ink.danger, marginTop: space.m }]}>
                  {error}
                </Animated.Text>
              ) : null}
              <Press haptic="light" disabled={code.length !== 6 || busy !== null} onPress={join} style={[styles.primary, code.length !== 6 && styles.primaryOff]}>
                {busy === 'join' ? (
                  <ActivityIndicator color={ink.bg} />
                ) : (
                  <Text style={[type.body, { color: code.length === 6 ? ink.bg : ink.faint }]}>Join</Text>
                )}
              </Press>
            </View>

            <View style={{ gap: space.m }}>
              <Text style={[type.overline, styles.over]}>Start a session</Text>
              {MODES.map((m) => (
                <Press
                  key={m.mode}
                  haptic="light"
                  scale={0.98}
                  disabled={busy !== null}
                  accessibilityLabel={m.title}
                  onPress={() => run(m.mode, () => startSession(m.mode))}
                  style={styles.mode}
                >
                  <View style={styles.modeIcon}>
                    <Icon name={m.icon} size={22} />
                  </View>
                  <View style={{ flex: 1 }}>
                    <Text style={styles.modeTitle}>{m.title}</Text>
                    <Text style={[type.caption, styles.modeBody]}>{m.body}</Text>
                  </View>
                  <View style={styles.start}>
                    {busy === m.mode ? <ActivityIndicator color={ink.text} /> : <Text style={[type.label, { color: ink.text }]}>Start</Text>}
                  </View>
                </Press>
              ))}
            </View>

            <AccountRow id={user.id} name={user.name ?? user.email ?? 'you'} demo={demo} />
          </Animated.View>
        )}
      </View>
    </ScrollView>
  );
}

/** A wash of the playing cover's colour behind the top of the screen, fading into the page. */
function Glow({ cover }: { cover: string | null | undefined }) {
  const palette = useAnimatedPalette(cover);
  const tint = useAnimatedStyle(() => ({ backgroundColor: palette.background.value }));
  return (
    <View pointerEvents="none" style={styles.glow}>
      <Animated.View style={[fill, tint]} />
      <Fade colors={GLOW_FADE} positions={GLOW_STOPS} />
    </View>
  );
}

const clock = (ms: number) => {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};

/** Who is signed in, a code to sign in another device, and signing out. */
function AccountRow({ id, name, demo }: { id: string; name: string; demo: Demo | null }) {
  const [pair, setPair] = useState<{ code: string; until: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(Date.now());
  useEffect(() => setPair(demo === 'pair' ? { code: 'Q4XM7R', until: Date.now() + 272_000 } : null), [demo]);
  useEffect(() => {
    if (!pair) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [pair]);
  const show = async () => {
    setError(null);
    try {
      const p = await pairCode();
      setPair({ code: p.code, until: Date.now() + p.expires_in * 1000 });
    } catch (e) {
      setError(message(e));
    }
  };
  const open = pair !== null && pair.until > now;
  return (
    <View style={{ gap: space.m }}>
      <Text style={[type.overline, styles.over]}>Account</Text>
      <View style={styles.card}>
        <View style={styles.who}>
          <Avatar name={name} seed={id} size={44} />
          <View style={{ flex: 1 }}>
            <Text style={styles.modeTitle} numberOfLines={1}>
              {name}
            </Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>Your Kinora account</Text>
          </View>
        </View>
        {open ? (
          <Animated.View entering={fade} style={styles.pair}>
            <Text style={[type.body, { color: ink.text }]}>Sign in another device</Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: space.xs, marginBottom: space.l, lineHeight: 17 }]}>
              On it, open Session, tap “Already have an account? Use a code” and enter:
            </Text>
            <CodeCells value={pair.code} />
            <View style={styles.pairFoot}>
              <Text style={[type.caption, { color: ink.faint, flex: 1 }]}>Works once · expires in {clock(pair.until - now)}</Text>
              <Press onPress={() => setPair(null)} style={styles.textButton}>
                <Text style={[type.label, { color: ink.dim }]}>Hide</Text>
              </Press>
            </View>
          </Animated.View>
        ) : (
          <View style={styles.actions}>
            <Press haptic="light" onPress={show} style={[styles.action, { flex: 1 }]}>
              <Icon name="plus" size={14} />
              <Text style={[type.label, { color: ink.text }]}>Add a device</Text>
            </Press>
            <Press onPress={() => signOut()} style={styles.action}>
              <Text style={[type.label, { color: ink.dim }]}>Sign out</Text>
            </Press>
          </View>
        )}
        {error ? <Text style={[type.caption, { color: ink.danger, marginTop: space.m }]}>{error}</Text> : null}
      </View>
    </View>
  );
}

const fill = { position: 'absolute', top: 0, left: 0, right: 0, bottom: 0 } as const;
const GLASS = 'rgba(255,255,255,0.06)';
/** The glow reaches this far above the content (overscroll, status bar) and this far into it. */
const GLOW_ABOVE = 400;
const GLOW_BELOW = 460;
const GLOW_FADE = ['rgba(11,11,13,0.3)', 'rgba(11,11,13,0.3)', 'rgba(11,11,13,0.82)', ink.bg];
const GLOW_STOPS = [0, GLOW_ABOVE / (GLOW_ABOVE + GLOW_BELOW), 0.82, 1];
/** The web preview's tab bar floats over the top of the page; on the phone the tab screen insets the scroll view. */
const TOP = Platform.OS === 'web' ? 72 : space.s;

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  content: { paddingTop: TOP, paddingBottom: 160 },
  glow: { position: 'absolute', top: -GLOW_ABOVE, left: 0, right: 0, height: GLOW_ABOVE + GLOW_BELOW },
  top: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 44 },
  body: { paddingHorizontal: space.l, paddingTop: space.l },
  over: { color: ink.dim, marginLeft: space.xs },
  card: { padding: space.l, borderRadius: radius.sheet + 4, backgroundColor: GLASS },
  join: {
    padding: space.xl,
    borderRadius: 24,
    backgroundColor: 'rgba(255,255,255,0.08)',
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: 'rgba(255,255,255,0.12)',
  },
  primary: { height: 52, marginTop: space.l, borderRadius: radius.pill, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  primaryOff: { backgroundColor: 'rgba(255,255,255,0.1)' },
  mode: { flexDirection: 'row', alignItems: 'center', gap: space.m, padding: space.l, borderRadius: radius.sheet + 4, backgroundColor: GLASS },
  modeIcon: { width: 48, height: 48, borderRadius: 24, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  modeTitle: { fontFamily: font.heavy, fontSize: 17, letterSpacing: -0.2, color: ink.text },
  modeBody: { color: ink.dim, marginTop: 3, lineHeight: 16 },
  start: { minWidth: 62, height: 34, paddingHorizontal: 14, borderRadius: radius.pill, backgroundColor: ink.press, alignItems: 'center', justifyContent: 'center' },
  who: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  actions: { flexDirection: 'row', gap: space.s, marginTop: space.l },
  action: {
    height: 44,
    paddingHorizontal: space.l,
    borderRadius: radius.pill,
    backgroundColor: ink.tile,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 6,
  },
  pair: { marginTop: space.l, paddingTop: space.l, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  pairFoot: { flexDirection: 'row', alignItems: 'center', marginTop: space.s },
  textButton: { height: 36, paddingLeft: space.m, justifyContent: 'center' },
});
