import { requireOptionalNativeModule } from 'expo';
import Constants from 'expo-constants';
import { Image } from 'expo-image';
import { useRouter } from 'expo-router';
import { useEffect, useRef, useState } from 'react';
import { ActivityIndicator, Alert, Platform, StyleSheet, Text, View } from 'react-native';
import Animated, {
  Easing,
  FadeIn,
  FadeOut,
  interpolate,
  useAnimatedScrollHandler,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
} from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import type { Snapshot } from '../../modules/kinora';
import { ApiError, pairCode, signOut as signOutKinora, useAccount, type User } from '../api/client';
import { appIconSupported, setAppIcon, useAppIcon } from '../data/appIcon';
import { clearHistory, useHistory } from '../data/history';
import { checkForUpdate, describeUpdate, useOtaStatus } from '../data/ota';
import { clearPlays } from '../data/plays';
import { openRecap, openWhatsNew } from '../recap/open';
import { clearRecentSearches, useRecentSearches } from '../data/recents';
import { EMPTY_HOME } from '../data/useHome';
import { PublicRow, ShareRow } from './social/Privacy';
import { useMe } from '../social/hooks';
import { signInYouTube, signOutYouTube, useYouTubeSignedIn } from '../data/youtube';
import { Icon } from '../Icon';
import { useSnap } from '../state/dj';
import { Avatar } from '../ui/Avatar';
import { CodeCells } from '../ui/CodeField';
import { Group, Row, Section } from '../ui/InsetList';
import { Mark } from '../ui/Mark';
import { MixSettings } from '../ui/MixSettings';
import { Press } from '../ui/Press';
import { toast } from '../ui/Toast';
import { accents, ease, ink, motion, radius, space, type, type AccentName } from '../ui/tokens';

const fade = FadeIn.duration(motion.base).easing(ease);
const out = FadeOut.duration(motion.fast).easing(ease);

const BAR = 44;
/** Where the large title has scrolled under the bar: the small one takes over. */
const TITLE_GONE = 40;

/** What the mixing card shows when there is no engine to ask. */
const NO_ENGINE = { fade_bars: 4, transition: 'blend', energy: 'smooth', match_beats: true } as Snapshot;

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/** Asks before something that can't be undone. */
function confirm(title: string, message: string, action: string, run: () => void) {
  Alert.alert(title, message, [
    { text: 'Cancel', style: 'cancel' },
    { text: action, style: 'destructive', onPress: run },
  ]);
}

/**
 * Settings: the accounts (YouTube, Kinora), how the DJ mixes, the app's icon, what the phone keeps, and
 * what this build is. Opened from Home's avatar and Library's gear. For dev previews only: `demo` shows a
 * signed-in Kinora account with a pairing code, without a server, and `startAt` opens scrolled down.
 */
export function SettingsScreen({ demo, startAt }: { demo?: boolean; startAt?: number }) {
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const snap = useSnap();
  const real = useAccount();
  const user: User | null = demo ? { id: 'demo', email: null, name: 'nova' } : real;

  const y = useSharedValue(0);
  const onScroll = useAnimatedScrollHandler((e) => {
    y.value = e.contentOffset.y;
  });
  const small = useAnimatedStyle(() => ({ opacity: interpolate(y.value, [TITLE_GONE - 12, TITLE_GONE + 8], [0, 1], 'clamp') }));

  const scroller = useRef<Animated.ScrollView>(null);
  useEffect(() => {
    if (startAt) scroller.current?.scrollTo({ y: startAt, animated: false });
  }, [startAt]);

  const back = () => (router.canGoBack() ? router.back() : router.replace('/'));

  return (
    <View style={styles.root}>
      <Animated.ScrollView
        ref={scroller}
        onScroll={onScroll}
        scrollEventThrottle={16}
        showsVerticalScrollIndicator={false}
        contentContainerStyle={{ paddingTop: insets.top + BAR, paddingBottom: insets.bottom + space.huge }}
      >
        <Text style={[type.display, styles.title]} accessibilityRole="header">
          Settings
        </Text>

        <Section title="Accounts">
          <YouTubeGroup />
          <KinoraGroup user={user} demo={demo} onPickName={() => router.dismissTo('/session')} />
        </Section>

        {user ? <PrivacySection /> : null}

        <Section title="Your listening">
          <Group>
            <Row icon="sparkles" tint="#B98CFF" title="Kinora Wrapped" sub="Your top songs, artists and mixes" chevron onPress={() => openRecap()} />
            <Row icon="gift" tint="#FF9F5A" title="What's new" sub="This version's changes" chevron onPress={openWhatsNew} />
          </Group>
        </Section>

        <Section title="Mixing" note="The same controls as in the player. Kinora keeps them as you leave them.">
          {snap ? (
            <MixSettings snap={snap} style={styles.mix} />
          ) : (
            <View>
              <View pointerEvents="none" style={styles.off}>
                <MixSettings snap={NO_ENGINE} style={styles.mix} />
              </View>
              <Text style={[type.caption, styles.note]}>The DJ engine isn’t running, so these can’t be changed right now.</Text>
            </View>
          )}
        </Section>

        <IconSection />
        <StorageSection />
        <About />
      </Animated.ScrollView>

      <View style={[styles.bar, { paddingTop: insets.top, height: insets.top + BAR }]}>
        <Animated.View style={[StyleSheet.absoluteFill, styles.barFill, small]} />
        <Press onPress={back} haptic="select" accessibilityLabel="Back" hitSlop={8} style={styles.back}>
          <Icon name="chevron.left" size={16} weight="bold" />
        </Press>
        <Animated.Text style={[type.body, styles.barTitle, small]}>Settings</Animated.Text>
        <View style={styles.backSpace} />
      </View>
    </View>
  );
}

