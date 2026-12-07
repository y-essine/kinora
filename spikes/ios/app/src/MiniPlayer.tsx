import * as Haptics from 'expo-haptics';
import { Image } from 'expo-image';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../modules/kinora';
import type { Snapshot } from '../modules/kinora';
import { Icon } from './Icon';
import { color } from './theme';
import { hasSession, playing } from './useDj';

/** The bar at the bottom: what plays, the mix in progress, play/pause and next. */
export function MiniPlayer({ snap, onOpen }: { snap: Snapshot | null; onOpen: () => void }) {
  const insets = useSafeAreaInsets();
  if (!snap || !hasSession(snap)) return null;
  const track = snap.current!;
  const mixing = snap.phase === 'mixing' && snap.incoming;
  const progress = snap.duration ? Math.min(1, snap.position / snap.duration) : 0;

  return (
    <Pressable onPress={onOpen} style={[styles.root, { paddingBottom: Math.max(insets.bottom, 10) }]}>
      <View style={styles.track}>
        <View style={[styles.fill, { width: `${progress * 100}%` }]} />
      </View>
      <View style={styles.row}>
        <Image source={track.cover} style={styles.cover} contentFit="cover" transition={120} />
        <View style={styles.texts}>
          <Text style={styles.title} numberOfLines={1}>
            {mixing ? snap.incoming!.title : track.title}
          </Text>
          <Text style={styles.sub} numberOfLines={1}>
            {mixing
              ? `Mixing in · ${Math.round(snap.mix * 100)}%`
              : snap.phase === 'starting'
                ? 'Getting it ready…'
                : track.artist}
          </Text>
        </View>
        <Pressable
          hitSlop={10}
          style={styles.button}
          onPress={() => {
            Haptics.selectionAsync();
            Kinora.send({ cmd: 'toggle' });
          }}
        >
          <Icon name={playing(snap) ? 'pause.fill' : 'play.fill'} size={22} />
        </Pressable>
        <Pressable
          hitSlop={10}
          style={styles.button}
          onPress={() => {
            Haptics.selectionAsync();
            Kinora.send({ cmd: 'next' });
          }}
        >
          <Icon name="forward.fill" size={20} />
        </Pressable>
      </View>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  root: { backgroundColor: color.raised, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: color.line },
  track: { height: 2, backgroundColor: color.line },
  fill: { height: 2, backgroundColor: color.amber },
  row: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingHorizontal: 14, paddingTop: 10 },
  cover: { width: 44, height: 44, borderRadius: 8, backgroundColor: color.line },
  texts: { flex: 1, gap: 2 },
  title: { color: color.text, fontSize: 15, fontWeight: '600' },
  sub: { color: color.dim, fontSize: 13 },
  button: { width: 40, height: 40, alignItems: 'center', justifyContent: 'center' },
});
