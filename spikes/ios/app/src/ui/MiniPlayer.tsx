import { useRouter } from 'expo-router';
import { NativeTabs } from 'expo-router/native-tabs';
import { StyleSheet, Text, View } from 'react-native';
import Animated, { useAnimatedStyle } from 'react-native-reanimated';
import * as Kinora from '../../modules/kinora';
import { Icon } from '../Icon';
import { useSnap } from '../state/dj';
import { usePosition } from '../state/position';
import { playing } from '../useDj';
import { Cover } from './Cover';
import { Press } from './Press';
import { ink, radius, type } from './tokens';
import { useAnimatedPalette } from './usePalette';

/** What plays, at the bottom: tap to open the player. Docked in the iOS 26 tab bar, or floating. */
export function MiniPlayer({ docked }: { docked?: boolean }) {
  const snap = useSnap();
  const router = useRouter();
  const track = snap?.current;
  const placement = docked ? NativeTabs.BottomAccessory.usePlacement() : 'regular';
  const palette = useAnimatedPalette(track?.cover);
  const pos = usePosition(snap);
  const duration = snap?.duration ?? track?.duration ?? 0;
  const tint = useAnimatedStyle(() => ({ backgroundColor: docked ? 'transparent' : palette.background.value }));
  const bar = useAnimatedStyle(() => ({ width: `${duration > 0 ? Math.min(100, (pos.value / duration) * 100) : 0}%` }));
  if (!snap || !track) return null;

  const mixing = snap.phase === 'mixing' && snap.incoming;
  const line = mixing
    ? `Mixing into ${snap.incoming!.title}`
    : snap.phase === 'starting'
      ? 'Starting…'
      : track.artist;
  const inline = placement === 'inline';

  return (
    <Animated.View style={[styles.root, docked ? styles.docked : styles.floating, tint]}>
      <Press onPress={() => router.navigate('/player')} scale={0.985} style={styles.open} accessibilityLabel="Open the player">
        <Cover url={track.cover} size={inline ? 30 : 40} radius={radius.tile} recyclingKey={track.id} />
        <View style={styles.text}>
          <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
            {track.title}
          </Text>
          {!inline ? (
            <Text style={[type.caption, { color: mixing ? ink.text : ink.dim }]} numberOfLines={1}>
              {line}
            </Text>
          ) : null}
        </View>
      </Press>
      <Press onPress={() => Kinora.send({ cmd: 'toggle' })} haptic="select" accessibilityLabel={playing(snap) ? 'Pause' : 'Play'} style={styles.button}>
        <Icon name={playing(snap) ? 'pause.fill' : 'play.fill'} size={22} />
      </Press>
      {!inline ? (
        <Press onPress={() => Kinora.send({ cmd: 'next' })} haptic="light" accessibilityLabel="Mix into the next song" style={styles.button}>
          <Icon name="forward.fill" size={20} />
        </Press>
      ) : null}
      {!docked ? (
        <View style={styles.track}>
          <Animated.View style={[styles.fill, bar]} />
        </View>
      ) : null}
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  root: { flexDirection: 'row', alignItems: 'center', overflow: 'hidden' },
  floating: { height: 58, borderRadius: radius.button, paddingLeft: 8, paddingRight: 4 },
  docked: { flex: 1, paddingHorizontal: 10 },
  open: { flex: 1, flexDirection: 'row', alignItems: 'center', gap: 10, minWidth: 0, alignSelf: 'stretch' },
  text: { flex: 1, minWidth: 0, gap: 1 },
  button: { width: 42, height: 44, alignItems: 'center', justifyContent: 'center' },
  track: { position: 'absolute', left: 8, right: 8, bottom: 0, height: 2, backgroundColor: 'rgba(255,255,255,0.2)' },
  fill: { height: 2, backgroundColor: ink.text },
});
