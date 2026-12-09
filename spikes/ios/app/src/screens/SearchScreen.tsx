import { Stack, useLocalSearchParams } from 'expo-router';
import { useEffect, useRef, useState } from 'react';
import { FlatList, Platform, StyleSheet, Text, TextInput, View } from 'react-native';
import type { SearchBarCommands } from 'react-native-screens';
import * as Kinora from '../../modules/kinora';
import type { Item } from '../../modules/kinora';
import { Icon } from '../Icon';
import { playItem, queueItem } from '../play';
import { useSnap } from '../state/dj';
import { clock } from '../theme';
import { Cover } from '../ui/Cover';
import { Press } from '../ui/Press';
import { SearchBrowse } from '../ui/SearchBrowse';
import { Skeleton } from '../ui/Skeleton';
import { ink, radius, space, type } from '../ui/tokens';

const RECENT_MAX = 12;
type Results = { tracks: Item[]; lists: Item[]; corrected: string };

/** Search YouTube as you type: top result, songs, then albums and playlists. */
export function SearchScreen() {
  const params = useLocalSearchParams<{ q?: string }>();
  const snap = useSnap();
  const [query, setQuery] = useState(params.q ?? '');
  const [results, setResults] = useState<Results | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recent, setRecent] = useState<string[]>(() => Kinora.kept<string[]>('recent-searches') ?? []);
  const ticket = useRef(0);
  const bar = useRef<SearchBarCommands>(null);

  useEffect(() => {
    if (params.q) pick(params.q);
  }, [params.q]);

  // Searches 350 ms after the last key.
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setResults(null);
      setBusy(false);
      return;
    }
    const mine = ++ticket.current;
    setBusy(true);
    const timer = setTimeout(async () => {
      const found = await Kinora.search(q);
      if (mine !== ticket.current) return;
      setBusy(false);
      if (found.error !== undefined) {
        setError(found.error);
        setResults(null);
      } else {
        setError(null);
        setResults(found);
      }
    }, 350);
    return () => clearTimeout(timer);
  }, [query]);

  /** Runs a suggested search: the native bar keeps its own text, so it is told too. */
  const pick = (q: string) => {
    setQuery(q);
    bar.current?.setText(q);
  };
  const remember = (q: string) => {
    if (!q) return;
    const next = [q, ...recent.filter((r) => r.toLowerCase() !== q.toLowerCase())].slice(0, RECENT_MAX);
    setRecent(next);
    Kinora.keep('recent-searches', next);
  };
  const play = async (item: Item) => {
    if (query.trim()) remember(query.trim());
    const err = await playItem(item);
    if (err) setError(err);
  };

  const [top, ...songs] = results?.tracks ?? [];
  const current = snap?.current?.id;

  const header = (
    <View>
      {Platform.OS === 'web' ? (
        <View style={styles.webField}>
          <Icon name="magnifyingglass" size={16} tint={ink.dim} />
          <TextInput
            value={query}
            onChangeText={setQuery}
            placeholder="Songs, artists, mixes"
            placeholderTextColor={ink.dim}
            selectionColor={ink.text}
            cursorColor={ink.text}
            keyboardAppearance="dark"
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="search"
            onSubmitEditing={() => remember(query.trim())}
            style={[type.body, styles.webInput]}
          />
        </View>
      ) : null}
      {error ? <Text style={[type.caption, styles.error]}>{error}</Text> : null}
      {results?.corrected ? (
        <Text style={[type.caption, styles.corrected]}>Showing results for “{results.corrected}”</Text>
      ) : null}
      {top ? (
        <View style={styles.block}>
          <Text style={[type.heading, styles.title]}>Top result</Text>
          <Press onPress={() => play(top)} haptic="select" scale={0.98} style={styles.top}>
            <Cover url={top.cover || top.thumb} size={92} radius={radius.card} recyclingKey={top.iid} />
            <Text style={[type.title, { color: ink.text, marginTop: space.m }]} numberOfLines={2}>
              {top.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
              {top.subtitle}
            </Text>
            <View style={styles.topPlay}>
              <Icon name="play.fill" size={20} tint={ink.bg} />
            </View>
          </Press>
        </View>
      ) : null}
      {(results?.lists.length ?? 0) > 0 ? (
        <View style={styles.block}>
          <Text style={[type.heading, styles.title]}>Albums and playlists</Text>
          <FlatList
            horizontal
            data={results!.lists}
            keyExtractor={(i) => i.kind + i.iid}
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={{ gap: 14, paddingHorizontal: space.l, paddingTop: space.m }}
            renderItem={({ item }) => (
              <Press onPress={() => play(item)} haptic="select" scale={0.98} style={{ width: 132 }}>
                <Cover url={item.cover} size={132} radius={radius.card} recyclingKey={item.iid} />
                <Text style={[type.label, { color: ink.text, marginTop: space.s }]} numberOfLines={1}>
                  {item.title}
                </Text>
                <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
                  {item.subtitle}
                </Text>
              </Press>
            )}
          />
        </View>
      ) : null}
      {songs.length > 0 ? <Text style={[type.heading, styles.title, { marginTop: 28 }]}>Songs</Text> : null}
      {busy && !results
        ? [0, 1, 2, 3, 4].map((i) => (
            <View key={i} style={styles.row}>
              <Skeleton width={48} height={48} />
              <View style={{ flex: 1, gap: 6 }}>
                <Skeleton width="65%" height={14} />
                <Skeleton width="35%" height={12} />
              </View>
            </View>
          ))
        : null}
      {!query.trim() ? (
        <SearchBrowse recent={recent} onClearRecent={() => (setRecent([]), Kinora.keep('recent-searches', []))} onPick={pick} />
      ) : null}
    </View>
  );

  return (
    <>
      <Stack.Screen
        options={{
          headerSearchBarOptions: {
            ref: bar,
            placeholder: 'Songs, artists, mixes',
            onChangeText: (e) => setQuery(e.nativeEvent.text),
            onSearchButtonPress: (e) => remember(e.nativeEvent.text.trim()),
            onCancelButtonPress: () => setQuery(''),
            hideWhenScrolling: false,
            autoCapitalize: 'none',
            // Typed text and the caret in the app's ink; the bar's dark look (and its dark keyboard)
            // comes from headerUserInterfaceStyle in search/_layout.tsx.
            textColor: ink.text,
            tintColor: ink.text,
            hintTextColor: ink.dim,
            headerIconColor: ink.text,
          },
        }}
      />
      <FlatList
        style={{ backgroundColor: ink.bg }}
        contentInsetAdjustmentBehavior="automatic"
        keyboardDismissMode="on-drag"
        data={songs}
        keyExtractor={(i) => i.kind + i.iid}
        ListHeaderComponent={header}
        ListFooterComponent={<View style={{ height: 140 }} />}
        renderItem={({ item }) => (
          <Press onPress={() => play(item)} onLongPress={() => queueItem(item)} scale={0.985} style={styles.row}>
            <Cover url={item.thumb || item.cover} size={48} recyclingKey={item.iid} />
            <View style={{ flex: 1, minWidth: 0 }}>
              <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
                {item.iid === current ? '▶︎ ' : ''}
                {item.title}
              </Text>
              <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
                {item.subtitle}
                {item.seconds > 0 ? ` · ${clock(item.seconds)}` : ''}
              </Text>
            </View>
            <Press onPress={() => queueItem(item)} haptic="light" accessibilityLabel="Add to queue" style={styles.add}>
              <Icon name="text.badge.plus" size={18} tint={ink.dim} />
            </Press>
          </Press>
        )}
      />
    </>
  );
}

const styles = StyleSheet.create({
  webField: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: space.s,
    marginHorizontal: space.l,
    marginTop: 104,
    height: 40,
    paddingHorizontal: space.m,
    borderRadius: radius.button,
    backgroundColor: ink.elevated,
  },
  webInput: { flex: 1, color: ink.text, outlineWidth: 0 },
  error: { color: ink.danger, paddingHorizontal: space.l, marginTop: space.s },
  corrected: { color: ink.dim, paddingHorizontal: space.l, marginTop: space.s },
  block: { marginTop: space.xl },
  title: { color: ink.text, paddingHorizontal: space.l },
  top: { marginHorizontal: space.l, marginTop: space.m, padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  topPlay: {
    position: 'absolute',
    right: space.l,
    bottom: space.l,
    width: 48,
    height: 48,
    borderRadius: 24,
    backgroundColor: ink.text,
    alignItems: 'center',
    justifyContent: 'center',
  },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, paddingVertical: 6 },
  add: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
});
