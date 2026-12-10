import { useEffect, useState } from 'react';
import { FlatList, StyleSheet, Text, View } from 'react-native';
import { Icon } from '../../Icon';
import { playTracks } from '../../play';
import { useSocialUser } from '../../social/hooks';
import { fetchPlaylist } from '../../social/store';
import type { PlaylistTracks } from '../../social/types';
import { showSong } from '../../state/songActions';
import { clock } from '../../theme';
import { ListCover } from '../../ui/ListCover';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { Empty, RowsSkeleton, Screen, SignedOut, TrackRow } from './parts';

/** One of someone's playlists: play, shuffle, and its songs (laid out like my own lists). */
export function FriendPlaylist({ owner, id, title }: { owner: string; id: string; title?: string }) {
  const user = useSocialUser();
  const [list, setList] = useState<PlaylistTracks | null | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    if (user) void fetchPlaylist(owner, id).then((got) => alive && setList(got));
    return () => {
      alive = false;
    };
  }, [user?.id, owner, id]);

  const tracks = list?.tracks ?? [];
  const name = list?.name ?? title ?? 'Playlist';
  const total = tracks.reduce((n, t) => n + (t.duration ?? 0), 0);

  return (
    <Screen>
      {!user ? (
        <SignedOut />
      ) : list === null ? (
        <Empty icon="lock.fill" title="This playlist isn’t available" body={`It may be gone, or ${owner}’s profile is private now.`} />
      ) : (
        <FlatList
          data={tracks}
          keyExtractor={(t) => t.id}
          showsVerticalScrollIndicator={false}
          contentContainerStyle={styles.list}
          ListHeaderComponent={
            <View style={styles.head}>
              <ListCover title={name} tracks={tracks} size={184} radius={radius.button} />
              <Text style={[type.display, styles.title]} numberOfLines={2}>
                {name}
              </Text>
              <Text style={[type.caption, { color: ink.dim }]}>
                {list ? `By ${owner} · ${tracks.length} ${tracks.length === 1 ? 'song' : 'songs'}${total > 0 ? ` · ${Math.round(total / 60)} min` : ''}` : `By ${owner}`}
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
          ListEmptyComponent={list === undefined ? <RowsSkeleton rows={5} round={false} /> : <Text style={[type.bodyMedium, styles.empty]}>Nothing in this playlist yet.</Text>}
          renderItem={({ item, index }) => (
            <TrackRow
              track={item}
              onPress={() => playTracks(tracks.slice(index))}
              onLongPress={() => showSong(item)}
              trailing={
                <>
                  {item.duration ? <Text style={[type.caption, styles.length]}>{clock(item.duration)}</Text> : null}
                  <Press onPress={() => showSong(item)} accessibilityLabel={`More for ${item.title}`} style={styles.dots} scale={0.9}>
                    <Icon name="ellipsis" size={16} tint={ink.dim} />
                  </Press>
                </>
              }
            />
          )}
        />
      )}
    </Screen>
  );
}

const styles = StyleSheet.create({
  list: { paddingBottom: space.huge * 2 },
  head: { alignItems: 'center', paddingHorizontal: space.l, paddingBottom: space.l, gap: space.s },
  title: { color: ink.text, textAlign: 'center', marginTop: space.m },
  actions: { flexDirection: 'row', gap: space.m, marginTop: space.m, alignSelf: 'stretch' },
  play: { flex: 1, height: 48, borderRadius: radius.pill, backgroundColor: ink.text, flexDirection: 'row', gap: space.s, alignItems: 'center', justifyContent: 'center' },
  shuffle: { flex: 1, height: 48, borderRadius: radius.pill, backgroundColor: ink.tile, flexDirection: 'row', gap: space.s, alignItems: 'center', justifyContent: 'center' },
  off: { opacity: 0.4 },
  length: { color: ink.dim, fontVariant: ['tabular-nums'] },
  dots: { width: 36, height: 36, alignItems: 'center', justifyContent: 'center', marginRight: -space.s },
  empty: { color: ink.dim, textAlign: 'center', marginTop: space.xl },
});
