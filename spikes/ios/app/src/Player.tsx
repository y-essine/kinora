import * as Haptics from "expo-haptics";
import { Image } from "expo-image";
import {
  memo,
  useCallback,
  useEffect,
  useState,
  type ReactElement,
} from "react";
import {
  Pressable,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  View,
  type LayoutChangeEvent,
} from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  useAnimatedStyle,
  useSharedValue,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";
import * as Kinora from "../modules/kinora";
import type {
  Command,
  Energy,
  Snapshot,
  TrackView,
  Transition,
} from "../modules/kinora";
import { Decks } from "./Decks";
import { useDevScreens } from "./dev/devNav";
import { Icon } from "./Icon";
import { clock, color, ease, motion } from "./theme";
import { playing } from "./useDj";

function send(command: Command) {
  Haptics.selectionAsync();
  Kinora.send(command);
}

/**
 * The full player, inside the sheet: a header (drag it down to collapse) with Player and Decks,
 * then cover, seek, controls, the mix, how it mixes (folded away) and what comes next.
 */
export function PlayerBody({
  snap,
  open,
  onCollapse,
  header,
  grab,
}: {
  snap: Snapshot;
  open: boolean;
  onCollapse: () => void;
  /** Wraps the header: dragging it moves the sheet. */
  header: (node: ReactElement) => ReactElement;
  /** Wraps the cover and the names: dragging them down closes the sheet, as on YouTube. */
  grab: (node: ReactElement) => ReactElement;
}) {
  const insets = useSafeAreaInsets();
  const track = snap.current!;
  const [view, setView] = useState<"player" | "decks">("player");
  const [scrolls, setScrolls] = useState(true);
  const setDragging = useCallback((on: boolean) => setScrolls(!on), []);
  useDevScreens({ player: () => setView("player"), decks: () => setView("decks") });
  return (
    <View style={[styles.root, { paddingTop: insets.top }]}>
      {header(
        <View style={styles.header}>
          <Pressable hitSlop={14} onPress={onCollapse} style={styles.collapse}>
            <Icon name="chevron.down" size={20} />
          </Pressable>
          <View style={styles.views}>
            <Segments
              options={[
                { value: "player", label: "Player" },
                { value: "decks", label: "Decks" },
              ]}
              value={view}
              onPick={setView}
            />
          </View>
          <View style={styles.collapse} />
        </View>,
      )}
      {view === "decks" ? (
        <View style={{ flex: 1 }}>
          {open ? <Decks /> : <View style={{ flex: 1 }} />}
          <Controls snap={snap} style={{ marginTop: 16 }} />
        </View>
      ) : (
        <ScrollView
          style={styles.root}
          scrollEnabled={scrolls}
          // (At the top, a pull down belongs to the sheet, not to a bounce.)
          bounces={false}
          contentContainerStyle={{ paddingBottom: insets.bottom + 32 }}
        >
          {grab(
            <View>
              <Image
                source={track.cover}
                style={styles.cover}
                contentFit="cover"
                transition={150}
              />
              <Text style={styles.title} numberOfLines={2}>
                {track.title}
              </Text>
              <Text style={styles.artist} numberOfLines={1}>
                {track.artist}
              </Text>
            </View>,
          )}
          <Seek snap={snap} />
          <Controls snap={snap} />
          <Mix snap={snap} />
          {snap.error ? <Text style={styles.error}>{snap.error}</Text> : null}
          <Settings snap={snap} />
          <Queue queue={snap.queue} onDragging={setDragging} />
        </ScrollView>
      )}
    </View>
  );
}

function Controls({ snap, style }: { snap: Snapshot; style?: object }) {
  return (
    <View style={[styles.controls, style]}>
      <Pressable
        hitSlop={12}
        disabled={!snap.can_go_back}
        onPress={() => send({ cmd: "previous" })}
      >
        <Icon
          name="backward.fill"
          size={30}
          tint={snap.can_go_back ? color.text : color.faint}
        />
      </Pressable>
      <Pressable
        hitSlop={12}
        style={styles.play}
        onPress={() => send({ cmd: "toggle" })}
      >
        <Icon
          name={playing(snap) ? "pause.fill" : "play.fill"}
          size={30}
          tint={color.bg}
        />
      </Pressable>
      <Pressable hitSlop={12} onPress={() => send({ cmd: "next" })}>
        <Icon name="forward.fill" size={30} />
      </Pressable>
    </View>
  );
}

