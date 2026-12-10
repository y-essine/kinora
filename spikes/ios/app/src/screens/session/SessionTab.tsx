import type { SymbolViewProps } from 'expo-symbols';
import { useEffect, useMemo, useRef, useState, type ComponentRef } from 'react';
import { ActivityIndicator, Alert, Platform, ScrollView, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeIn, useAnimatedStyle } from 'react-native-reanimated';
import { enterCode, leaveSession, resumeSession, startSession, useActiveSession } from '../../api/activeSession';
import { pairCode, signOut, useAccount } from '../../api/client';
import type { Mode } from '../../api/session';
import { useRouter } from 'expo-router';
import { useDevScreens } from '../../dev/devNav';
import { useFriendsNow, useUnread } from '../../social/hooks';
import { FriendsNowRow } from '../social/FriendsNow';
import { Icon } from '../../Icon';
import { useSnap } from '../../state/dj';
import { shownTrack } from '../../state/handover';
import { Avatar } from '../../ui/Avatar';
import { CodeCells, CodeField } from '../../ui/CodeField';
import { Fade } from '../../ui/Fade';
import { Press } from '../../ui/Press';
import { ease, font, ink, motion, radius, space, type } from '../../ui/tokens';
import { useAnimatedPalette, usePalette } from '../../ui/usePalette';
import { AccountCard, message } from './AccountCard';
import { DEMO_USER, demoOf, demoSession, type Demo } from './demo';
import { LiveView, MODE_NAME } from './LiveView';

/** Leaving: a guest just goes; the host ends it for everyone, after a confirmation. */
function leave(all: boolean) {
  if (!all) return void leaveSession(false);
  Alert.alert('End the session?', 'Everyone in it is let go.', [
    { text: 'Cancel', style: 'cancel' },
    { text: 'End for everyone', style: 'destructive', onPress: () => void leaveSession(true) },
  ]);
}

const MODES: { mode: Mode; icon: SymbolViewProps['name']; title: string; body: string }[] = [
  { mode: 'listen', icon: 'headphones', title: 'Listen together', body: 'Everyone hears the same thing, each on their own phone.' },
  { mode: 'party', icon: 'person.3', title: 'Party', body: 'Friends add songs and vote. This phone plays.' },
  { mode: 'remote', icon: 'appletvremote.gen4', title: 'Remote', body: 'Run this phone’s Kinora from another of your devices.' },
];

const fade = FadeIn.duration(motion.base).easing(ease);

