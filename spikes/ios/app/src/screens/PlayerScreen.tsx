import { useRouter } from 'expo-router';
import { useEffect, useState } from 'react';
import { ScrollView, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import * as Haptics from 'expo-haptics';
import Animated, {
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
import { SettingsBody } from '../Player';
import { useSnap } from '../state/dj';
import { usePosition } from '../state/position';
import { Cover } from '../ui/Cover';
import { LyricsLines, LyricsNote, LyricsPeek } from '../ui/Lyrics';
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

const VIEWS: { key: PlayerView; label: string }[] = [
  { key: 'player', label: 'Playing' },
  { key: 'lyrics', label: 'Lyrics' },
  { key: 'decks', label: 'Decks' },
];

/** The full player (a sheet: swipe it down). Its colours come from the cover. */
export function PlayerScreen({ initial = 'player' }: { initial?: PlayerView }) {
  const snap = useSnap();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const [view, setView] = useState<PlayerView>(initial);
  useEffect(() => setView(initial), [initial]);
  const track = snap?.current;
  const palette = useAnimatedPalette(track?.cover);
  const pos = usePosition(snap);
  const { height } = useWindowDimensions();
  const bg = useAnimatedStyle(() => ({ backgroundColor: view === 'lyrics' ? palette.surface.value : ink.bg }));
  // The next song's lyrics, ready for when the mix hands over.
  useEffect(() => prefetchLyrics(snap?.incoming ?? snap?.queue[0]), [snap?.incoming?.id, snap?.queue[0]?.id]);

  if (!snap || !track) {
    return (
      <View style={[styles.root, styles.empty]}>
        <Text style={[type.heading, { color: ink.dim }]}>Nothing is playing</Text>
      </View>
    );
  }

  return (
    <Animated.View style={[styles.root, bg]}>
      {view === 'player' ? <Ambient cover={track.cover} height={height * 0.95} /> : null}
      <View style={[styles.header, { paddingTop: Math.max(insets.top - 34, 12) }]}>
        <Press onPress={() => router.back()} accessibilityLabel="Close the player" style={styles.headerButton}>
          <Icon name="chevron.down" size={20} />
        </Press>
        <View style={styles.segments}>
          {VIEWS.map((v) => (
            <Press key={v.key} onPress={() => setView(v.key)} haptic="select" style={[styles.segment, view === v.key && styles.segmentOn]}>
              <Text style={[type.label, { color: view === v.key ? ink.bg : ink.text }]}>{v.label}</Text>
            </Press>
          ))}
        </View>
        <View style={styles.headerButton} />
      </View>

      {view === 'player' ? (
        <NowPlaying snap={snap} pos={pos} palette={palette} onLyrics={() => setView('lyrics')} />
      ) : view === 'lyrics' ? (
        <FullLyrics snap={snap} pos={pos} />
      ) : (
        <View style={{ flex: 1 }}>
          <Decks />
        </View>
      )}
    </Animated.View>
  );
}

function NowPlaying({
  snap,
  pos,
  palette,
  onLyrics,
}: {
  snap: Snapshot;
  pos: SharedValue<number>;
  palette: AnimatedPalette;
  onLyrics: () => void;
}) {
  const { width, height } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const track = snap.current!;
  const next = snap.incoming ?? snap.queue[0];
  // As wide as the column, at most 44 % of the screen's height: the buttons and the queue's top stay in view.
  const deck = Math.min(width - space.xl * 2, height * 0.44, 420);
  const duration = snap.duration ?? track.duration ?? 0;
  const progress = useDerivedValue(() => (duration > 0 ? pos.value / duration : 0), [duration]);
  const surface = useAnimatedStyle(() => ({ backgroundColor: palette.surface.value }));
  const [dragging, setDragging] = useState(false);
  const isPlaying = playing(snap);
  const router = useRouter();

  return (
    <ScrollView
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
        <Press onPress={() => router.push('/add')} accessibilityLabel="Add to a playlist" style={styles.side} scale={0.88}>
          <Icon name="plus.circle" size={24} tint={ink.dim} />
        </Press>
        <View style={styles.names}>
          <Text style={[type.title, styles.centered, { color: ink.text, fontSize: 24 }]} numberOfLines={2}>
            {track.title}
          </Text>
          <Text style={[type.bodyMedium, styles.centered, { color: ink.dim, fontSize: 16 }]} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
        <LikeButton track={track} accent={palette.accent} />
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

      {snap.phase === 'mixing' && next ? (
        <View style={styles.next}>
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
        </View>
      ) : null}

      <Animated.View style={[styles.card, surface]}>
        <Press onPress={onLyrics} scale={0.99} accessibilityLabel="Open the lyrics">
          <Text style={[type.label, styles.cardTitle]}>Lyrics</Text>
          <PeekLyrics snap={snap} pos={pos} />
        </Press>
      </Animated.View>

      {snap.queue.length > 0 ? (
        <View style={styles.section}>
          <UpNext queue={snap.queue} onDragging={setDragging} />
        </View>
      ) : null}

      <View style={styles.section}>
        <Text style={[type.heading, styles.sectionTitle]}>How it mixes</Text>
        <SettingsBody snap={snap} />
      </View>
    </ScrollView>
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

function PeekLyrics({ snap, pos }: { snap: Snapshot; pos: SharedValue<number> }) {
  const lyrics = useLyrics(snap.current);
  const colors = { past: 'rgba(255,255,255,0.65)', now: '#FFFFFF', next: 'rgba(0,0,0,0.55)' };
  if (!lyrics || lyrics.loading) return <LyricsNote title="Finding lyrics…" color={colors.past} />;
  if (lyrics.status === 'synced') return <LyricsPeek lines={lyrics.lines} pos={pos} colors={colors} />;
  if (lyrics.status === 'plain')
    return (
      <Text style={[type.bodyMedium, { color: colors.now }]} numberOfLines={6}>
        {lyrics.plain}
      </Text>
    );
  if (lyrics.status === 'instrumental') return <LyricsNote title="Instrumental" color={colors.past} />;
  return <LyricsNote title="No lyrics for this one" color={colors.past} />;
}

function FullLyrics({ snap, pos }: { snap: Snapshot; pos: SharedValue<number> }) {
  const insets = useSafeAreaInsets();
  const lyrics = useLyrics(snap.current);
  const colors = { past: 'rgba(255,255,255,0.6)', now: '#FFFFFF', next: 'rgba(0,0,0,0.5)' };
  const mixing = snap.phase === 'mixing' && snap.incoming;
  return (
    <View style={{ flex: 1 }}>
      {!lyrics || lyrics.loading ? (
        <View style={styles.lyricsNote}>
          <LyricsNote title="Finding lyrics…" sub={`${snap.current!.title} · ${snap.current!.artist}`} color={colors.now} />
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
            sub={lyrics.status === 'error' ? lyrics.message : `${snap.current!.title} · ${snap.current!.artist}`}
            color={colors.now}
          />
        </View>
      )}
      {mixing ? (
        <View style={[styles.handover, { bottom: insets.bottom + 16 }]}>
          <Icon name="circle.lefthalf.filled" size={16} />
          <Text style={[type.caption, { color: ink.text, flex: 1 }]} numberOfLines={2}>
            Mixing into {snap.incoming!.title}: its lyrics take over when the mix is done.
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
  segments: { flex: 1, flexDirection: 'row', justifyContent: 'center', gap: 4 },
  segment: { height: 30, paddingHorizontal: 12, borderRadius: radius.pill, justifyContent: 'center' },
  segmentOn: { backgroundColor: ink.text },
  deck: { alignItems: 'center', marginTop: space.m },
  centered: { textAlign: 'center' },
  namesRow: { marginTop: space.xl, flexDirection: 'row', alignItems: 'center', gap: space.s },
  names: { flex: 1, minWidth: 0, gap: 4, alignItems: 'center' },
  side: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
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
