import { useRouter } from 'expo-router';
import { ScrollView as GHScrollView } from 'react-native-gesture-handler';
import { useEffect, useState } from 'react';
import { ScrollView, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import * as Haptics from 'expo-haptics';
import Animated, {
  Extrapolation,
  interpolate,
  useAnimatedRef,
  useAnimatedScrollHandler,
  useAnimatedReaction,
  useAnimatedStyle,
  useDerivedValue,
  useSharedValue,
  withSequence,
  withTiming,
  type SharedValue,
} from 'react-native-reanimated';
import { scheduleOnRN } from 'react-native-worklets';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import type { Snapshot, TrackView } from '../../modules/kinora';
import { toggleLike, useLiked } from '../data/library';
import { prefetchLyrics, useLyrics } from '../data/lyrics';
import { Decks } from '../Decks';
import { Icon } from '../Icon';
import { useSnap } from '../state/dj';
import { closePlayer, sheetProgress, useSheetLink } from '../state/sheet';
import { showSong } from '../state/songActions';
import { handedOver, shownDuration, shownTrack, useShownPosition } from '../state/handover';
import { Cover } from '../ui/Cover';
import { LyricsLines, LyricsNote } from '../ui/Lyrics';
import { MixSettings } from '../ui/MixSettings';
import { Ambient } from '../ui/Ambient';
import { PlayControls } from '../ui/PlayControls';
import { Press } from '../ui/Press';
import { Turntable } from '../ui/Turntable';
import { UpNext } from '../ui/UpNext';
import { WavyBar } from '../ui/WavyBar';
import { ease, ink, radius, space, type } from '../ui/tokens';
import { useAnimatedPalette, type AnimatedPalette } from '../ui/usePalette';
import { playing } from '../useDj';

export type PlayerView = 'player' | 'lyrics' | 'decks';

// Gesture-handler scroll views: they run together with the sheet's drag (which closes it from a page
// scrolled to the top) instead of swallowing it, as the native sheet's did with a pager inside.
const PagerScroll = Animated.createAnimatedComponent(GHScrollView);
const PageScroll = Animated.createAnimatedComponent(GHScrollView);

const VIEWS: { key: PlayerView; label: string }[] = [
  { key: 'player', label: 'Playing' },
  { key: 'lyrics', label: 'Lyrics' },
  { key: 'decks', label: 'Decks' },
];
const TAB_W = 84;

/**
 * The full player (a sheet: swipe it down). Three pages side by side, swiped between or picked in the
 * header: Playing, Lyrics, Decks. Its colours come from the cover and cross-fade with the swipe.
 */
export function PlayerScreen({ initial = 'player', ask = 0 }: { initial?: PlayerView; ask?: number }) {
  const snap = useSnap();
  const link = useSheetLink();
  // Open (any part of the sheet on screen): the decks poll the engine only then.
  const [open, setOpen] = useState(false);
  useAnimatedReaction(
    () => sheetProgress.value > 0.001,
    (on, was) => {
      if (on !== was) scheduleOnRN(setOpen, on);
    },
  );
  const insets = useSafeAreaInsets();
  const { width, height } = useWindowDimensions();
  const pager = useAnimatedRef<any>();
  const index = (v: PlayerView) => VIEWS.findIndex((x) => x.key === v);
  const [page, setPage] = useState(index(initial));
  const offset = useSharedValue(index(initial) * width);
  const [dragging, setDragging] = useState(false);
  const track = shownTrack(snap);
  const palette = useAnimatedPalette(track?.cover);
  const pos = useShownPosition(snap);
  // The next song's lyrics, ready for when the mix hands over.
  useEffect(() => prefetchLyrics(snap?.incoming ?? snap?.queue[0]), [snap?.incoming?.id, snap?.queue[0]?.id]);

  // The other pages mount once the sheet is up, not during its opening animation (or when swiped to).
  const [warm, setWarm] = useState(index(initial) !== 0);
  useEffect(() => {
    const t = setTimeout(() => setWarm(true), 450);
    return () => clearTimeout(t);
  }, []);
  const go = (i: number) => {
    pager.current?.scrollTo({ x: i * width, animated: true });
    setPage(i);
  };
  useEffect(() => go(index(initial)), [initial, ask]);

  const pagerX = link?.pagerX;
  const onScroll = useAnimatedScrollHandler((e) => {
    offset.value = e.contentOffset.x;
    if (pagerX) pagerX.value = e.contentOffset.x;
  });
  const at = useDerivedValue(() => offset.value / Math.max(width, 1));
  const ambient = useAnimatedStyle(() => ({ opacity: interpolate(at.value, [0, 1], [1, 0], Extrapolation.CLAMP) }));
  const lyricsBg = useAnimatedStyle(() => ({
    backgroundColor: palette.surface.value,
    opacity: interpolate(at.value, [0, 1, 2], [0, 1, 0], Extrapolation.CLAMP),
  }));
  const pill = useAnimatedStyle(() => ({ transform: [{ translateX: at.value * TAB_W }] }));

  if (!snap || !track) {
    return (
      <View style={[styles.root, styles.empty]}>
        <Text style={[type.heading, { color: ink.dim }]}>Nothing is playing</Text>
      </View>
    );
  }

  return (
    <View style={[styles.root, { backgroundColor: ink.bg }]}>
      <Animated.View pointerEvents="none" style={[StyleSheet.absoluteFill, ambient]}>
        <Ambient cover={track.cover} height={height * 0.95} />
      </Animated.View>
      <Animated.View pointerEvents="none" style={[StyleSheet.absoluteFill, lyricsBg]} />

      <View style={[styles.header, { paddingTop: insets.top + 4 }]}>
        <Press onPress={closePlayer} accessibilityLabel="Close the player" style={styles.headerButton}>
          <Icon name="chevron.down" size={20} />
        </Press>
        <View style={styles.tabs}>
          <Animated.View style={[styles.tabPill, pill]} />
          {VIEWS.map((v, i) => (
            <Press key={v.key} onPress={() => go(i)} haptic="select" scale={0.96} style={styles.tab} accessibilityLabel={v.label}>
              <Text style={[type.label, { color: page === i ? ink.bg : ink.text }]}>{v.label}</Text>
            </Press>
          ))}
        </View>
        <View style={styles.headerButton} />
      </View>

      <PagerScroll
        ref={pager}
        simultaneousWith={link?.pan ?? undefined}
        horizontal
        pagingEnabled
        scrollEnabled={!dragging}
        showsHorizontalScrollIndicator={false}
        directionalLockEnabled
        contentOffset={{ x: index(initial) * width, y: 0 }}
        onScroll={onScroll}
        scrollEventThrottle={16}
        onScrollBeginDrag={() => setWarm(true)}
        onMomentumScrollEnd={(e) => setPage(Math.round(e.nativeEvent.contentOffset.x / width))}
        style={{ flex: 1 }}
      >
        <View style={{ width }}>
          <NowPlaying snap={snap} pos={pos} palette={palette} onDragging={setDragging} onDj={() => go(2)} />
        </View>
        <View style={{ width }}>{warm || page === 1 ? <FullLyrics snap={snap} pos={pos} /> : null}</View>
        <View style={{ width }}>
          {/* The decks poll the engine: only while their page is shown. */}
          {page === 2 && open ? <DecksPage snap={snap} /> : null}
        </View>
      </PagerScroll>
    </View>
  );
}

function DecksPage({ snap }: { snap: Snapshot }) {
  const insets = useSafeAreaInsets();
  const link = useSheetLink();
  const y = link?.scrollY[2];
  const onScroll = useAnimatedScrollHandler((e) => {
    if (y) y.value = e.contentOffset.y;
  });
  return (
    <PageScroll
      simultaneousWith={link?.pan ?? undefined}
      bounces={false}
      onScroll={onScroll}
      scrollEventThrottle={16}
      showsVerticalScrollIndicator={false}
      contentContainerStyle={{ paddingBottom: insets.bottom + 40 }}
    >
      <Decks />
      <View style={{ paddingHorizontal: space.l, marginTop: space.l }}>
        <MixSettings snap={snap} />
      </View>
    </PageScroll>
  );
}

function NowPlaying({
  snap,
  pos,
  palette,
  onDragging,
  onDj,
}: {
  snap: Snapshot;
  pos: SharedValue<number>;
  palette: AnimatedPalette;
  onDragging: (on: boolean) => void;
  onDj: () => void;
}) {
  const { width, height } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const track = shownTrack(snap)!;
  const over = handedOver(snap);
  const next = snap.incoming ?? snap.queue[0];
  // As wide as the column, at most 44 % of the screen's height: the buttons and the queue's top stay in view.
  const deck = Math.min(width - space.xl * 2, height * 0.44, 420);
  const duration = shownDuration(snap);
  const progress = useDerivedValue(() => (duration > 0 ? pos.value / duration : 0), [duration]);
  const [dragging, setDragging] = useState(false);
  const isPlaying = playing(snap);
  const link = useSheetLink();
  const drag = (on: boolean) => {
    setDragging(on);
    onDragging(on);
    if (link) link.locked.value = on ? 1 : 0;
  };
  const y = link?.scrollY[0];
  const onScroll = useAnimatedScrollHandler((e) => {
    if (y) y.value = e.contentOffset.y;
  });

  return (
    <PageScroll
      simultaneousWith={link?.pan ?? undefined}
      bounces={false}
      onScroll={onScroll}
      scrollEventThrottle={16}
      scrollEnabled={!dragging}
      showsVerticalScrollIndicator={false}
      contentContainerStyle={{ paddingHorizontal: space.xl, paddingBottom: insets.bottom + 40 }}
    >
      <View style={styles.deck}>
        <Turntable
          size={deck}
          cover={track.cover}
          trackId={track.id}
          playing={isPlaying}
          progress={progress}
          accent={palette.accent}
          onPress={() => Kinora.send({ cmd: 'toggle' })}
        />
      </View>

      <View style={styles.namesRow}>
        <View style={styles.names}>
          <Text style={[type.title, { color: ink.text, fontSize: 22 }]} numberOfLines={1}>
            {track.title}
          </Text>
          <Text style={[type.bodyMedium, { color: ink.dim, fontSize: 16 }]} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
        <LikeButton track={track} accent={palette.accent} />
        <Press onPress={() => showSong(track, { kind: 'playing' })} accessibilityLabel="More for this song" style={styles.side} scale={0.88}>
          <Icon name="ellipsis.circle" size={26} tint={ink.dim} />
        </Press>
      </View>

      <View style={{ marginTop: space.l }}>
        <WavyBar
          pos={pos}
          duration={duration}
          playing={isPlaying}
          accent={palette.accent}
          onSeek={(seconds) => Kinora.send({ cmd: 'seek', seconds })}
        />
      </View>

      <View style={{ marginTop: space.m }}>
        <PlayControls
          playing={isPlaying}
          accent={palette.accent}
          canGoBack={snap.can_go_back}
          onPrevious={() => Kinora.send({ cmd: 'previous' })}
          onToggle={() => Kinora.send({ cmd: 'toggle' })}
          onNext={() => Kinora.send({ cmd: 'next' })}
        />
      </View>

      {snap.phase === 'mixing' && next && !over ? (
        <Press onPress={onDj} scale={0.98} style={styles.next} accessibilityLabel="Open the decks">
          <Cover url={next.cover} size={40} recyclingKey={next.id} />
          <View style={{ flex: 1, minWidth: 0 }}>
            <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
              Mixing into {next.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
              {Math.round(snap.mix * 100)}% through · {mixLine(snap)}
            </Text>
          </View>
          <View style={styles.mixTrack}>
            <View style={[styles.mixFill, { width: `${Math.round(snap.mix * 100)}%` }]} />
          </View>
        </Press>
      ) : (
        <DjChip snap={snap} accent={palette.accent} onPress={onDj} />
      )}

      {snap.queue.length > 0 ? (
        <View style={styles.section}>
          <UpNext queue={snap.queue} onDragging={drag} />
        </View>
      ) : null}
    </PageScroll>
  );
}

/** "DJ on · Blend · 4 bars": what the mixing does, a tap away from its settings (on the Decks page). */
function DjChip({ snap, accent, onPress }: { snap: Snapshot; accent: SharedValue<string>; onPress: () => void }) {
  const on = snap.fade_bars > 0;
  const dot = useAnimatedStyle(() => ({ backgroundColor: on ? accent.value : ink.faint }));
  const style = { auto: 'Auto', blend: 'Blend', filter: 'Filter', echo: 'Echo' }[snap.transition];
  return (
    <Press onPress={onPress} scale={0.97} style={styles.chip} accessibilityLabel="DJ settings">
      <Animated.View style={[styles.dot, dot]} />
      <Text style={[type.label, { color: ink.text }]}>{on ? 'DJ on' : 'DJ off'}</Text>
      <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
        {on ? `${style} · ${snap.fade_bars} bars${snap.match_beats ? ' · beats matched' : ''}` : 'cuts between songs'}
      </Text>
      <Icon name="chevron.right" size={12} tint={ink.faint} />
    </Press>
  );
}

/** The heart: keeps the song in Liked songs (synced), a pop of the cover's colour when on. */
function LikeButton({ track, accent }: { track: TrackView; accent: SharedValue<string> }) {
  const liked = useLiked(track.id);
  const pop = useSharedValue(1);
  const style = useAnimatedStyle(() => ({ transform: [{ scale: pop.value }] }));
  return (
    <Press
      onPress={() => {
        Haptics.impactAsync(liked ? Haptics.ImpactFeedbackStyle.Light : Haptics.ImpactFeedbackStyle.Medium);
        pop.value = withSequence(withTiming(0.8, { duration: 90, easing: ease }), withTiming(1, { duration: 160, easing: ease }));
        toggleLike(track);
      }}
      accessibilityLabel={liked ? 'Remove from Liked songs' : 'Add to Liked songs'}
      style={styles.side}
      scale={1}
    >
      <Animated.View style={style}>
        {liked ? <AccentHeart accent={accent} /> : <Icon name="heart" size={24} tint={ink.dim} />}
      </Animated.View>
    </Press>
  );
}

function AccentHeart({ accent }: { accent: SharedValue<string> }) {
  const [color, setColor] = useState(accent.value);
  useAnimatedReaction(
    () => accent.value,
    (c) => scheduleOnRN(setColor, c),
  );
  return <Icon name="heart.fill" size={24} tint={color} />;
}

function mixLine(snap: Snapshot): string {
  const bars = snap.fade_bars > 0 ? `${snap.fade_bars}-bar ${snap.transition === 'auto' ? 'mix' : snap.transition}` : 'Cut';
  const bpm = snap.beat.bpm_out && snap.beat.bpm_in ? ` · ${Math.round(snap.beat.bpm_out)} → ${Math.round(snap.beat.bpm_in)} BPM` : '';
  return bars + bpm;
}

function FullLyrics({ snap, pos }: { snap: Snapshot; pos: SharedValue<number> }) {
  const insets = useSafeAreaInsets();
  const shown = shownTrack(snap)!;
  const lyrics = useLyrics(shown);
  const colors = { past: 'rgba(255,255,255,0.6)', now: '#FFFFFF', next: 'rgba(0,0,0,0.5)' };
  const mixing = snap.phase === 'mixing' && snap.incoming && !handedOver(snap);
  return (
    <View style={{ flex: 1 }}>
      {!lyrics || lyrics.loading ? (
        <View style={styles.lyricsNote}>
          <LyricsNote title="Finding lyrics…" sub={`${shown.title} · ${shown.artist}`} color={colors.now} />
        </View>
      ) : lyrics.status === 'synced' ? (
        <LyricsLines lines={lyrics.lines} pos={pos} colors={colors} bottomInset={insets.bottom + 80} />
      ) : lyrics.status === 'plain' ? (
        <ScrollView contentContainerStyle={{ padding: space.xxl, paddingBottom: insets.bottom + 80 }}>
          <Text style={[type.heading, { color: colors.now, lineHeight: 30 }]}>{lyrics.plain}</Text>
        </ScrollView>
      ) : (
        <View style={styles.lyricsNote}>
          <LyricsNote
            title={lyrics.status === 'instrumental' ? 'Instrumental' : lyrics.status === 'none' ? 'No lyrics for this one' : 'Couldn’t load lyrics'}
            sub={lyrics.status === 'error' ? lyrics.message : `${shown.title} · ${shown.artist}`}
            color={colors.now}
          />
        </View>
      )}
      {mixing ? (
        <View style={[styles.handover, { bottom: insets.bottom + 16 }]}>
          <Icon name="circle.lefthalf.filled" size={16} />
          <Text style={[type.caption, { color: ink.text, flex: 1 }]} numberOfLines={2}>
            Mixing into {snap.incoming!.title}: its lyrics take over halfway through the mix.
          </Text>
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  empty: { alignItems: 'center', justifyContent: 'center', backgroundColor: ink.bg },
  // Darkens the cover colour towards the bottom of the page.
  shade: {
    position: "absolute", top: 0, left: 0, right: 0, bottom: 0,
    experimental_backgroundImage: 'linear-gradient(180deg, rgba(0,0,0,0) 0%, rgba(0,0,0,0.35) 40%, rgba(11,11,13,0.92) 75%, #0B0B0D 100%)',
  },
  header: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: space.m, paddingBottom: space.s },
  headerButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  tabs: { flex: 1, flexDirection: 'row', justifyContent: 'center' },
  tab: { width: TAB_W, height: 32, alignItems: 'center', justifyContent: 'center' },
  tabPill: {
    position: 'absolute',
    left: '50%',
    marginLeft: -TAB_W * 1.5,
    width: TAB_W,
    height: 32,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
  },
  chip: {
    marginTop: space.l,
    alignSelf: 'center',
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    height: 36,
    paddingHorizontal: 14,
    borderRadius: radius.pill,
    backgroundColor: 'rgba(255,255,255,0.08)',
  },
  dot: { width: 8, height: 8, borderRadius: 4 },
  deck: { alignItems: 'center', marginTop: space.m },
  centered: { textAlign: 'center' },
  namesRow: { marginTop: space.xl, flexDirection: 'row', alignItems: 'center' },
  names: { flex: 1, minWidth: 0, gap: 2, paddingRight: space.s },
  side: { width: 40, height: 44, alignItems: 'center', justifyContent: 'center' },
  next: {
    marginTop: space.l,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    padding: 10,
    borderRadius: radius.button,
    backgroundColor: 'rgba(255,255,255,0.1)',
    overflow: 'hidden',
  },
  mixTrack: { position: 'absolute', left: 0, right: 0, bottom: 0, height: 2, backgroundColor: 'rgba(255,255,255,0.15)' },
  mixFill: { height: 2, backgroundColor: ink.text },
  card: { marginTop: space.xxl, borderRadius: radius.sheet, padding: space.l, paddingBottom: space.xl },
  cardTitle: { color: ink.text, marginBottom: space.m },
  section: { marginTop: 28 },
  sectionTitle: { color: ink.text, marginBottom: space.s },
  lyricsNote: { padding: space.xxl, paddingTop: 40 },
  handover: {
    position: 'absolute',
    left: space.xl,
    right: space.xl,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    padding: space.m,
    borderRadius: radius.button,
    backgroundColor: 'rgba(0,0,0,0.3)',
  },
});