/** Who sees my music and what I play, and the accounts I blocked (the same switches as Edit profile). */
function PrivacySection() {
  const router = useRouter();
  const me = useMe();
  return (
    <Section title="Privacy" note="A private profile can still be found by name. People ask to follow, and you decide.">
      <Group>
        <PublicRow me={me} />
        <ShareRow me={me} />
        <Row icon="hand.raised" title="Blocked accounts" chevron onPress={() => router.push('/blocked')} />
      </Group>
    </Section>
  );
}

/** YouTube: what Home, the mixes and the playlists come from. */
function YouTubeGroup() {
  const signedIn = useYouTubeSignedIn();
  const [busy, setBusy] = useState(false);

  const signIn = async () => {
    if (busy) return;
    setBusy(true);
    await signInYouTube();
    setBusy(false);
  };
  const signOut = () =>
    confirm('Sign out of YouTube?', 'Kinora reads your Home, mixes and playlists with it. What you played here stays.', 'Sign out', async () => {
      await signOutYouTube();
      // Home's saved pages were that account's (Home drops its own copy when it sees the sign-out).
      Kinora.keep('home', EMPTY_HOME);
    });

  return (
    <Group>
      <Row
        icon="play.rectangle.fill"
        tint={YOUTUBE}
        title="YouTube"
        sub={signedIn ? 'Signed in: your Home, mixes and playlists' : 'Not signed in'}
        label={signedIn ? 'YouTube, signed in' : 'Sign in with YouTube'}
        onPress={signedIn ? undefined : signIn}
        trailing={
          signedIn ? (
            <Icon name="checkmark" size={14} tint={ink.dim} weight="bold" />
          ) : (
            <View style={styles.pill}>
              {busy ? <ActivityIndicator size="small" color={ink.bg} /> : <Text style={[type.label, { color: ink.bg }]}>Sign in</Text>}
            </View>
          )
        }
      />
      {signedIn ? <Row icon="rectangle.portrait.and.arrow.right" danger title="Sign out of YouTube" onPress={signOut} /> : null}
    </Group>
  );
}

/** Kinora's own account (a name): sessions with friends, and the same library on every device. */
function KinoraGroup({ user, demo, onPickName }: { user: User | null; demo?: boolean; onPickName: () => void }) {
  const router = useRouter();
  const [pairing, setPairing] = useState(!!demo);

  if (!user) {
    return (
      <Group>
        <Row
          icon="person.crop.circle"
          title="Kinora account"
          sub="Pick a name to mix with friends and keep your library on every device."
          chevron
          onPress={onPickName}
        />
      </Group>
    );
  }
  const name = user.name ?? user.email ?? 'You';
  return (
    <Group>
      <Row
        leading={<Avatar name={name} seed={user.id} size={30} />}
        title={name}
        sub="Kinora account · your profile"
        label="Your profile"
        chevron
        onPress={user.name ? () => router.push({ pathname: '/user/[name]', params: { name: user.name! } }) : undefined}
      />
      <View>
        <Row
          icon="iphone"
          title="Add a device"
          sub="A code that signs another device in to this account."
          trailing={<Icon name={pairing ? 'chevron.up' : 'chevron.down'} size={13} tint={ink.faint} weight="bold" />}
          onPress={() => setPairing((on) => !on)}
        />
        {pairing ? <PairCode demo={demo} /> : null}
      </View>
      <Row
        icon="rectangle.portrait.and.arrow.right"
        danger
        title="Sign out of Kinora"
        onPress={() =>
          confirm(`Sign out ${name}?`, 'This iPhone leaves the account. Your playlists and likes stay on it and on your other devices.', 'Sign out', () => {
            if (!demo) signOutKinora();
          })
        }
      />
    </Group>
  );
}

