import { Canvas, Group, Line, Path, Rect, Skia, vec, type SkPath } from '@shopify/react-native-skia';
import { Image } from 'expo-image';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Pressable, StyleSheet, Text, View, useWindowDimensions } from 'react-native';
import { useDerivedValue, useFrameCallback, useSharedValue } from 'react-native-reanimated';
import * as Kinora from '../modules/kinora';
import type { Deck, Decks as DecksNow, Waveform } from '../modules/kinora';
import { Icon } from './Icon';
import { clock, color } from './theme';

// The desktop Decks view's inks.
const ink = {
  kick: '#ff5a36',
  body: '#ffb454',
  air: '#eef5ff',
  drop: '#ff5a36',
  outro: '#b9c4d2',
  entry: '#5cccff',
  matched: '#57db9f',
  section: { intro: '#5cccff', build: '#ffd166', drop: '#ff5a36', break: '#b388ff', outro: '#8b98a8' } as Record<string, string>,
};

const LANE = 104;
const STRIP = 6;
/** Where the playhead stands, as a share of the lane's width. */
const PLAYHEAD = 0.34;
const ZOOMS = [10, 16, 24, 36, 54];

/** Both decks as they play: scrolling waveforms on their beat grids, the fade, sections, drop and outro. */
export function Decks() {
  const [now, setNow] = useState<DecksNow | null>(null);
  const [zoom, setZoom] = useState(2);
  const waves = useWaveforms(now);

  useEffect(() => {
    Kinora.watchDecks(true);
    const tick = () => setNow(Kinora.decks());
    tick();
    const timer = setInterval(tick, 200);
    return () => {
      clearInterval(timer);
      Kinora.watchDecks(false);
    };
  }, []);

  const pps = ZOOMS[zoom];
  const decks = now?.decks ?? [];
  if (decks.length !== 2) {
    return <Text style={styles.waiting}>Waiting for the decks…</Text>;
  }
  return (
    <View style={styles.root}>
      <DeckHead deck={decks[0]} name="A" />
      <Lane deck={decks[0]} wave={waves[decks[0].track?.id ?? '']} pps={pps} />
      <Mix now={now!} />
      <Lane deck={decks[1]} wave={waves[decks[1].track?.id ?? '']} pps={pps} />
      <DeckHead deck={decks[1]} name="B" />
      <View style={styles.zoomRow}>
        <Pressable hitSlop={10} onPress={() => setZoom((z) => Math.max(0, z - 1))} style={styles.zoom}>
          <Icon name="minus.magnifyingglass" size={16} tint={color.dim} />
        </Pressable>
        <Text style={styles.legend}>
          <Text style={{ color: ink.kick }}>■</Text> kick <Text style={{ color: ink.body }}>■</Text> body{' '}
          <Text style={{ color: ink.air }}>■</Text> air  ·  <Text style={{ color: ink.entry }}>▏</Text>entry{' '}
          <Text style={{ color: ink.drop }}>▏</Text>drop <Text style={{ color: ink.outro }}>▏</Text>outro
        </Text>
        <Pressable hitSlop={10} onPress={() => setZoom((z) => Math.min(ZOOMS.length - 1, z + 1))} style={styles.zoom}>
          <Icon name="plus.magnifyingglass" size={16} tint={color.dim} />
        </Pressable>
      </View>
    </View>
  );
}

/** Fetches each deck's waveform: once it grew by a few seconds, and when it is whole. */
function useWaveforms(now: DecksNow | null): Record<string, Waveform> {
  const [waves, setWaves] = useState<Record<string, Waveform>>({});
  const busy = useRef<Record<string, boolean>>({});
  const got = useRef<Record<string, { at: number; seconds: number; whole: boolean }>>({});
  const decks = now?.decks ?? [];
  useEffect(() => {
    const ids = decks.map((d) => d.track?.id).filter((id): id is string => !!id);
    for (const deck of decks) {
      const id = deck.track?.id;
      if (!id || busy.current[id] || deck.wave_seconds <= 0) continue;
      const had = got.current[id];
      const whole = deck.wave === 'whole';
      const due = !had || (whole && !had.whole) || (deck.wave_seconds - had.seconds >= 6 && Date.now() - had.at >= 3000);
      if (!due) continue;
      busy.current[id] = true;
      got.current[id] = { at: Date.now(), seconds: deck.wave_seconds, whole };
      Kinora.waveform(id).then((wave) => {
        busy.current[id] = false;
        if (wave && wave.count > 0) setWaves((w) => ({ ...w, [id]: wave }));
      });
    }
    // Keep the two on the decks only.
    setWaves((w) => {
      const keys = Object.keys(w);
      if (keys.every((k) => ids.includes(k))) return w;
      return Object.fromEntries(keys.filter((k) => ids.includes(k)).map((k) => [k, w[k]]));
    });
  }, [now]);
  return waves;
}

