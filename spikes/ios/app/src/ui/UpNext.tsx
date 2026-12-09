import * as Haptics from 'expo-haptics';
import { memo, useEffect, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { GestureDetector, useExclusiveGestures, usePanGesture, useTapGesture } from 'react-native-gesture-handler';
import Animated, { useAnimatedStyle, useSharedValue, withTiming, type SharedValue } from 'react-native-reanimated';
import { scheduleOnRN } from 'react-native-worklets';
import * as Kinora from '../../modules/kinora';
import type { TrackView } from '../../modules/kinora';
import { registerPress } from '../dev/registry';
import { clock } from '../theme';
import { Cover } from './Cover';
import { Press } from './Press';
import { Icon } from '../Icon';
import { showSong } from '../state/songActions';
import { ease, ink, motion, space, type } from './tokens';

const ROW = 60;
const SHOWN = 30;

/**
 * Up next (as on the desktop DJ page): the number queued, then rows of artwork, title, artist and
 * length. Tap a row to mix into it now; hold and drag to move it.
 */
export const UpNext = memo(
  function UpNext({ queue, onDragging }: { queue: TrackView[]; onDragging: (on: boolean) => void }) {
    const [order, setOrder] = useState<string[] | null>(null);
    const from = useSharedValue(-1);
    const to = useSharedValue(-1);
    const dy = useSharedValue(0);
    const items = queue.slice(0, SHOWN);
    if (items.length === 0) return null;
    const byId = new Map(items.map((t) => [t.id, t]));
    const shown =
      order && order.length === items.length && order.every((id) => byId.has(id))
        ? order.map((id) => byId.get(id)!)
        : items;

    const move = (id: string, index: number) => {
      const next = shown.map((t) => t.id).filter((x) => x !== id);
      next.splice(index, 0, id);
      setOrder(next);
      Kinora.send({ cmd: 'moveTo', id, index });
    };

    return (
      <View>
        <View style={styles.head}>
          <Text style={[type.heading, { color: ink.text }]}>Up next</Text>
          <Text style={[type.label, { color: ink.dim }]}>{queue.length}</Text>
        </View>
        <View style={{ height: shown.length * ROW }}>
          {shown.map((t, i) => (
            <Row key={t.id} track={t} index={i} count={shown.length} from={from} to={to} dy={dy} onMove={move} onDragging={onDragging} />
          ))}
        </View>
      </View>
    );
  },
  (a, b) => a.onDragging === b.onDragging && a.queue.map((t) => t.id).join('|') === b.queue.map((t) => t.id).join('|'),
);

function Row({
  track,
  index,
  count,
  from,
  to,
  dy,
  onMove,
  onDragging,
}: {
  track: TrackView;
  index: number;
  count: number;
  from: SharedValue<number>;
  to: SharedValue<number>;
  dy: SharedValue<number>;
  onMove: (id: string, index: number) => void;
  onDragging: (on: boolean) => void;
}) {
  const mixNow = () => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    // To the front, then mix into it.
    if (index > 0) Kinora.send({ cmd: 'moveTo', id: track.id, index: 0 });
    Kinora.send({ cmd: 'next' });
  };
  useEffect(() => registerPress({ label: () => `queue ${track.title}`, press: mixNow }), [track.id, index]);
  const lift = () => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    onDragging(true);
  };
  const drop = (target: number) => {
    onDragging(false);
    if (target !== index) {
      Haptics.selectionAsync();
      onMove(track.id, target);
    }
  };
  const pressed = useSharedValue(0);
  const tap = useTapGesture({
    onBegin: () => {
      'worklet';
      pressed.value = withTiming(1, { duration: motion.press, easing: ease });
    },
    onFinalize: () => {
      'worklet';
      pressed.value = withTiming(0, { duration: motion.fast, easing: ease });
    },
    onActivate: () => {
      'worklet';
      scheduleOnRN(mixNow);
    },
  });
  const pan = usePanGesture({
    activateAfterLongPress: 250,
    onActivate: () => {
      'worklet';
      from.value = index;
      to.value = index;
      dy.value = 0;
      scheduleOnRN(lift);
    },
    onUpdate: (e) => {
      'worklet';
      dy.value = e.translationY;
      to.value = Math.max(0, Math.min(count - 1, Math.round(index + e.translationY / ROW)));
    },
    onDeactivate: () => {
      'worklet';
      const target = to.value;
      dy.value = withTiming((target - index) * ROW, { duration: motion.fast, easing: ease }, () => {
        scheduleOnRN(drop, target);
        from.value = -1;
        to.value = -1;
        dy.value = 0;
      });
    },
  });
  // Holding turns into a drag; a quick tap mixes into the song.
  const gesture = useExclusiveGestures(pan, tap);
  const style = useAnimatedStyle(() => {
    if (from.value === index) {
      return { transform: [{ translateY: dy.value }, { scale: 1.02 }], zIndex: 10, backgroundColor: ink.elevated };
    }
    let shift = 0;
    if (from.value >= 0) {
      if (from.value < index && index <= to.value) shift = -ROW;
      else if (to.value <= index && index < from.value) shift = ROW;
    }
    return {
      transform: [{ translateY: from.value >= 0 ? withTiming(shift, { duration: motion.fast, easing: ease }) : 0 }, { scale: 1 - pressed.value * 0.02 }],
      zIndex: 0,
      backgroundColor: pressed.value > 0 ? `rgba(255,255,255,${0.06 * pressed.value})` : 'transparent',
    };
  });
  return (
    <Animated.View style={[styles.row, { top: index * ROW }, style]}>
      {/* Tap: mix into it; hold and drag: move it. The ⋯ beside it opens the song's actions. */}
      <GestureDetector gesture={gesture}>
        <View style={styles.hit}>
          <Cover url={track.cover} size={48} recyclingKey={track.id} />
          <View style={{ flex: 1, minWidth: 0 }}>
            <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
              {track.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
              {track.artist}
            </Text>
          </View>
          {track.duration ? <Text style={[type.caption, styles.length]}>{clock(track.duration)}</Text> : null}
        </View>
      </GestureDetector>
      <Press onPress={() => showSong(track, { kind: 'queue' })} accessibilityLabel={`More for ${track.title}`} style={styles.more} scale={0.9}>
        <Icon name="ellipsis" size={16} tint={ink.dim} />
      </Press>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  head: { flexDirection: 'row', alignItems: 'baseline', gap: space.s, marginBottom: space.s },
  row: {
    position: 'absolute',
    left: -space.s,
    right: -space.s,
    height: ROW,
    flexDirection: 'row',
    alignItems: 'center',
    paddingLeft: space.s,
    borderRadius: 10,
  },
  hit: { flex: 1, flexDirection: 'row', alignItems: 'center', gap: space.m, alignSelf: 'stretch' },
  more: { width: 40, height: ROW, alignItems: 'center', justifyContent: 'center' },
  length: { color: ink.dim, fontVariant: ['tabular-nums'] },
});