type Pair = { state: 'asking' } | { state: 'code'; code: string; until: number; life: number } | { state: 'failed'; why: string };

/** The pairing code and how long it is still good for (the server gives it 5 minutes, one use). */
function PairCode({ demo }: { demo?: boolean }) {
  const [pair, setPair] = useState<Pair>({ state: 'asking' });
  const [now, setNow] = useState(() => Date.now());
  const left = useSharedValue(1);

  const ask = async () => {
    setPair({ state: 'asking' });
    try {
      const got = demo ? { code: 'K7M2QX', expires_in: 300 } : await pairCode();
      setNow(Date.now());
      setPair({ state: 'code', code: got.code, until: Date.now() + got.expires_in * 1000, life: got.expires_in * 1000 });
    } catch (e) {
      setPair({ state: 'failed', why: e instanceof ApiError ? e.message : 'The code could not be made.' });
    }
  };
  useEffect(() => {
    ask();
  }, []);

  const until = pair.state === 'code' ? pair.until : 0;
  useEffect(() => {
    if (pair.state !== 'code') return;
    // The bar empties at a steady pace; the clock next to it ticks by the second.
    const remaining = Math.max(0, pair.until - Date.now());
    left.value = remaining / pair.life;
    left.value = withTiming(0, { duration: remaining, easing: Easing.linear });
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [until]);
  const bar = useAnimatedStyle(() => ({ width: `${left.value * 100}%` }));

  const seconds = pair.state === 'code' ? Math.max(0, Math.ceil((pair.until - now) / 1000)) : 0;
  const expired = pair.state === 'code' && seconds === 0;

  return (
    <Animated.View entering={fade} exiting={out} style={styles.pair}>
      {pair.state === 'asking' ? (
        <View style={styles.pairWait}>
          <ActivityIndicator color={ink.dim} />
        </View>
      ) : pair.state === 'failed' || expired ? (
        <View style={styles.pairWait}>
          <Text style={[type.bodyMedium, { color: ink.dim, textAlign: 'center' }]}>{pair.state === 'failed' ? pair.why : 'That code ran out.'}</Text>
          <Press onPress={ask} haptic="light" style={styles.pillButton}>
            <Text style={[type.label, { color: ink.bg }]}>{pair.state === 'failed' ? 'Try again' : 'New code'}</Text>
          </Press>
        </View>
      ) : (
        <>
          <View accessible accessibilityLabel={`Pairing code ${pair.code.split('').join(' ')}`}>
            <CodeCells value={pair.code} />
          </View>
          <View style={styles.track}>
            <Animated.View style={[styles.trackFill, bar]} />
          </View>
          <View style={styles.pairFoot}>
            <Text style={[type.caption, { color: ink.dim, flex: 1 }]}>On the other device: Friends, then “Use a code”.</Text>
            <Text style={[type.label, styles.clock]}>
              {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}
            </Text>
          </View>
        </>
      )}
    </Animated.View>
  );
}

const ICONS: { name: AccentName; label: string; sub: string; image: number }[] = [
  { name: 'mono', label: 'Mono', sub: 'Default', image: require('../../assets/brand/icon-mono.png') },
  { name: 'acid', label: 'Acid', sub: 'Lime', image: require('../../assets/brand/icon-acid.png') },
  { name: 'signal', label: 'Signal', sub: 'Red', image: require('../../assets/brand/icon-signal.png') },
];
const PAPER: number = require('../../assets/brand/icon-paper.png');
const TILE = 72;
/** iOS icons' corner: about 22.4% of the side, a continuous curve. */
const iconShape = (size: number) => ({ width: size, height: size, borderRadius: size * 0.224, borderCurve: 'continuous' as const });

function IconSection() {
  const current = useAppIcon();
  const pick = async (name: AccentName) => {
    const err = await setAppIcon(name);
    if (err) toast(err);
  };
  return (
    <Section title="App icon">
      <View style={styles.icons}>
        <View style={[styles.iconRow, !appIconSupported && styles.off]}>
          {ICONS.map((i) => (
            <IconTile key={i.name} icon={i} on={i.name === current} onPick={() => pick(i.name)} />
          ))}
        </View>
        <View style={styles.paper}>
          <Image source={PAPER} style={[iconShape(22), styles.paperIcon]} />
          <Text style={[type.caption, { color: ink.dim, flex: 1 }]}>
            {appIconSupported
              ? 'Mono follows your iPhone: it turns into Paper in Light mode.'
              : Platform.OS === 'ios'
                ? 'This build can’t change its icon yet: it needs the next build of Kinora.'
                : 'The icon can be changed on the iPhone.'}
          </Text>
        </View>
      </View>
    </Section>
  );
}

function IconTile({ icon, on, onPick }: { icon: (typeof ICONS)[number]; on: boolean; onPick: () => void }) {
  const accent = accents[icon.name];
  const shown = useAnimatedStyle(() => ({ opacity: withTiming(on ? 1 : 0, { duration: motion.fast, easing: ease }) }));
  return (
    <Press
      onPress={onPick}
      disabled={!appIconSupported}
      haptic="select"
      scale={0.96}
      accessibilityRole="button"
      accessibilityState={{ selected: on }}
      accessibilityLabel={`${icon.label} icon`}
      style={styles.iconTile}
    >
      <View style={styles.iconWrap}>
        <Animated.View style={[styles.ring, iconShape(TILE + 10), { borderColor: accent.accent }, shown]} />
        <Image source={icon.image} style={[iconShape(TILE), styles.iconImage]} />
        <Animated.View style={[styles.check, { backgroundColor: accent.accent }, shown]}>
          <Icon name="checkmark" size={11} tint={accent.onAccent} weight="heavy" />
        </Animated.View>
      </View>
      <Text style={[type.label, { color: on ? ink.text : ink.dim, marginTop: space.s }]}>{icon.label}</Text>
      <Text style={[type.caption, { color: ink.faint }]}>{icon.sub}</Text>
    </Press>
  );
}

/** What this phone keeps about what was played and searched. (The engine doesn't report its caches' size.) */
function StorageSection() {
  const history = useHistory();
  const recent = useRecentSearches();
  const played = history.tracks.length;
  const any = played + history.sources.length > 0;
  return (
    <Section title="Storage" note="Only on this iPhone. Your likes and playlists are not touched.">
      <Group>
        <Row
          icon="clock.arrow.circlepath"
          title="Clear listening history"
          sub={any ? `${plural(played, 'song')} played here` : 'Nothing played yet'}
          disabled={!any}
          onPress={() =>
            confirm('Clear listening history?', 'Played lately empties, on Home and in Library, Search forgets your artists, and Wrapped starts over.', 'Clear', () => {
              clearHistory();
              clearPlays();
              toast('Listening history cleared');
            })
          }
        />
        <Row
          icon="magnifyingglass"
          title="Clear recent searches"
          sub={recent.length === 0 ? 'None' : recent.length === 1 ? '1 search' : `${recent.length} searches`}
          disabled={recent.length === 0}
          onPress={() =>
            confirm('Clear recent searches?', 'The list under Search empties.', 'Clear', () => {
              clearRecentSearches();
              toast('Recent searches cleared');
            })
          }
        />
      </Group>
    </Section>
  );
}

/** "Kinora Dev" is the same app installed under a bundle id ending in .dev (scripts/ios-install.sh). */
function appName(): string {
  try {
    const id = requireOptionalNativeModule<{ devInfo?: () => { bundleId?: string } }>('Kinora')?.devInfo?.()?.bundleId;
    return id?.endsWith('.dev') ? 'Kinora Dev' : 'Kinora';
  } catch {
    return 'Kinora';
  }
}

function About() {
  const version = Constants.expoConfig?.version ?? '';
  const build = Constants.platform?.ios?.buildNumber;
  // Which JS this is: the one built into the app or an update fetched since, and the native build's id.
  const status = useOtaStatus();
  const update = describeUpdate(status);
  const check = async () => {
    const result = await checkForUpdate(true);
    toast(result === 'installed' ? 'Updated: close and reopen Kinora to use it' : result === 'failed' ? 'Could not check for updates' : 'Kinora is up to date');
  };
  return (
    <Section title="About">
      <View style={styles.about}>
        <Mark size={64} left="rgba(255,255,255,0.16)" right="rgba(255,255,255,0.34)" />
        <Text style={[type.title, { color: ink.text, marginTop: space.m }]}>{appName()}</Text>
        <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>
          {['Version', version, build ? `(${build})` : ''].filter(Boolean).join(' ')}
        </Text>
        {update ? (
          <Press accessibilityLabel="Check for updates" disabled={!status?.enabled} onPress={check} hitSlop={8}>
            <Text numberOfLines={1} style={[type.caption, { color: ink.faint, marginTop: 2, textAlign: 'center' }]}>{update}</Text>
          </Press>
        ) : null}
        <Text style={[type.caption, styles.credits]}>
          Two decks and a DJ that mixes for you. Music from YouTube, lyrics from LRCLIB. Made by Yessine.
        </Text>
      </View>
    </Section>
  );
}

const YOUTUBE = '#FF4E45';

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  title: { color: ink.text, paddingHorizontal: space.xl, marginTop: space.xs },
  bar: { position: 'absolute', top: 0, left: 0, right: 0, flexDirection: 'row', alignItems: 'center', paddingHorizontal: space.l },
  barFill: { backgroundColor: ink.bg, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: ink.line },
  back: { width: 36, height: 36, borderRadius: 18, backgroundColor: ink.elevated, alignItems: 'center', justifyContent: 'center' },
  backSpace: { width: 36 },
  barTitle: { flex: 1, textAlign: 'center', color: ink.text },
  off: { opacity: 0.45 },
  note: { color: ink.faint, marginTop: space.s, marginHorizontal: space.xs, lineHeight: 16 },
  mix: { borderRadius: radius.card, borderCurve: 'continuous' },
  pill: { height: 32, minWidth: 72, paddingHorizontal: space.l, borderRadius: radius.pill, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  pillButton: { height: 36, paddingHorizontal: space.xl, borderRadius: radius.pill, backgroundColor: ink.text, justifyContent: 'center' },
  pair: { paddingHorizontal: space.l, paddingBottom: space.l, paddingTop: space.xs, gap: space.m },
  pairWait: { minHeight: 96, alignItems: 'center', justifyContent: 'center', gap: space.m },
  track: { height: 3, borderRadius: 2, backgroundColor: ink.line, overflow: 'hidden' },
  trackFill: { height: 3, borderRadius: 2, backgroundColor: ink.text },
  pairFoot: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  clock: { color: ink.text, fontVariant: ['tabular-nums'] },
  icons: { borderRadius: radius.card, borderCurve: 'continuous', backgroundColor: ink.tile, paddingTop: space.xl },
  iconRow: { flexDirection: 'row', paddingHorizontal: space.s },
  iconTile: { flex: 1, alignItems: 'center' },
  iconWrap: { width: TILE + 10, height: TILE + 10, alignItems: 'center', justifyContent: 'center' },
  iconImage: { borderWidth: StyleSheet.hairlineWidth, borderColor: 'rgba(255,255,255,0.14)' },
  ring: { position: 'absolute', borderWidth: 2 },
  check: {
    position: 'absolute',
    right: -2,
    bottom: -2,
    width: 22,
    height: 22,
    borderRadius: 11,
    borderWidth: 2,
    borderColor: ink.elevated,
    alignItems: 'center',
    justifyContent: 'center',
  },
  paper: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: space.m,
    marginTop: space.l,
    paddingHorizontal: space.l,
    paddingVertical: space.m,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: ink.line,
  },
  paperIcon: { borderWidth: StyleSheet.hairlineWidth, borderColor: 'rgba(255,255,255,0.14)' },
  about: { borderRadius: radius.card, borderCurve: 'continuous', backgroundColor: ink.tile, alignItems: 'center', padding: space.xl },
  credits: { color: ink.faint, textAlign: 'center', marginTop: space.m, lineHeight: 16, maxWidth: 280 },
});