function Seek({ snap }: { snap: Snapshot }) {
  const [width, setWidth] = useState(1);
  const duration = snap.duration ?? 0;
  const progress = duration > 0 ? Math.min(1, snap.position / duration) : 0;
  return (
    <View style={styles.seek}>
      <Pressable
        onLayout={(e: LayoutChangeEvent) =>
          setWidth(e.nativeEvent.layout.width)
        }
        onPress={(e) =>
          duration > 0 &&
          send({
            cmd: "seek",
            seconds: (e.nativeEvent.locationX / width) * duration,
          })
        }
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
  const bpm = (v: number | null) => (v ? v.toFixed(1) : "–");
  const mixing = snap.phase === "mixing" && snap.incoming;
  return (
    <View style={styles.card}>
      <Text style={styles.cardLabel}>{mixing ? "MIXING IN" : "NOW"}</Text>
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
          <Stat
            label="STRETCH"
            value={`${beat.stretch_percent > 0 ? "+" : ""}${beat.stretch_percent.toFixed(1)}%`}
          />
        ) : null}
        {mixing ? (
          <Stat
            label="BEATS"
            value={
              beat.matched
                ? beat.error_ms != null
                  ? `${beat.error_ms.toFixed(0)} ms`
                  : "matched"
                : "free"
            }
            on={beat.matched}
          />
        ) : null}
      </View>
    </View>
  );
}

function Stat({
  label,
  value,
  on,
}: {
  label: string;
  value: string;
  on?: boolean;
}) {
  return (
    <View style={styles.stat}>
      <Text style={styles.statLabel}>{label}</Text>
      <Text style={[styles.statValue, on && { color: color.amber }]}>
        {value}
      </Text>
    </View>
  );
}

function Segments<T extends string | number>({
  options,
  value,
  onPick,
}: {
  options: { value: T; label: string; recommended?: boolean }[];
  value: T;
  onPick: (v: T) => void;
}) {
  return (
    <View style={styles.segments}>
      {options.map((o) => (
        <Pressable
          key={String(o.value)}
          onPress={() => onPick(o.value)}
          style={[styles.segment, o.value === value && styles.segmentOn]}
        >
          <Text
            style={[
              styles.segmentText,
              o.value === value && styles.segmentTextOn,
            ]}
          >
            {o.label}
          </Text>
          {o.recommended ? (
            <Text style={[styles.recommended, o.value === value && styles.segmentTextOn]}>Recommended</Text>
          ) : null}
        </Pressable>
      ))}
    </View>
  );
}

function Settings({ snap }: { snap: Snapshot }) {
  const [open, setOpen] = useState(false);
  const summary = `${{ auto: "Auto", blend: "Blend", filter: "Filter", echo: "Echo" }[snap.transition]} · ${
    snap.fade_bars ? `${snap.fade_bars} bars` : "Cut"
  } · ${snap.energy === "punchy" ? "Punchy" : "Smooth"}${snap.match_beats ? " · beats matched" : ""}`;
  return (
    <View style={styles.card}>
      <Pressable
        onPress={() => setOpen((o) => !o)}
        style={styles.fold}
        hitSlop={8}
      >
        <View style={{ flex: 1, gap: 4 }}>
          <Text style={styles.cardLabel}>MIXING</Text>
          {!open ? <Text style={styles.foldSummary}>{summary}</Text> : null}
        </View>
        <Icon
          name={open ? "chevron.up" : "chevron.down"}
          size={14}
          tint={color.dim}
        />
      </Pressable>
      {open ? <SettingsBody snap={snap} /> : null}
    </View>
  );
}

export function SettingsBody({ snap }: { snap: Snapshot }) {
  return (
    <View style={{ gap: 8 }}>
      <Text style={styles.setting}>Length</Text>
      <Segments
        options={[
          { value: 0, label: "Cut" },
          { value: 4, label: "4 bars", recommended: true },
          { value: 8, label: "8 bars" },
          { value: 16, label: "16 bars" },
        ]}
        value={snap.fade_bars}
        onPick={(bars) => send({ cmd: "fadeBars", bars })}
      />
      <Text style={styles.setting}>Transition</Text>
      <Segments<Transition>
        options={[
          { value: "auto", label: "Auto" },
          { value: "blend", label: "Blend", recommended: true },
          { value: "filter", label: "Filter" },
          { value: "echo", label: "Echo" },
        ]}
        value={snap.transition}
        onPick={(transition) => send({ cmd: "transition", transition })}
      />
      <Text style={styles.setting}>Energy</Text>
      <Segments<Energy>
        options={[
          { value: "smooth", label: "Smooth" },
          { value: "punchy", label: "Punchy" },
        ]}
        value={snap.energy}
        onPick={(energy) => send({ cmd: "energy", energy })}
      />
      <View style={styles.switchRow}>
        <Text style={styles.setting}>Match beats</Text>
        <Switch
          value={snap.match_beats}
          trackColor={{ true: color.amber, false: color.line }}
          onValueChange={(on) => send({ cmd: "matchBeats", on })}
        />
      </View>
    </View>
  );
}

