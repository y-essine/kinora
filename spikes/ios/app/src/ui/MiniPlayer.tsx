import { NativeTabs } from "expo-router/native-tabs";
import { StyleSheet, Text, useWindowDimensions, View } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  useAnimatedStyle,
  withTiming,
} from "react-native-reanimated";
import * as Kinora from "../../modules/kinora";
import { Icon } from "../Icon";
import { useSnap } from "../state/dj";
import { CLOSE_MS, OPEN_MS, openPlayer, sheetProgress } from "../state/sheet";
import { showSong } from "../state/songActions";
import {
  handedOver,
  shownDuration,
  shownTrack,
  useShownPosition,
} from "../state/handover";
import { playing } from "../useDj";
import { Cover } from "./Cover";
import { Press } from "./Press";
import { ease, ink, radius, type } from "./tokens";
import { useAnimatedPalette } from "./usePalette";

/** What plays, at the bottom: tap to open the player. Docked in the iOS 26 tab bar, or floating. */
export function MiniPlayer({ docked }: { docked?: boolean }) {
  const snap = useSnap();
  const track = shownTrack(snap);
  const placement = docked
    ? NativeTabs.BottomAccessory.usePlacement()
    : "regular";
  const palette = useAnimatedPalette(track?.cover);
  const pos = useShownPosition(snap);
  const duration = shownDuration(snap);
  const tint = useAnimatedStyle(() => ({
    backgroundColor: docked ? "transparent" : palette.background.value,
  }));
  const bar = useAnimatedStyle(() => ({
    width: `${duration > 0 ? Math.min(100, (pos.value / duration) * 100) : 0}%`,
  }));
  // Drag up to open the player: the sheet comes up under the finger (the same amount the sheet's own
  // drag moves), and the release finishes it: open past a third of the way or on an upward flick.
  const { height } = useWindowDimensions();
  const open = () => openPlayer();
  const pan = usePanGesture({
    activeOffsetY: -6,
    failOffsetX: [-16, 16],
    onUpdate: (e) => {
      "worklet";
      sheetProgress.value = Math.max(0, Math.min(1, -e.translationY / (height * 0.85)));
    },
    onDeactivate: (e) => {
      "worklet";
      const up = e.velocityY < -500 || (e.velocityY < 300 && sheetProgress.value > 0.3);
      sheetProgress.value = withTiming(up ? 1 : 0, { duration: up ? OPEN_MS : CLOSE_MS, easing: ease });
    },
  });
  // The mini player fades as the sheet covers it.
  const lifted = useAnimatedStyle(() => ({ opacity: 1 - Math.min(1, sheetProgress.value * 2) }));
  if (!snap || !track) return null;

  const mixing = snap.phase === "mixing" && snap.incoming;
  const line = mixing
    ? handedOver(snap)
      ? `Mixing in from ${snap.current?.title ?? ""}`
      : `Mixing into ${snap.incoming!.title}`
    : snap.phase === "starting"
      ? "Starting…"
      : track.artist;
  const inline = placement === "inline";

  return (
    <GestureDetector gesture={pan}>
      <Animated.View
        style={[
          styles.root,
          docked ? styles.docked : styles.floating,
          tint,
          lifted,
        ]}
      >
        <Press
          onPress={open}
          onLongPress={() => showSong(track, { kind: "playing" })}
          scale={0.985}
          style={styles.open}
          accessibilityLabel="Open the player"
        >
          <Cover
            url={track.cover}
            size={inline ? 30 : 40}
            radius={radius.tile}
            recyclingKey={track.id}
          />
          <View style={styles.text}>
            <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
              {track.title}
            </Text>
            {!inline ? (
              <Text
                style={[type.caption, { color: mixing ? ink.text : ink.dim }]}
                numberOfLines={1}
              >
                {line}
              </Text>
            ) : null}
          </View>
        </Press>
        <Press
          onPress={() => Kinora.send({ cmd: "toggle" })}
          haptic="select"
          accessibilityLabel={playing(snap) ? "Pause" : "Play"}
          style={styles.button}
        >
          <Icon name={playing(snap) ? "pause.fill" : "play.fill"} size={22} />
        </Press>
        {!inline ? (
          <Press
            onPress={() => Kinora.send({ cmd: "next" })}
            haptic="light"
            accessibilityLabel="Mix into the next song"
            style={styles.button}
          >
            <Icon name="forward.fill" size={20} />
          </Press>
        ) : null}
        {!docked ? (
          <View style={styles.track}>
            <Animated.View style={[styles.fill, bar]} />
          </View>
        ) : null}
      </Animated.View>
    </GestureDetector>
  );
}

const styles = StyleSheet.create({
  root: { flexDirection: "row", alignItems: "center", overflow: "hidden" },
  floating: {
    height: 58,
    borderRadius: radius.button,
    paddingLeft: 8,
    paddingRight: 4,
  },
  docked: { flex: 1, paddingHorizontal: 10 },
  open: {
    flex: 1,
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    minWidth: 0,
    alignSelf: "stretch",
  },
  text: { flex: 1, minWidth: 0, gap: 1 },
  button: {
    width: 42,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  track: {
    position: "absolute",
    left: 8,
    right: 8,
    bottom: 0,
    height: 2,
    backgroundColor: "rgba(255,255,255,0.2)",
  },
  fill: { height: 2, backgroundColor: ink.text },
});