function DeckHead({ deck, name }: { deck: Deck; name: string }) {
  const t = deck.track;
  const bpm = deck.grid?.bpm ? deck.grid.bpm * deck.rate : deck.analysis?.bpm;
  const stretch = (deck.rate - 1) * 100;
  const heard = deck.role === 'live' || deck.role === 'outgoing';
  return (
    <View style={styles.head}>
      <View style={[styles.badge, heard && styles.badgeOn]}>
        <Text style={[styles.badgeText, heard && { color: color.bg }]}>{name}</Text>
      </View>
      {t?.cover ? <Image source={t.cover} style={styles.headCover} contentFit="cover" /> : <View style={styles.headCover} />}
      <View style={{ flex: 1 }}>
        <Text style={styles.headTitle} numberOfLines={1}>
          {t ? t.title : 'Empty'}
        </Text>
        <Text style={styles.headSub} numberOfLines={1}>
          {t ? `${roleName(deck.role)} · ${clock(deck.position)} / ${clock(deck.duration)}${waveNote(deck)}` : ' '}
        </Text>
      </View>
      <View style={styles.headRight}>
        <Text style={styles.bpm}>{bpm ? bpm.toFixed(1) : deck.beats_pending ? '…' : '–'}</Text>
        <Text style={styles.headSub}>{Math.abs(stretch) >= 0.05 ? `${stretch > 0 ? '+' : ''}${stretch.toFixed(1)}%` : 'BPM'}</Text>
      </View>
    </View>
  );
}

function roleName(role: string): string {
  return ({ live: 'Playing', outgoing: 'Going out', incoming: 'Coming in', next: 'Next', idle: 'Idle' } as Record<string, string>)[role] ?? role;
}

function waveNote(deck: Deck): string {
  switch (deck.wave) {
    case 'decoding':
      return ` · reading ${Math.round(deck.wave_seconds)} s`;
    case 'failed':
      return ' · no waveform';
    case 'no-stream':
      return ' · no stream yet';
    case 'too-long':
      return ' · too long to draw';
    default:
      return '';
  }
}

/** What stands between the lanes: the crossfader and how the beats line up. */
function Mix({ now }: { now: DecksNow }) {
  const { beat } = now;
  const mixing = now.phase === 'mixing';
  const fader = now.fader ?? (now.decks[1].role === 'live' ? 1 : 0);
  const verdict = mixing
    ? beat.matched
      ? beat.error_ms != null
        ? `beats ${beat.error_ms >= 0 ? '+' : ''}${beat.error_ms.toFixed(0)} ms`
        : 'beats matched'
      : 'free blend'
    : beat.bpm_in && beat.bpm_out
      ? `${beat.bpm_out.toFixed(1)} → ${beat.bpm_in.toFixed(1)} BPM`
      : now.phase;
  return (
    <View style={styles.mix}>
      <Text style={styles.mixSide}>A</Text>
      <View style={styles.fader}>
        <View style={[styles.faderKnob, { left: `${fader * 100}%` }]} />
      </View>
      <Text style={styles.mixSide}>B</Text>
      <Text style={[styles.verdict, mixing && beat.matched && { color: ink.matched }]} numberOfLines={1}>
        {mixing ? `${Math.round(now.mix * 100)}% · ` : ''}
        {verdict}
      </Text>
    </View>
  );
}

/** Seconds of waveform in one drawn piece: only the pieces on screen are drawn. */
const CHUNK = 8;

type Piece = { air: SkPath; body: SkPath; kick: SkPath };

/**
 * The waveform as columns of `1 / pps` seconds each, the three bands stacked from the middle, in
 * pieces of CHUNK seconds. Each piece is built as one SVG path string: one call into Skia per band
 * and piece, not one per column.
 */
