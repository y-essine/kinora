import * as Haptics from 'expo-haptics';
import { Image } from 'expo-image';
import { useState } from 'react';
import { Decks } from './Decks';
import { Modal, Pressable, ScrollView, StyleSheet, Switch, Text, View, type LayoutChangeEvent } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../modules/kinora';
import type { Command, Energy, Snapshot, Transition } from '../modules/kinora';
import { Icon } from './Icon';
import { clock, color } from './theme';
import { playing } from './useDj';

function send(command: Command) {
  Haptics.selectionAsync();
  Kinora.send(command);
}

/** The full player: cover, seek, controls, the mix, what comes next, how it mixes. */
export function Player({ snap, visible, onClose }: { snap: Snapshot | null; visible: boolean; onClose: () => void }) {
  const insets = useSafeAreaInsets();
  const track = snap?.current;
  const [view, setView] = useState<'player' | 'decks'>('player');
  return (
    <Modal visible={visible && !!track} animationType="slide" presentationStyle="pageSheet" onRequestClose={onClose}>
      {snap && track ? (
        <View style={styles.root}>
          <View style={styles.header}>
            <Pressable onPress={onClose} hitSlop={16} style={styles.grabber}>
              <View style={styles.grabberBar} />
            </Pressable>
            <View style={styles.views}>
              <Segments
                options={[
                  { value: 'player', label: 'Player' },
                  { value: 'decks', label: 'Decks' },
                ]}
                value={view}
                onPick={setView}
              />
            </View>
          </View>
        <ScrollView style={styles.root} contentContainerStyle={{ paddingBottom: insets.bottom + 32 }}>
          {view === 'decks' ? (
            <>
              <Decks />
              <View style={[styles.controls, { marginTop: 20 }]}>
                <Pressable hitSlop={12} disabled={!snap.can_go_back} onPress={() => send({ cmd: 'previous' })}>
                  <Icon name="backward.fill" size={30} tint={snap.can_go_back ? color.text : color.faint} />
                </Pressable>
                <Pressable hitSlop={12} style={styles.play} onPress={() => send({ cmd: 'toggle' })}>
                  <Icon name={playing(snap) ? 'pause.fill' : 'play.fill'} size={30} tint={color.bg} />
                </Pressable>
                <Pressable hitSlop={12} onPress={() => send({ cmd: 'next' })}>
                  <Icon name="forward.fill" size={30} />
                </Pressable>
              </View>
            </>
          ) : (
          <>
          <Image source={track.cover} style={styles.cover} contentFit="cover" transition={150} />
          <Text style={styles.title} numberOfLines={2}>
            {track.title}
          </Text>
          <Text style={styles.artist} numberOfLines={1}>
            {track.artist}
          </Text>
          <Seek snap={snap} />
          <View style={styles.controls}>
            <Pressable hitSlop={12} disabled={!snap.can_go_back} onPress={() => send({ cmd: 'previous' })}>
              <Icon name="backward.fill" size={30} tint={snap.can_go_back ? color.text : color.faint} />
            </Pressable>
            <Pressable hitSlop={12} style={styles.play} onPress={() => send({ cmd: 'toggle' })}>
              <Icon name={playing(snap) ? 'pause.fill' : 'play.fill'} size={30} tint={color.bg} />
            </Pressable>
            <Pressable hitSlop={12} onPress={() => send({ cmd: 'next' })}>
              <Icon name="forward.fill" size={30} />
            </Pressable>
          </View>
          <Mix snap={snap} />
          {snap.error ? <Text style={styles.error}>{snap.error}</Text> : null}
          <Settings snap={snap} />
          <Queue snap={snap} />
          </>
          )}
        </ScrollView>
        </View>
      ) : null}
    </Modal>
  );
}

function Seek({ snap }: { snap: Snapshot }) {
  const [width, setWidth] = useState(1);
  const duration = snap.duration ?? 0;
  const progress = duration > 0 ? Math.min(1, snap.position / duration) : 0;
  return (
    <View style={styles.seek}>
      <Pressable
        onLayout={(e: LayoutChangeEvent) => setWidth(e.nativeEvent.layout.width)}
        onPress={(e) => duration > 0 && send({ cmd: 'seek', seconds: (e.nativeEvent.locationX / width) * duration })}
        style={styles.seekHit}
      >
        <View style={styles.seekTrack}>
          <View style={[styles.seekFill, { width: `${progress * 100}%` }]} />
        </View>
      </Pressable>
      <View style={styles.times}>
        <Text style={styles.time}>{clock(snap.position)}</Text>
        <Text style={styles.time}>{clock(snap.duration)}</Text>
      </View>
    </View>
  );
}

