import * as Haptics from "expo-haptics";
import { Image } from "expo-image";
import { useEffect, useState } from "react";
import {
  Pressable,
  StyleSheet,
  Text,
  View,
  useWindowDimensions,
} from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  interpolate,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";
import * as Kinora from "../modules/kinora";
import type { Snapshot } from "../modules/kinora";
import { Icon } from "./Icon";
import { useDevScreens } from "./dev/devNav";
import { PlayerBody } from "./Player";
import { color, ease, motion } from "./theme";
import { hasSession, playing } from "./useDj";

/** The mini player's height. */
export const MINI = 64;

/**
 * The player as YouTube has it: one surface over Home. Collapsed, only its top strip shows, at the
 * bottom: the mini player. Tap it or pull it up and it fills the screen; pull it down (or the
 * chevron) and it goes back.
 */
export function PlayerSheet({ snap }: { snap: Snapshot | null }) {
  const { height } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const collapsed = height - MINI - insets.bottom;
  const y = useSharedValue(collapsed);
  const start = useSharedValue(collapsed);
  const [open, setOpen] = useState(false);
  const session = hasSession(snap);

  // A new height (rotation, first layout) keeps the sheet where it was.
  useEffect(() => {
    if (!open) y.value = collapsed;
  }, [collapsed]);

  const settle = (to: "open" | "closed") => {
    "worklet";
    y.value = withTiming(to === "open" ? 0 : collapsed, {
      duration: motion.base,
      easing: ease,
    });
    scheduleOnRN(setOpen, to === "open");
  };
  // (Taps run here, not as worklets: the same move, with the state set directly.)
  const expand = () => {
    Haptics.selectionAsync();
    y.value = withTiming(0, { duration: motion.base, easing: ease });
    setOpen(true);
  };
  const collapse = () => {
    y.value = withTiming(collapsed, { duration: motion.base, easing: ease });
    setOpen(false);
  };

  useDevScreens({ player: expand, decks: expand, home: collapse, search: collapse, mini: collapse });
  const pan = useSheetPan(y, start, collapsed, settle);
  const headerPan = useSheetPan(y, start, collapsed, settle);
  // The cover and the names inside the scrolling page: only a drag down is the sheet's.
  const coverPan = useSheetPan(y, start, collapsed, settle, true);

  const sheet = useAnimatedStyle(() => ({
    transform: [{ translateY: y.value }],
    borderTopLeftRadius: interpolate(y.value, [0, collapsed], [0, 14]),
    borderTopRightRadius: interpolate(y.value, [0, collapsed], [0, 14]),
  }));
  // The mini player is gone by a quarter of the way up; the full one comes in over the rest.
  const mini = useAnimatedStyle(() => ({
    opacity: interpolate(
      y.value,
      [collapsed * 0.75, collapsed],
      [0, 1],
      "clamp",
    ),
  }));
  const full = useAnimatedStyle(() => ({
    opacity: interpolate(y.value, [0, collapsed * 0.7], [1, 0], "clamp"),
  }));

  if (!session || !snap) return null;
  return (
    <Animated.View style={[styles.sheet, { height }, sheet]}>
      <Animated.View
        style={[StyleSheet.absoluteFill, full]}
        pointerEvents={open ? "auto" : "none"}
      >
        <PlayerBody
          snap={snap}
          open={open}
          onCollapse={collapse}
          header={(node) => (
            <GestureDetector gesture={headerPan}>{node}</GestureDetector>
          )}
          grab={(node) => (
            <GestureDetector gesture={coverPan}>{node}</GestureDetector>
          )}
        />
      </Animated.View>
      <Animated.View
        style={[styles.miniWrap, mini]}
        pointerEvents={open ? "none" : "auto"}
      >
        <GestureDetector gesture={pan}>
          <View>
            <MiniBar snap={snap} onOpen={expand} />
          </View>
        </GestureDetector>
      </Animated.View>
    </Animated.View>
  );
}

/** Dragging the sheet: it follows the finger, and a flick or half the way decides where it goes. */
function useSheetPan(
  y: SharedValue<number>,
  start: SharedValue<number>,
  collapsed: number,
  settle: (to: "open" | "closed") => void,
  downOnly = false,
) {
  return usePanGesture({
    // Down only: a drag up fails at once and the page under it scrolls.
    activeOffsetY: downOnly ? 10 : [-8, 8],
    failOffsetY: downOnly ? -6 : undefined,
    failOffsetX: [-24, 24],
    onActivate: () => {
      "worklet";
      start.value = y.value;
    },
    onUpdate: (e) => {
      "worklet";
      const next = start.value + e.translationY;
      y.value = Math.min(collapsed, Math.max(0, next));
    },
    onDeactivate: (e) => {
      "worklet";
      const goingUp =
        e.velocityY < -600 || (e.velocityY < 600 && y.value < collapsed / 2);
      settle(goingUp ? "open" : "closed");
    },
  });
}

function MiniBar({ snap, onOpen }: { snap: Snapshot; onOpen: () => void }) {
  const track = snap.current!;
  const mixing = snap.phase === "mixing" && snap.incoming;
  const progress = snap.duration
    ? Math.min(1, snap.position / snap.duration)
    : 0;
  return (
    <Pressable onPress={onOpen} style={styles.mini}>
      <View style={styles.track}>
        <View style={[styles.fill, { width: `${progress * 100}%` }]} />
      </View>
      <View style={styles.row}>
        <Image
          source={track.cover}
          style={styles.cover}
          contentFit="cover"
          transition={120}
        />
        <View style={styles.texts}>
          <Text style={styles.title} numberOfLines={1}>
            {mixing ? snap.incoming!.title : track.title}
          </Text>
          <Text style={styles.sub} numberOfLines={1}>
            {mixing
              ? `Mixing in · ${Math.round(snap.mix * 100)}%`
              : snap.phase === "starting"
                ? "Getting it ready…"
                : track.artist}
          </Text>
        </View>
        <Pressable
          hitSlop={10}
          style={styles.button}
          onPress={() => {
            Haptics.selectionAsync();
            Kinora.send({ cmd: "toggle" });
          }}
        >
          <Icon name={playing(snap) ? "pause.fill" : "play.fill"} size={22} />
        </Pressable>
        <Pressable
          hitSlop={10}
          style={styles.button}
          onPress={() => {
            Haptics.selectionAsync();
            Kinora.send({ cmd: "next" });
          }}
        >
          <Icon name="forward.fill" size={20} />
        </Pressable>
      </View>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  sheet: {
    position: "absolute",
    left: 0,
    right: 0,
    top: 0,
    backgroundColor: color.bg,
    overflow: "hidden",
    borderTopWidth: StyleSheet.hairlineWidth,
    borderColor: color.line,
  },
  miniWrap: { position: "absolute", left: 0, right: 0, top: 0, height: MINI },
  mini: { height: MINI, backgroundColor: color.raised },
  track: { height: 2, backgroundColor: color.line },
  fill: { height: 2, backgroundColor: color.amber },
  row: {
    flex: 1,
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    paddingHorizontal: 14,
  },
  cover: {
    width: 44,
    height: 44,
    borderRadius: 8,
    backgroundColor: color.line,
  },
  texts: { flex: 1, gap: 2 },
  title: { color: color.text, fontSize: 15, fontWeight: "600" },
  sub: { color: color.dim, fontSize: 13 },
  button: {
    width: 40,
    height: 40,
    alignItems: "center",
    justifyContent: "center",
  },
});