function wavePieces(wave: Waveform | undefined, pps: number): Piece[] {
  if (!wave) return [];
  const perColumn = wave.perSecond / pps;
  const columns = Math.floor(wave.count / perColumn);
  const perPiece = Math.round(CHUNK * pps);
  const mid = LANE / 2;
  const half = LANE / 2 - 2;
  const b = wave.bins;
  const pieces: Piece[] = [];
  const rect = (x: number, h: number) => `M${x} ${(mid - h).toFixed(1)}h1v${(h * 2).toFixed(1)}h-1Z`;
  for (let p0 = 0; p0 < columns; p0 += perPiece) {
    let air = '', body = '', kick = '';
    for (let c = p0; c < Math.min(columns, p0 + perPiece); c++) {
      const from = Math.floor(c * perColumn);
      const to = Math.max(from + 1, Math.floor((c + 1) * perColumn));
      let amp = 0, low = 0, mi = 0, n = 0;
      for (let i = from; i < to; i++) {
        const a = b[i * 4];
        if (a === 0) continue;
        if (a > amp) amp = a;
        low += b[i * 4 + 1];
        mi += b[i * 4 + 2];
        n++;
      }
      if (n === 0) continue;
      const peak = (amp / 255) * half;
      // (Bands are curved so loud bass reads as the kick, not as the whole song.)
      const hBody = peak * Math.pow(Math.max(mi, low * 0.6) / n / 255, 1.6);
      const hKick = peak * Math.pow(low / n / 255, 2.4);
      air += rect(c, peak);
      if (hBody > 0.5) body += rect(c, hBody);
      if (hKick > 0.5) kick += rect(c, hKick);
    }
    const make = (d: string) => (d ? Skia.Path.MakeFromSVGString(d) : null) ?? Skia.Path.Make();
    pieces.push({ air: make(air), body: make(body), kick: make(kick) });
  }
  return pieces;
}

/** Beat lines (faint) and bar lines (brighter), over the whole track. */
function gridPaths(deck: Deck, pps: number): { beats: SkPath; bars: SkPath } {
  const beats = Skia.PathBuilder.Make();
  const bars = Skia.PathBuilder.Make();
  const done = () => ({ beats: beats.build(), bars: bars.build() });
  const grid = deck.grid;
  const duration = deck.duration ?? 0;
  if (!grid || !(grid.bpm > 30) || duration <= 0) return done();
  const period = 60 / grid.bpm;
  const downbeat = deck.analysis?.bars_sure ? deck.analysis.downbeat : grid.anchor;
  const first = grid.anchor - Math.floor(grid.anchor / period) * period;
  for (let t = first; t < duration; t += period) {
    const x = t * pps;
    const k = Math.round((t - downbeat) / period);
    const onBar = ((k % 4) + 4) % 4 === 0;
    (onBar ? bars : beats).moveTo(x, 0);
    (onBar ? bars : beats).lineTo(x, LANE);
  }
  return done();
}

