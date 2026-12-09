import { Stack, useRouter } from 'expo-router';
import { ActionSheetIOS, Alert, FlatList, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import type { TrackView } from '../../modules/kinora';
import {
  deletePlaylist,
  removeFromPlaylist,
  renamePlaylist,
  toggleLike,
  useLikes,
  usePlaylist,
} from '../data/library';
import { Icon } from '../Icon';
import { playTracks, trackItem } from '../play';
import { clock } from '../theme';
import { Cover } from '../ui/Cover';
import { ListCover } from '../ui/ListCover';
import { Press } from '../ui/Press';
import { ink, radius, space, type } from '../ui/tokens';

/** Favourites (`id` "liked") or one of the user's playlists: play, shuffle, and the songs. */
export function ListScreen({ id }: { id: string }) {
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const likes = useLikes();
  const playlist = usePlaylist(id === 'liked' ? undefined : id);
  const liked = id === 'liked';
  const tracks: TrackView[] = liked ? likes.map((l) => l.track) : (playlist?.tracks ?? []);
  const name = liked ? 'Liked songs' : (playlist?.name ?? 'Playlist');
  const total = tracks.reduce((n, t) => n + (t.duration ?? 0), 0);

  if (!liked && !playlist) {
    return (
      <View style={[styles.root, { alignItems: 'center', justifyContent: 'center' }]}>
        <Stack.Screen options={{ title: '' }} />
        <Text style={[type.heading, { color: ink.dim }]}>This playlist is gone</Text>
      </View>
    );
  }

  const more = () =>
    ActionSheetIOS.showActionSheetWithOptions(
      { options: ['Rename', 'Delete playlist', 'Cancel'], destructiveButtonIndex: 1, cancelButtonIndex: 2, userInterfaceStyle: 'dark' },
      (i) => {
        if (i === 0) Alert.prompt('Rename playlist', undefined, (n) => n && renamePlaylist(id, n), 'plain-text', name);
        if (i === 1)
          Alert.alert(`Delete “${name}”?`, 'It goes from all your devices.', [
            { text: 'Cancel', style: 'cancel' },
            {
              text: 'Delete',
              style: 'destructive',
              onPress: () => {
                deletePlaylist(id);
                router.back();
              },
            },
          ]);
      },
    );

  const rowMenu = (t: TrackView) =>
    ActionSheetIOS.showActionSheetWithOptions(
      {
        title: t.title,
        options: ['Play next', 'Add to queue', 'Add to a playlist', liked ? 'Remove from Liked songs' : 'Remove from this playlist', 'Cancel'],
        destructiveButtonIndex: 3,
        cancelButtonIndex: 4,
        userInterfaceStyle: 'dark',
      },
      (i) => {
        if (i === 0) Kinora.send({ cmd: 'playNext', item: trackItem(t) });
        if (i === 1) Kinora.send({ cmd: 'enqueue', item: trackItem(t) });
        if (i === 2) router.push({ pathname: '/add', params: { id: t.id, from: id } });
        if (i === 3) (liked ? toggleLike(t) : removeFromPlaylist(id, t.id));
      },
    );

  return (
    <View style={styles.root}>
      <Stack.Screen options={{ title: '' }} />
      <FlatList
        data={tracks}
        keyExtractor={(t) => t.id}
        contentContainerStyle={{ paddingTop: insets.top + space.s, paddingBottom: 160 }}
        ListHeaderComponent={
          <View style={styles.head}>
            <View style={styles.bar}>
              <Press onPress={() => router.back()} accessibilityLabel="Back" style={styles.round}>
                <Icon name="chevron.left" size={20} />
              </Press>
              {!liked && (
                <Press onPress={more} accessibilityLabel="Playlist options" style={styles.round}>
                  <Icon name="ellipsis" size={20} />
                </Press>
              )}
            </View>
            <ListCover title={name} tracks={tracks} size={200} radius={radius.button} glyph={liked ? 'heart.fill' : undefined} />
            <Text style={[type.display, styles.title]} numberOfLines={2}>
              {name}
            </Text>
            <Text style={[type.caption, { color: ink.dim }]}>
              {tracks.length} {tracks.length === 1 ? 'song' : 'songs'}
              {total > 0 ? ` · ${Math.round(total / 60)} min` : ''}
            </Text>
            <View style={styles.actions}>
              <Press haptic="medium" disabled={!tracks.length} onPress={() => playTracks(tracks)} style={[styles.play, !tracks.length && styles.off]}>
                <Icon name="play.fill" size={18} tint={ink.bg} />
                <Text style={[type.body, { color: ink.bg }]}>Play</Text>
              </Press>
              <Press haptic="light" disabled={!tracks.length} onPress={() => playTracks(tracks, true)} style={[styles.shuffle, !tracks.length && styles.off]}>
                <Icon name="shuffle" size={18} />
                <Text style={[type.body, { color: ink.text }]}>Shuffle</Text>
              </Press>
            </View>
          </View>
        }
        ListEmptyComponent={
          <Text style={[type.bodyMedium, styles.empty]}>
            {liked ? 'Tap the heart on the player to keep a song here.' : 'Add songs from the player: the + next to the title.'}
          </Text>
        }
        renderItem={({ item, index }) => (
          <Press onPress={() => playTracks(tracks.slice(index))} onLongPress={() => rowMenu(item)} scale={0.985} style={styles.row}>
            <Cover url={item.cover} size={48} recyclingKey={item.id} />
            <View style={{ flex: 1, minWidth: 0 }}>
              <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
                {item.title}
              </Text>
              <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
                {item.artist}
              </Text>
            </View>
            {item.duration ? <Text style={[type.caption, styles.length]}>{clock(item.duration)}</Text> : null}
            <Press onPress={() => rowMenu(item)} accessibilityLabel={`More for ${item.title}`} style={styles.dots} scale={0.9}>
              <Icon name="ellipsis" size={16} tint={ink.dim} />
            </Press>
          </Press>
        )}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  head: { alignItems: 'center', paddingHorizontal: space.l, paddingBottom: space.l, gap: space.s },
  bar: { alignSelf: 'stretch', flexDirection: 'row', justifyContent: 'space-between', marginBottom: space.s },
  round: { width: 40, height: 40, borderRadius: 20, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  title: { color: ink.text, textAlign: 'center', marginTop: space.m },
  actions: { flexDirection: 'row', gap: space.m, marginTop: space.m, alignSelf: 'stretch' },
  play: { flex: 1, height: 48, borderRadius: radius.pill, backgroundColor: ink.text, flexDirection: 'row', gap: space.s, alignItems: 'center', justifyContent: 'center' },
  shuffle: { flex: 1, height: 48, borderRadius: radius.pill, backgroundColor: ink.tile, flexDirection: 'row', gap: space.s, alignItems: 'center', justifyContent: 'center' },
  off: { opacity: 0.4 },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingLeft: space.l, paddingRight: space.s, height: 60 },
  length: { color: ink.faint, fontVariant: ['tabular-nums'] },
  dots: { width: 36, height: 36, alignItems: 'center', justifyContent: 'center' },
  empty: { color: ink.dim, textAlign: 'center', paddingHorizontal: space.xxl, marginTop: space.xl },
});
