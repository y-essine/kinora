import { useEffect, useMemo, useState } from 'react';
import { FlatList, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import type { Item, TrackView } from '../../modules/kinora';
import { useHistory } from '../data/history';
import type { HomeState } from '../data/useHome';
import { playItem } from '../play';
import { Cover } from '../ui/Cover';
import { GeneratedCover } from '../ui/GeneratedCover';
import { Press } from '../ui/Press';
import { ink, radius, space, type } from '../ui/tokens';

type Filter = 'playlists' | 'played';

const asItem = (t: TrackView): Item => ({
  kind: 'video',
  iid: t.id,
  title: t.title,
  subtitle: t.artist,
  cover: t.cover ?? '',
  thumb: t.cover ?? '',
  seconds: t.duration ?? 0,
  badge: '',
  wide: false,
});

/** The account's playlists (YouTube's, Liked music first) and what was played on this phone. */
export function LibraryScreen() {
  const insets = useSafeAreaInsets();
  const history = useHistory();
  const [filter, setFilter] = useState<Filter>('playlists');
  const [playlists, setPlaylists] = useState<Item[]>(() => Kinora.kept<HomeState>('home')?.playlists ?? []);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!Kinora.signedIn()) return;
    Kinora.playlists().then((r) => (Kinora.failed(r) ? setError(r.error) : setPlaylists(r.items)));
  }, []);

  const data = useMemo(() => {
    if (filter === 'played') return history.tracks.map(asItem);
    const liked = playlists.filter((p) => p.iid === 'LL');
    return [...liked, ...playlists.filter((p) => p.iid !== 'LL'), ...history.sources.filter((s) => !playlists.some((p) => p.iid === s.iid))];
  }, [filter, playlists, history]);

  return (
    <FlatList
      style={{ backgroundColor: ink.bg }}
      contentInsetAdjustmentBehavior="automatic"
      data={data}
      keyExtractor={(i, n) => i.kind + i.iid + n}
      ListHeaderComponent={
        <View style={{ paddingTop: insets.top + space.s }}>
          <Text style={[type.display, styles.title]}>Library</Text>
          <View style={styles.filters}>
            {(['playlists', 'played'] as Filter[]).map((f) => (
              <Press key={f} onPress={() => setFilter(f)} haptic="select" style={[styles.filter, filter === f && styles.filterOn]}>
                <Text style={[type.label, { color: filter === f ? ink.bg : ink.text }]}>{f === 'playlists' ? 'Playlists' : 'Played lately'}</Text>
              </Press>
            ))}
          </View>
          {error ? <Text style={[type.caption, { color: ink.danger, paddingHorizontal: space.l }]}>{error}</Text> : null}
        </View>
      }
      ListEmptyComponent={
        <Text style={[type.bodyMedium, styles.empty]}>
          {filter === 'played' ? 'What you play shows up here.' : Kinora.signedIn() ? 'No playlists yet.' : 'Sign in on Home to see your playlists.'}
        </Text>
      }
      ListFooterComponent={<View style={{ height: 140 }} />}
      renderItem={({ item }) => (
        <Press onPress={() => playItem(item)} scale={0.985} style={styles.row}>
          {item.cover ? (
            <Cover url={item.thumb || item.cover} size={60} radius={radius.tile} recyclingKey={item.iid} />
          ) : (
            <GeneratedCover title={item.title} size={60} radius={radius.tile} glyph={item.iid === 'LL' ? 'heart.fill' : undefined} />
          )}
          <View style={{ flex: 1, minWidth: 0 }}>
            <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
              {item.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
              {item.subtitle}
            </Text>
          </View>
        </Press>
      )}
    />
  );
}

const styles = StyleSheet.create({
  title: { color: ink.text, paddingHorizontal: space.l, marginTop: space.s },
  filters: { flexDirection: 'row', gap: space.s, paddingHorizontal: space.l, marginTop: space.m, marginBottom: space.m },
  filter: { height: 32, paddingHorizontal: 14, borderRadius: radius.pill, backgroundColor: ink.tile, justifyContent: 'center' },
  filterOn: { backgroundColor: ink.text },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, paddingVertical: 6 },
  empty: { color: ink.dim, paddingHorizontal: space.l, marginTop: space.xl },
});