/** The transition under way, or the beats of the current track. */
function Mix({ snap }: { snap: Snapshot }) {
  const { beat } = snap;
  const bpm = (v: number | null) => (v ? v.toFixed(1) : '–');
  const mixing = snap.phase === 'mixing' && snap.incoming;
  return (
    <View style={styles.card}>
      <Text style={styles.cardLabel}>{mixing ? 'MIXING IN' : 'NOW'}</Text>
      {mixing ? (
        <>
          <Text style={styles.cardTitle} numberOfLines={1}>
            {snap.incoming!.title}
          </Text>
          <View style={styles.mixTrack}>
            <View style={[styles.mixFill, { width: `${snap.mix * 100}%` }]} />
          </View>
        </>
      ) : null}
      <View style={styles.stats}>
        <Stat label="BPM" value={bpm(beat.bpm_out)} />
        {mixing ? <Stat label="IN" value={bpm(beat.bpm_in)} /> : null}
        {beat.stretch_percent != null && mixing ? (
          <Stat label="STRETCH" value={`${beat.stretch_percent > 0 ? '+' : ''}${beat.stretch_percent.toFixed(1)}%`} />
        ) : null}
        {mixing ? (
          <Stat
            label="BEATS"
            value={beat.matched ? (beat.error_ms != null ? `${beat.error_ms.toFixed(0)} ms` : 'matched') : 'free'}
            on={beat.matched}
          />
        ) : null}
      </View>
    </View>
  );
}

function Stat({ label, value, on }: { label: string; value: string; on?: boolean }) {
  return (
    <View style={styles.stat}>
      <Text style={styles.statLabel}>{label}</Text>
      <Text style={[styles.statValue, on && { color: color.amber }]}>{value}</Text>
    </View>
  );
}

function Segments<T extends string | number>({
  options,
  value,
  onPick,
}: {
  options: { value: T; label: string }[];
  value: T;
  onPick: (v: T) => void;
}) {
  return (
    <View style={styles.segments}>
      {options.map((o) => (
        <Pressable key={String(o.value)} onPress={() => onPick(o.value)} style={[styles.segment, o.value === value && styles.segmentOn]}>
          <Text style={[styles.segmentText, o.value === value && styles.segmentTextOn]}>{o.label}</Text>
        </Pressable>
      ))}
    </View>
  );
}

function Settings({ snap }: { snap: Snapshot }) {
  return (
    <View style={styles.card}>
      <Text style={styles.cardLabel}>MIXING</Text>
      <Text style={styles.setting}>Length</Text>
      <Segments
        options={[
          { value: 0, label: 'Cut' },
          { value: 4, label: '4 bars' },
          { value: 8, label: '8 bars' },
          { value: 16, label: '16 bars' },
        ]}
        value={snap.fade_bars}
        onPick={(bars) => send({ cmd: 'fadeBars', bars })}
      />
      <Text style={styles.setting}>Transition</Text>
      <Segments<Transition>
        options={[
          { value: 'auto', label: 'Auto' },
          { value: 'blend', label: 'Blend' },
          { value: 'filter', label: 'Filter' },
          { value: 'echo', label: 'Echo' },
        ]}
        value={snap.transition}
        onPick={(transition) => send({ cmd: 'transition', transition })}
      />
      <Text style={styles.setting}>Energy</Text>
      <Segments<Energy>
        options={[
          { value: 'smooth', label: 'Smooth' },
          { value: 'punchy', label: 'Punchy' },
        ]}
        value={snap.energy}
        onPick={(energy) => send({ cmd: 'energy', energy })}
      />
      <View style={styles.switchRow}>
        <Text style={styles.setting}>Match beats</Text>
        <Switch
          value={snap.match_beats}
          trackColor={{ true: color.amber, false: color.line }}
          onValueChange={(on) => send({ cmd: 'matchBeats', on })}
        />
      </View>
    </View>
  );
}