/** The Friends tab: sign in to Kinora, what friends play, start or join a session, then the live room. */
export function SessionTab() {
  const account = useAccount();
  const real = useActiveSession();
  const cover = shownTrack(useSnap())?.cover;
  const accent = usePalette(cover).accent;
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  const [busy, setBusy] = useState<Mode | 'join' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState('');

  // Dev: `?screen=session&demo=live` (or `kdev nav session demo=live`) shows a state without a server.
  const [demo, setDemo] = useState<Demo | null>(null);
  const [demoChat, setDemoChat] = useState(false);
  useDevScreens({
    session: (p) => {
      if (!__DEV__) return;
      setDemoChat(!!p.chat);
      setDemo(demoOf(p.demo));
      if (p.y) setTimeout(() => scroll.current?.scrollTo({ y: Number(p.y), animated: false }), 300);
    },
  });
  const demoRoom = useMemo(() => (demo && !['signedout', 'code', 'lobby', 'pair'].includes(demo) ? demoSession(demo) : null), [demo]);

  const user = demo ? (demo === 'signedout' || demo === 'code' ? null : DEMO_USER) : account;
  const active = demo ? demoRoom : real ? { session: real.session, room: real.live, sync: real.sync } : null;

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
  const join = (c = code) => {
    if (c.length === 6) void run('join', () => enterCode(c));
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
      <View style={[styles.top, styles.topRow]}>
        <Text style={[type.display, { color: ink.text, flex: 1 }]} numberOfLines={1}>
          {user && active ? MODE_NAME[active.session.mode] : 'Friends'}
        </Text>
        {user && !active ? <SocialButtons /> : null}
        {user && active ? (
          <Press
            haptic="light"
            onPress={() => (demo ? setDemo('lobby') : leave(active.session.host === user.id))}
            accessibilityLabel={active.session.host === user.id ? 'End session' : 'Leave session'}
            style={styles.leaveTop}
          >
            <Text style={[type.label, { color: ink.danger }]}>{active.session.host === user.id ? 'End' : 'Leave'}</Text>
          </Press>
        ) : null}
      </View>

      <View style={styles.body}>
        {!user ? (
          <AccountCard key={demo ?? 'account'} initialMode={demo === 'code' ? 'code' : 'name'} accent={accent} />
        ) : active ? (
          <Animated.View key="live" entering={fade}>
            <LiveView
              key={`${demo}${demoChat}`}
              session={active.session}
              room={active.room}
              sync={active.sync}
              me={user.id}
              startInChat={demo ? demoChat : false}
              onLeave={(all) => (demo ? setDemo('lobby') : leave(all))}
            />
          </Animated.View>
        ) : (
          <Animated.View key="lobby" entering={fade}>
            <FriendsSection />
            <Text style={[type.heading, styles.section, { marginBottom: space.s }]}>Sessions</Text>
            {/* Joining needs no button: the sixth character joins. */}
            <Text style={[type.bodyMedium, styles.lead]}>Got a code from a friend? Enter it to join their session.</Text>
            <CodeField
              name="join"
              value={code}
              onChange={(c) => {
                setCode(c);
                setError(null);
                if (c.length === 6 && c !== code) join(c);
              }}
              onSubmit={() => join()}
            />
            <View style={styles.joinFoot}>
              {busy === 'join' ? (
                <>
                  <ActivityIndicator color={ink.dim} size="small" />
                  <Text style={[type.caption, { color: ink.dim }]}>Joining…</Text>
                </>
              ) : error ? (
                <Animated.Text entering={fade} style={[type.caption, { color: ink.danger }]}>
                  {error}
                </Animated.Text>
              ) : null}
            </View>

            <Text style={[type.heading, styles.section]}>Start one</Text>
            {MODES.map((m, i) => (
              <Press
                key={m.mode}
                haptic="light"
                scale={0.99}
                disabled={busy !== null}
                accessibilityLabel={m.title}
                onPress={() => run(m.mode, () => startSession(m.mode))}
                style={[styles.mode, i > 0 && styles.ruled]}
              >
                <View style={styles.modeIcon}>
                  <Icon name={m.icon} size={22} />
                </View>
                <View style={{ flex: 1 }}>
                  <Text style={styles.modeTitle}>{m.title}</Text>
                  <Text style={[type.caption, styles.modeBody]}>{m.body}</Text>
                </View>
                {busy === m.mode ? <ActivityIndicator color={ink.dim} size="small" /> : <Icon name="chevron.right" size={13} tint={ink.faint} />}
              </Press>
            ))}

            <AccountRow id={user.id} name={user.name ?? user.email ?? 'you'} demo={demo} />
          </Animated.View>
        )}
      </View>
    </ScrollView>
  );
}

/** Top right of the tab: find people (a dot when someone asked to follow) and the inbox (a dot when unread). */
function SocialButtons() {
  const router = useRouter();
  const unread = useUnread();
  return (
    <View style={styles.social}>
      <Press onPress={() => router.push('/people')} haptic="select" accessibilityLabel="Find people" hitSlop={4} style={styles.socialButton}>
        <Icon name="person.badge.plus" size={21} />
        {unread.follow_requests > 0 ? <View style={styles.socialDot} /> : null}
      </Press>
      <Press onPress={() => router.push('/messages')} haptic="select" accessibilityLabel="Messages" hitSlop={4} style={styles.socialButton}>
        <Icon name="paperplane" size={21} />
        {unread.messages + unread.requests > 0 ? <View style={styles.socialDot} /> : null}
      </Press>
    </View>
  );
}

/** What the people I follow play (tap a cover to play the same song), or the way to find some. */
function FriendsSection() {
  const router = useRouter();
  const friends = useFriendsNow();
  if (friends === null) return null;
  if (friends.length === 0) {
    return (
      <Press onPress={() => router.push('/people')} haptic="select" scale={0.985} accessibilityLabel="Find people" style={styles.find}>
        <View style={styles.findIcon}>
          <Icon name="person.badge.plus" size={20} />
        </View>
        <View style={{ flex: 1 }}>
          <Text style={[type.body, { color: ink.text }]}>Find people</Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>Follow friends to see what they’re playing.</Text>
        </View>
        <Icon name="chevron.right" size={13} tint={ink.faint} />
      </Press>
    );
  }
  return (
    <Animated.View entering={fade} style={styles.friends}>
      <Text style={[type.heading, styles.friendsTitle]}>Listening</Text>
      <FriendsNowRow friends={friends} />
    </Animated.View>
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
  const router = useRouter();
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
    <View style={styles.account}>
      <View style={styles.who}>
        <Press onPress={() => router.push({ pathname: '/user/[name]', params: { name } })} scale={0.98} accessibilityLabel="Your profile" style={styles.me}>
          <Avatar name={name} seed={id} size={36} />
          <View style={{ flexShrink: 1 }}>
            <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
              {name}
            </Text>
            <Text style={[type.caption, { color: ink.dim }]}>Your profile</Text>
          </View>
        </Press>
        {open ? null : (
          <Press haptic="light" onPress={show} style={styles.textButton}>
            <Text style={[type.label, { color: ink.text }]}>Add a device</Text>
          </Press>
        )}
        <Press onPress={() => signOut()} style={styles.textButton}>
          <Text style={[type.label, { color: ink.dim }]}>Sign out</Text>
        </Press>
      </View>
      {open ? (
        <Animated.View entering={fade} style={{ marginTop: space.m }}>
          <Text style={[type.bodyMedium, styles.pairHint]}>
            On the other device, open Friends, tap “Already have an account? Use a code” and enter:
          </Text>
          <CodeCells value={pair.code} />
          <View style={styles.pairFoot}>
            <Text style={[type.caption, { color: ink.faint, flex: 1 }]}>Works once · expires in {clock(pair.until - now)}</Text>
            <Press onPress={() => setPair(null)} style={styles.textButton}>
              <Text style={[type.label, { color: ink.dim }]}>Hide</Text>
            </Press>
          </View>
        </Animated.View>
      ) : null}
      {error ? <Text style={[type.caption, { color: ink.danger, marginTop: space.s }]}>{error}</Text> : null}
    </View>
  );
}