const ROW = 56;

/** What comes next. Hold a row, then drag it to a new place; × takes it out. */
export const Queue = memo(
  function Queue({
    queue,
    onDragging,
  }: {
    queue: TrackView[];
    onDragging: (on: boolean) => void;
  }) {
    const items = queue.slice(0, 15);
    const ids = items.map((t) => t.id).join("|");
    // The order just dropped, until the engine's own says the same.
    const [order, setOrder] = useState<string[] | null>(null);
    useEffect(() => setOrder(null), [ids]);
    const from = useSharedValue(-1);
    const to = useSharedValue(-1);
    const dy = useSharedValue(0);
    if (items.length === 0) return null;
    const byId = new Map(items.map((t) => [t.id, t]));
    const shown = order
      ? order.map((id) => byId.get(id)).filter((t): t is TrackView => !!t)
      : items;

    const commit = (id: string, index: number) => {
      const next = shown.map((t) => t.id).filter((x) => x !== id);
      next.splice(index, 0, id);
      setOrder(next);
      Kinora.send({ cmd: "moveTo", id, index });
    };

    return (
      <View style={styles.card}>
        <Text style={styles.cardLabel}>UP NEXT · HOLD AND DRAG TO REORDER</Text>
        <View style={{ height: shown.length * ROW }}>
          {shown.map((t, i) => (
            <QueueRow
              key={t.id}
              track={t}
              index={i}
              count={shown.length}
              from={from}
              to={to}
              dy={dy}
              onCommit={commit}
              onDragging={onDragging}
            />
          ))}
        </View>
      </View>
    );
  },
  (a, b) =>
    a.onDragging === b.onDragging &&
    a.queue.map((t) => t.id).join("|") === b.queue.map((t) => t.id).join("|"),
);