function Queue({ snap }: { snap: Snapshot }) {
  if (snap.queue.length === 0) return null;
  return (
    <View style={styles.card}>
      <Text style={styles.cardLabel}>UP NEXT</Text>
      {snap.queue.slice(0, 12).map((t, i) => (
        <View key={t.id} style={styles.qRow}>
          <Image source={t.cover} style={styles.qCover} contentFit="cover" />
          <View style={{ flex: 1 }}>
            <Text style={styles.qTitle} numberOfLines={1}>
              {t.title}
            </Text>
            <Text style={styles.qSub} numberOfLines={1}>
              {t.artist}
            </Text>
          </View>
          {i > 0 ? (
            <Pressable hitSlop={8} onPress={() => send({ cmd: 'moveTo', id: t.id, index: 0 })}>
              <Icon name="arrow.up.to.line" size={15} tint={color.dim} />
            </Pressable>
          ) : null}
          <Pressable hitSlop={8} onPress={() => send({ cmd: 'remove', id: t.id })}>
            <Icon name="xmark" size={14} tint={color.dim} />
          </Pressable>
        </View>
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: color.bg },
  grabber: { alignItems: 'center', paddingVertical: 10 },
  header: { paddingBottom: 8, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: color.line, backgroundColor: color.bg },
  views: { marginHorizontal: 60 },
  grabberBar: { width: 40, height: 5, borderRadius: 3, backgroundColor: color.line },
  cover: { alignSelf: 'center', width: '82%', aspectRatio: 1, borderRadius: 16, marginTop: 12, backgroundColor: color.raised },
  title: { color: color.text, fontSize: 22, fontWeight: '700', marginTop: 24, marginHorizontal: 24 },
  artist: { color: color.dim, fontSize: 16, marginTop: 4, marginHorizontal: 24 },
  seek: { marginHorizontal: 24, marginTop: 20 },
  seekHit: { paddingVertical: 10 },
  seekTrack: { height: 4, borderRadius: 2, backgroundColor: color.line, overflow: 'hidden' },
  seekFill: { height: 4, backgroundColor: color.amber },
  times: { flexDirection: 'row', justifyContent: 'space-between' },
  time: { color: color.faint, fontSize: 12, fontVariant: ['tabular-nums'] },
  controls: { flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 44, marginTop: 16 },
  play: { width: 72, height: 72, borderRadius: 36, backgroundColor: color.amber, alignItems: 'center', justifyContent: 'center' },
  error: { color: color.red, marginHorizontal: 24, marginTop: 12 },
  card: { marginHorizontal: 16, marginTop: 20, padding: 16, borderRadius: 14, backgroundColor: color.raised, gap: 8 },
  cardLabel: { color: color.faint, fontSize: 11, fontWeight: '700', letterSpacing: 1.2 },
  cardTitle: { color: color.text, fontSize: 15, fontWeight: '600' },
  mixTrack: { height: 3, borderRadius: 2, backgroundColor: color.line, overflow: 'hidden' },
  mixFill: { height: 3, backgroundColor: color.amber },
  stats: { flexDirection: 'row', gap: 24, marginTop: 4 },
  stat: { gap: 2 },
  statLabel: { color: color.faint, fontSize: 10, fontWeight: '700', letterSpacing: 1 },
  statValue: { color: color.text, fontSize: 17, fontWeight: '600', fontVariant: ['tabular-nums'] },
  setting: { color: color.dim, fontSize: 13, marginTop: 6 },
  segments: { flexDirection: 'row', backgroundColor: color.bg, borderRadius: 10, padding: 3, gap: 3 },
  segment: { flex: 1, paddingVertical: 8, borderRadius: 8, alignItems: 'center' },
  segmentOn: { backgroundColor: color.line },
  segmentText: { color: color.dim, fontSize: 13, fontWeight: '600' },
  segmentTextOn: { color: color.amber },
  switchRow: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' },
  qRow: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 4 },
  qCover: { width: 40, height: 40, borderRadius: 6, backgroundColor: color.line },
  qTitle: { color: color.text, fontSize: 14, fontWeight: '600' },
  qSub: { color: color.dim, fontSize: 12 },
});
