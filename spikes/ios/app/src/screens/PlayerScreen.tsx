import { useRouter } from 'expo-router';
import { useEffect, useState } from 'react';
import { ScrollView, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import Animated, { useAnimatedStyle, type SharedValue } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import type { Snapshot } from '../../modules/kinora';
import { prefetchLyrics, useLyrics } from '../data/lyrics';
import { Decks } from '../Decks';
import { Icon } from '../Icon';
import { Queue, SettingsBody } from '../Player';
import { useSnap } from '../state/dj';
import { usePosition } from '../state/position';
import { clock } from '../theme';
import { Cover } from '../ui/Cover';
import { LyricsLines, LyricsNote, LyricsPeek } from '../ui/Lyrics';
import { Press } from '../ui/Press';
import { ink, radius, space, type } from '../ui/tokens';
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
  const bg = useAnimatedStyle(() => ({
    backgroundColor: view === 'lyrics' ? palette.surface.value : view === 'decks' ? ink.bg : palette.background.value,
  }));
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
      {view === 'player' ? <View pointerEvents="none" style={styles.shade} /> : null}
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
  const { width } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const track = snap.current!;
  const next = snap.incoming ?? snap.queue[0];
  const side = Math.min(width - space.xl * 2, 420);
  const muted = useAnimatedStyle(() => ({ color: palette.muted.value }));
  const surface = useAnimatedStyle(() => ({ backgroundColor: palette.surface.value }));
  const [dragging, setDragging] = useState(false);

  return (
    <ScrollView
      scrollEnabled={!dragging}
      showsVerticalScrollIndicator={false}
      contentContainerStyle={{ paddingHorizontal: space.xl, paddingBottom: insets.bottom + 40 }}
    >
      <Cover url={track.cover} size={side} radius={radius.button} recyclingKey={track.id} style={styles.cover} />

      <View style={styles.names}>
        <Text style={[type.title, { color: ink.text }]} numberOfLines={2}>
          {track.title}
        </Text>
        <Animated.Text style={[type.bodyMedium, { fontSize: 16 }, muted]} numberOfLines={1}>
          {track.artist}
        </Animated.Text>
      </View>

      <Seek snap={snap} pos={pos} muted={muted} />

      <View style={styles.controls}>
        <View style={styles.side} />
        <Press onPress={() => Kinora.send({ cmd: 'previous' })} haptic="light" accessibilityLabel="Previous" disabled={!snap.can_go_back} style={[styles.skip, !snap.can_go_back && { opacity: 0.4 }]}>
          <Icon name="backward.fill" size={30} />
        </Press>
        <Press onPress={() => Kinora.send({ cmd: 'toggle' })} haptic="medium" scale={0.94} accessibilityLabel={playing(snap) ? 'Pause' : 'Play'} style={styles.play}>
          <Icon name={playing(snap) ? 'pause.fill' : 'play.fill'} size={30} tint="#111113" />
        </Press>
        <Press onPress={() => Kinora.send({ cmd: 'next' })} haptic="light" accessibilityLabel="Mix into the next song now" style={styles.skip}>
          <Icon name="forward.fill" size={30} />
        </Press>
        <View style={styles.side} />
      </View>

      {next ? (
        <View style={styles.next}>
          <Cover url={next.cover} size={40} recyclingKey={next.id} />
          <View style={{ flex: 1, minWidth: 0 }}>
            <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
              {snap.phase === 'mixing' ? 'Mixing into ' : 'Next: '}
              {next.title}
            </Text>
            <Animated.Text style={[type.caption, muted]} numberOfLines={1}>
              {snap.phase === 'mixing' ? `${Math.round(snap.mix * 100)}% through the mix` : mixLine(snap)}
            </Animated.Text>
          </View>
          {snap.phase === 'mixing' ? (
            <View style={styles.mixTrack}>
              <View style={[styles.mixFill, { width: `${Math.round(snap.mix * 100)}%` }]} />
            </View>
          ) : null}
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
          <Text style={[type.heading, styles.sectionTitle]}>Up next</Text>
          <Queue queue={snap.queue} onDragging={setDragging} />
        </View>
      ) : null}

      <View style={styles.section}>
        <Text style={[type.heading, styles.sectionTitle]}>How it mixes</Text>
        <SettingsBody snap={snap} />
      </View>
    </ScrollView>
  );
}

function mixLine(snap: Snapshot): string {
  const bars = snap.fade_bars > 0 ? `${snap.fade_bars}-bar ${snap.transition === 'auto' ? 'mix' : snap.transition}` : 'Cut';
  const bpm = snap.beat.bpm_out && snap.beat.bpm_in ? ` · ${Math.round(snap.beat.bpm_out)} → ${Math.round(snap.beat.bpm_in)} BPM` : '';
  return bars + bpm;
}

function Seek({ snap, pos, muted }: { snap: Snapshot; pos: SharedValue<number>; muted: object }) {
  const duration = snap.duration ?? snap.current?.duration ?? 0;
  const [width, setWidth] = useState(1);
  const fill = useAnimatedStyle(() => ({ width: `${duration > 0 ? Math.min(100, (pos.value / duration) * 100) : 0}%` }));
  const knob = useAnimatedStyle(() => ({
    transform: [{ translateX: duration > 0 ? Math.min(1, pos.value / duration) * width - 6 : -6 }],
  }));
  return (
    <View style={styles.seek}>
      <Press
        scale={1}
        onLayout={(e) => setWidth(e.nativeEvent.layout.width)}
        onPress={(e) => {
          if (duration > 0) Kinora.send({ cmd: 'seek', seconds: (e.nativeEvent.locationX / width) * duration });
        }}
        style={styles.seekHit}
        accessibilityLabel="Seek"
      >
        <View style={styles.seekTrack}>
          <Animated.View style={[styles.seekFill, fill]} />
        </View>
        <Animated.View style={[styles.knob, knob]} />
      </Press>
      <View style={styles.times}>
        <Animated.Text style={[type.caption, muted, styles.tabular]}>{clock(snap.position)}</Animated.Text>
        <Animated.Text style={[type.caption, muted, styles.tabular]}>
          {duration > 0 ? `-${clock(Math.max(0, duration - snap.position))}` : ''}
        </Animated.Text>
      </View>
    </View>
  );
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
  cover: { alignSelf: 'center', marginTop: space.l, shadowColor: '#000', shadowOpacity: 0.45, shadowRadius: 24, shadowOffset: { width: 0, height: 16 } },
  names: { marginTop: 28, gap: 4 },
  seek: { marginTop: space.l },
  seekHit: { height: 24, justifyContent: 'center' },
  seekTrack: { height: 4, borderRadius: 2, backgroundColor: 'rgba(255,255,255,0.25)', overflow: 'hidden' },
  seekFill: { height: 4, backgroundColor: ink.text },
  knob: { position: 'absolute', left: 0, width: 12, height: 12, borderRadius: 6, backgroundColor: ink.text },
  times: { flexDirection: 'row', justifyContent: 'space-between', marginTop: 2 },
  tabular: { fontVariant: ['tabular-nums'] },
  controls: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', marginTop: space.m },
  side: { width: 44 },
  skip: { width: 60, height: 60, alignItems: 'center', justifyContent: 'center' },
  play: { width: 72, height: 72, borderRadius: 36, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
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