function QueueRow({
  track,
  index,
  count,
  from,
  to,
  dy,
  onCommit,
  onDragging,
}: {
  track: TrackView;
  index: number;
  count: number;
  from: SharedValue<number>;
  to: SharedValue<number>;
  dy: SharedValue<number>;
  onCommit: (id: string, index: number) => void;
  onDragging: (on: boolean) => void;
}) {
  const lift = () => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    onDragging(true);
  };
  const drop = (target: number) => {
    onDragging(false);
    if (target !== index) {
      Haptics.selectionAsync();
      onCommit(track.id, target);
    }
  };
  const pan = usePanGesture({
    activateAfterLongPress: 220,
    onActivate: () => {
      "worklet";
      from.value = index;
      to.value = index;
      dy.value = 0;
      scheduleOnRN(lift);
    },
    onUpdate: (e) => {
      "worklet";
      dy.value = e.translationY;
      to.value = Math.max(
        0,
        Math.min(count - 1, Math.round(index + e.translationY / ROW)),
      );
    },
    onDeactivate: () => {
      "worklet";
      const target = to.value;
      dy.value = withTiming(
        (target - index) * ROW,
        { duration: motion.fast, easing: ease },
        () => {
          scheduleOnRN(drop, target);
          from.value = -1;
          to.value = -1;
          dy.value = 0;
        },
      );
    },
  });
  const style = useAnimatedStyle(() => {
    if (from.value === index) {
      return {
        transform: [{ translateY: dy.value }, { scale: 1.02 }],
        zIndex: 10,
        backgroundColor: color.line,
        opacity: 0.96,
      };
    }
    let shift = 0;
    if (from.value >= 0) {
      if (from.value < index && index <= to.value) shift = -ROW;
      else if (to.value <= index && index < from.value) shift = ROW;
    }
    return {
      transform: [
        {
          translateY:
            from.value >= 0
              ? withTiming(shift, { duration: motion.fast, easing: ease })
              : 0,
        },
        { scale: 1 },
      ],
      zIndex: 0,
      backgroundColor: "transparent",
      opacity: 1,
    };
  });
  return (
    <GestureDetector gesture={pan}>
      <Animated.View style={[styles.qRow, { top: index * ROW }, style]}>
        <Image source={track.cover} style={styles.qCover} contentFit="cover" />
        <View style={{ flex: 1 }}>
          <Text style={styles.qTitle} numberOfLines={1}>
            {track.title}
          </Text>
          <Text style={styles.qSub} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
        <Pressable
          hitSlop={8}
          onPress={() => send({ cmd: "remove", id: track.id })}
        >
          <Icon name="xmark" size={14} tint={color.dim} />
        </Pressable>
        <Icon name="line.3.horizontal" size={16} tint={color.faint} />
      </Animated.View>
    </GestureDetector>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: color.bg },
  header: {
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 12,
    paddingVertical: 8,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: color.line,
    backgroundColor: color.bg,
  },
  collapse: {
    width: 36,
    height: 36,
    alignItems: "center",
    justifyContent: "center",
  },
  fold: { flexDirection: "row", alignItems: "center" },
  foldSummary: { color: color.text, fontSize: 14, fontWeight: "600" },
  views: { flex: 1, marginHorizontal: 12 },
  cover: {
    alignSelf: "center",
    width: "82%",
    aspectRatio: 1,
    borderRadius: 16,
    marginTop: 12,
    backgroundColor: color.raised,
  },
  title: {
    color: color.text,
    fontSize: 22,
    fontWeight: "700",
    marginTop: 24,
    marginHorizontal: 24,
  },
  artist: {
    color: color.dim,
    fontSize: 16,
    marginTop: 4,
    marginHorizontal: 24,
  },
  seek: { marginHorizontal: 24, marginTop: 20 },
  seekHit: { paddingVertical: 10 },
  seekTrack: {
    height: 4,
    borderRadius: 2,
    backgroundColor: color.line,
    overflow: "hidden",
  },
  seekFill: { height: 4, backgroundColor: color.amber },
  times: { flexDirection: "row", justifyContent: "space-between" },
  time: { color: color.faint, fontSize: 12, fontVariant: ["tabular-nums"] },
  controls: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: 44,
    marginTop: 16,
  },
  play: {
    width: 72,
    height: 72,
    borderRadius: 36,
    backgroundColor: color.amber,
    alignItems: "center",
    justifyContent: "center",
  },
  error: { color: color.red, marginHorizontal: 24, marginTop: 12 },
  card: {
    marginHorizontal: 16,
    marginTop: 20,
    padding: 16,
    borderRadius: 14,
    backgroundColor: color.raised,
    gap: 8,
  },
  cardLabel: {
    color: color.faint,
    fontSize: 11,
    fontWeight: "700",
    letterSpacing: 1.2,
  },
  cardTitle: { color: color.text, fontSize: 15, fontWeight: "600" },
  mixTrack: {
    height: 3,
    borderRadius: 2,
    backgroundColor: color.line,
    overflow: "hidden",
  },
  mixFill: { height: 3, backgroundColor: color.amber },
  stats: { flexDirection: "row", gap: 24, marginTop: 4 },
  stat: { gap: 2 },
  statLabel: {
    color: color.faint,
    fontSize: 10,
    fontWeight: "700",
    letterSpacing: 1,
  },
  statValue: {
    color: color.text,
    fontSize: 17,
    fontWeight: "600",
    fontVariant: ["tabular-nums"],
  },
  setting: { color: color.dim, fontSize: 13, marginTop: 6 },
  segments: {
    flexDirection: "row",
    backgroundColor: color.bg,
    borderRadius: 10,
    padding: 3,
    gap: 3,
  },
  segment: {
    flex: 1,
    paddingVertical: 8,
    borderRadius: 8,
    alignItems: "center",
  },
  segmentOn: { backgroundColor: color.line },
  segmentText: { color: color.dim, fontSize: 13, fontWeight: "600" },
  segmentTextOn: { color: color.amber },
  recommended: { color: color.dim, fontSize: 9, fontWeight: "700", letterSpacing: 0.3, marginTop: 1, opacity: 0.8 },
  switchRow: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
  },
  qRow: {
    position: "absolute",
    left: 0,
    right: 0,
    height: ROW,
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    paddingHorizontal: 4,
    borderRadius: 10,
  },
  qCover: {
    width: 40,
    height: 40,
    borderRadius: 6,
    backgroundColor: color.line,
  },
  qTitle: { color: color.text, fontSize: 14, fontWeight: "600" },
  qSub: { color: color.dim, fontSize: 12 },
});
