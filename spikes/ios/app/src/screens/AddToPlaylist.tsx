import * as Haptics from 'expo-haptics';
import { useRouter } from 'expo-router';
import type { ReactNode } from 'react';
import { Alert, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { TrackView } from '../../modules/kinora';
import { addToPlaylist, createPlaylist, toggleLike, useLiked, useLikes, usePlaylists } from '../data/library';
import { Icon } from '../Icon';
import { useSnap } from '../state/dj';
import { Cover } from '../ui/Cover';
import { ListCover } from '../ui/ListCover';
import { Press } from '../ui/Press';
import { toast } from '../ui/Toast';
import { songAsk } from '../state/songActions';
import { ink, radius, space, type } from '../ui/tokens';

/** A sheet: keep a song in Liked songs or one of the user's playlists, or start a new playlist with it. */
export function AddToPlaylist({ trackId }: { trackId?: string }) {
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const snap = useSnap();
  const likes = useLikes();
  const playlists = usePlaylists();
  const asked = songAsk();
  const track = findTrack(trackId, asked ? [asked.track] : [], snap ? [snap.current, snap.incoming, ...snap.queue] : [], likes.map((l) => l.track), playlists.flatMap((p) => p.tracks));
  const liked = useLiked(track?.id);

  if (!track) {
    return (
      <View style={[styles.root, { padding: space.xxl }]}>
        <Text style={[type.heading, { color: ink.dim }]}>Nothing to add</Text>
      </View>
    );
  }

  const done = (message: string) => {
    Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success);
    router.back();
    setTimeout(() => toast(message), 300);
  };

  return (
    <ScrollView style={styles.root} contentContainerStyle={{ padding: space.l, paddingBottom: insets.bottom + space.xl }}>
      <View style={styles.grabber} />
      <View style={styles.track}>
        <Cover url={track.cover} size={52} recyclingKey={track.id} />
        <View style={{ flex: 1, minWidth: 0 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {track.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
      </View>

      <Text style={[type.overline, styles.overline]}>Save to</Text>
      <Row
        cover={<ListCover title="Liked songs" tracks={[]} size={52} radius={radius.tile} glyph="heart.fill" />}
        title="Liked songs"
        sub={liked ? 'In it · tap to remove' : `${likes.length} songs`}
        on={liked}
        onPress={() => {
          toggleLike(track);
          done(liked ? 'Removed from Liked songs' : 'Added to Liked songs');
        }}
      />
      <Row
        cover={
          <View style={[styles.newCover]}>
            <Icon name="plus" size={22} />
          </View>
        }
        title="New playlist"
        sub="With this song in it"
        onPress={() =>
          Alert.prompt('New playlist', undefined, (name) => {
            if (!name?.trim()) return;
            createPlaylist(name, track);
            done(`Added to ${name.trim()}`);
          })
        }
      />
      {playlists.map((p) => {
        const has = p.tracks.some((t) => t.id === track.id);
        return (
          <Row
            key={p.id}
            cover={<ListCover title={p.name} tracks={p.tracks} size={52} radius={radius.tile} />}
            title={p.name}
            sub={has ? 'Already in it' : `${p.tracks.length} songs`}
            on={has}
            onPress={() => {
              if (has) return;
              addToPlaylist(p.id, track);
              done(`Added to ${p.name}`);
            }}
          />
        );
      })}
    </ScrollView>
  );
}

function Row({ cover, title, sub, on, onPress }: { cover: ReactNode; title: string; sub: string; on?: boolean; onPress: () => void }) {
  return (
    <Press onPress={onPress} scale={0.985} style={styles.row}>
      {cover}
      <View style={{ flex: 1, minWidth: 0 }}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {title}
        </Text>
        <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
          {sub}
        </Text>
      </View>
      {on ? <Icon name="checkmark.circle.fill" size={22} /> : null}
    </Press>
  );
}

function findTrack(id: string | undefined, ...lists: (TrackView | null | undefined)[][]): TrackView | null {
  for (const list of lists) {
    for (const t of list) {
      if (t && (!id || t.id === id)) return t;
    }
  }
  return null;
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.raised },
  grabber: { alignSelf: 'center', width: 36, height: 5, borderRadius: 3, backgroundColor: 'rgba(255,255,255,0.25)', marginBottom: space.l },
  track: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingBottom: space.l },
  overline: { color: ink.dim, marginTop: space.s, marginBottom: space.s },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingVertical: 8 },
  newCover: { width: 52, height: 52, borderRadius: radius.tile, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
});