function Lane({ deck, wave, pps }: { deck: Deck; wave: Waveform | undefined; pps: number }) {
  const { width: screen } = useWindowDimensions();
  const width = screen - 24;
  const playhead = width * PLAYHEAD;
  const pieces = useMemo(() => wavePieces(wave, pps), [wave, pps]);
  // Only the pieces on screen (and one either side, for the glide between readings).
  const first = Math.max(0, Math.floor((deck.position - playhead / pps) / CHUNK) - 1);
  const last = Math.floor((deck.position + (width - playhead) / pps) / CHUNK) + 1;
  const shownPieces = pieces.slice(first, last + 1);
  const grid = useMemo(() => gridPaths(deck, pps), [deck.grid?.bpm, deck.grid?.anchor, deck.analysis?.downbeat, deck.duration, pps]);

  // The playhead glides between readings, at the deck's rate while it plays.
  const base = useSharedValue(deck.position);
  const at = useSharedValue(Date.now());
  const rate = useSharedValue(deck.rate);
  const playing = useSharedValue(deck.state === 'playing');
  const shown = useSharedValue(deck.position);
  useEffect(() => {
    base.value = deck.position;
    at.value = Date.now();
    rate.value = deck.rate;
    playing.value = deck.state === 'playing';
  }, [deck.position, deck.rate, deck.state]);
  useFrameCallback(() => {
    'worklet';
    const ahead = playing.value ? ((Date.now() - at.value) / 1000) * rate.value : 0;
    shown.value = base.value + Math.min(ahead, 0.5);
  });
  const transform = useDerivedValue(() => [{ translateX: playhead - shown.value * pps }]);

  const sections = deck.analysis?.sections ?? [];
  const fade = deck.fade;
  const marker = (seconds: number | null | undefined, tint: string) =>
    seconds != null && seconds > 0 ? (
      <Line p1={vec(seconds * pps, 0)} p2={vec(seconds * pps, LANE + STRIP)} color={tint} strokeWidth={2} />
    ) : null;
  const heard = deck.role === 'live' || deck.role === 'outgoing';

  return (
    <Canvas style={{ width, height: LANE + STRIP + 2, alignSelf: 'center', opacity: deck.track ? 1 : 0.4 }}>
      <Rect x={0} y={0} width={width} height={LANE} color={color.raised} />
      <Group transform={transform}>
        {fade ? <Rect x={fade[0] * pps} y={0} width={(fade[1] - fade[0]) * pps} height={LANE} color="rgba(245,165,36,0.10)" /> : null}
        <Path path={grid.beats} style="stroke" strokeWidth={1} color="rgba(255,255,255,0.07)" />
        <Path path={grid.bars} style="stroke" strokeWidth={1} color="rgba(255,255,255,0.22)" />
        {shownPieces.map((piece, i) => (
          <Group key={first + i}>
            <Path path={piece.air} color={ink.air} opacity={heard ? 0.55 : 0.35} />
            <Path path={piece.body} color={ink.body} opacity={heard ? 0.9 : 0.6} />
            <Path path={piece.kick} color={ink.kick} opacity={heard ? 1 : 0.7} />
          </Group>
        ))}
        {sections.map((s, i) => (
          <Rect key={i} x={s.start * pps} y={LANE + 2} width={Math.max(1, (s.end - s.start) * pps - 1)} height={STRIP} color={ink.section[s.kind] ?? 'transparent'} />
        ))}
        {marker(deck.entry?.start, ink.entry)}
        {marker(deck.analysis?.drop, ink.drop)}
        {marker(deck.analysis?.outro, ink.outro)}
      </Group>
      <Line p1={vec(playhead, 0)} p2={vec(playhead, LANE)} color={color.text} strokeWidth={2} />
    </Canvas>
  );
}

const styles = StyleSheet.create({
  root: { paddingTop: 8, gap: 6 },
  waiting: { color: color.faint, textAlign: 'center', paddingTop: 60 },
  head: { flexDirection: 'row', alignItems: 'center', gap: 10, paddingHorizontal: 14, paddingVertical: 4 },
  badge: { width: 22, height: 22, borderRadius: 6, borderWidth: 1, borderColor: color.line, alignItems: 'center', justifyContent: 'center' },
  badgeOn: { backgroundColor: color.amber, borderColor: color.amber },
  badgeText: { color: color.dim, fontSize: 12, fontWeight: '800' },
  headCover: { width: 36, height: 36, borderRadius: 6, backgroundColor: color.raised },
  headTitle: { color: color.text, fontSize: 14, fontWeight: '600' },
  headSub: { color: color.dim, fontSize: 11, fontVariant: ['tabular-nums'] },
  headRight: { alignItems: 'flex-end' },
  bpm: { color: color.text, fontSize: 18, fontWeight: '700', fontVariant: ['tabular-nums'] },
  mix: { flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 14, paddingVertical: 6 },
  mixSide: { color: color.faint, fontSize: 11, fontWeight: '800' },
  fader: { width: 90, height: 4, borderRadius: 2, backgroundColor: color.line },
  faderKnob: { position: 'absolute', top: -5, width: 6, height: 14, marginLeft: -3, borderRadius: 2, backgroundColor: color.amber },
  verdict: { flex: 1, color: color.dim, fontSize: 12, textAlign: 'right', fontVariant: ['tabular-nums'] },
  zoomRow: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 14, paddingTop: 8, gap: 8 },
  zoom: { width: 32, height: 32, borderRadius: 16, backgroundColor: color.raised, alignItems: 'center', justifyContent: 'center' },
  legend: { flex: 1, color: color.faint, fontSize: 11, textAlign: 'center' },
});