const fill = { position: 'absolute', top: 0, left: 0, right: 0, bottom: 0 } as const;
/** The glow reaches this far above the content (overscroll, status bar) and this far into it. */
const GLOW_ABOVE = 400;
const GLOW_BELOW = 460;
const GLOW_FADE = ['rgba(11,11,13,0.3)', 'rgba(11,11,13,0.3)', 'rgba(11,11,13,0.82)', ink.bg];
const GLOW_STOPS = [0, GLOW_ABOVE / (GLOW_ABOVE + GLOW_BELOW), 0.82, 1];
/** The web preview's tab bar floats over the top of the page; on the phone the tab screen insets the scroll view. */
const TOP = Platform.OS === 'web' ? 72 : space.s;

const styles = StyleSheet.create({
  topRow: { flexDirection: 'row', alignItems: 'center', gap: 12 },
  leaveTop: { height: 34, paddingHorizontal: 14, borderRadius: radius.pill, backgroundColor: 'rgba(255,107,94,0.14)', justifyContent: 'center' },
  root: { flex: 1, backgroundColor: ink.bg },
  content: { paddingTop: TOP, paddingBottom: 160 },
  glow: { position: 'absolute', top: -GLOW_ABOVE, left: 0, right: 0, height: GLOW_ABOVE + GLOW_BELOW },
  top: { justifyContent: 'center', paddingHorizontal: space.l, height: 44 },
  body: { paddingHorizontal: space.l, paddingTop: space.s },

  lead: { color: ink.dim, marginBottom: space.l, lineHeight: 21 },
  joinFoot: { flexDirection: 'row', alignItems: 'center', gap: space.s, minHeight: 20, marginTop: space.m },
  section: { color: ink.text, marginTop: space.m, marginBottom: space.xs },
  mode: { flexDirection: 'row', alignItems: 'center', gap: space.l, paddingVertical: space.l },
  ruled: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  modeIcon: { width: 28, alignItems: 'center' },
  modeTitle: { fontFamily: font.heavy, fontSize: 17, letterSpacing: -0.2, color: ink.text },
  modeBody: { color: ink.dim, marginTop: 3, lineHeight: 16 },

  account: { marginTop: space.xl, paddingTop: space.l, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  who: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  me: { flex: 1, flexDirection: 'row', alignItems: 'center', gap: space.m, minHeight: 44 },
  social: { flexDirection: 'row', alignItems: 'center', gap: space.xs },
  socialButton: { width: 40, height: 44, alignItems: 'flex-end', justifyContent: 'center' },
  socialDot: { position: 'absolute', top: 9, right: -5, width: 8, height: 8, borderRadius: 4, backgroundColor: ink.text },
  // The row of covers runs edge to edge: out of the body's side padding.
  friends: { marginHorizontal: -space.l, marginBottom: space.m },
  friendsTitle: { color: ink.text, paddingHorizontal: space.l, marginBottom: space.m, marginTop: space.xs },
  find: { flexDirection: 'row', alignItems: 'center', gap: space.m, padding: space.m, borderRadius: radius.button, backgroundColor: ink.tile, marginBottom: space.m },
  findIcon: { width: 40, height: 40, borderRadius: 20, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  textButton: { height: 44, paddingLeft: space.m, justifyContent: 'center' },
  pairHint: { color: ink.dim, marginBottom: space.l, lineHeight: 21 },
  pairFoot: { flexDirection: 'row', alignItems: 'center', marginTop: space.xs },
});
