import * as Haptics from 'expo-haptics';
import { Image } from 'expo-image';
import { useRef, useState } from 'react';
import { ActivityIndicator, FlatList, Pressable, StyleSheet, Text, TextInput, View } from 'react-native';
import * as Kinora from '../modules/kinora';
import type { Item, Snapshot } from '../modules/kinora';
import { Icon } from './Icon';
import { clock, color } from './theme';
import { hasSession } from './useDj';

/** Search YouTube; tap plays (mixing into it when something plays), + queues it. */
export function Search({ snap }: { snap: Snapshot | null }) {
  const [query, setQuery] = useState('');
  const [items, setItems] = useState<Item[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [queued, setQueued] = useState<Record<string, boolean>>({});
  const ticket = useRef(0);

  async function run() {
    const q = query.trim();
    if (!q) return;
    const mine = ++ticket.current;
    setBusy(true);
    setError(null);
    const found = await Kinora.search(q);
    if (mine !== ticket.current) return;
    setBusy(false);
    if (found.error !== undefined) {
      setError(found.error);
      setItems([]);
    } else {
      setItems(found.tracks);
    }
  }

  function play(item: Item) {
    Haptics.selectionAsync();
    const err = hasSession(snap) ? Kinora.send({ cmd: 'playNow', item }) : Kinora.send({ cmd: 'start', seed: item.iid });
    if (err) setError(err);
  }

  function queue(item: Item) {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    const err = hasSession(snap) ? Kinora.send({ cmd: 'enqueue', item }) : Kinora.send({ cmd: 'start', seed: item.iid });
    if (err) setError(err);
    else setQueued((q) => ({ ...q, [item.iid]: true }));
  }

  const current = snap?.current?.id;

  return (
    <View style={styles.root}>
      <View style={styles.field}>
        <Icon name="magnifyingglass" size={16} tint={color.dim} />
        <TextInput
          style={styles.input}
          value={query}
          onChangeText={setQuery}
          onSubmitEditing={run}
          placeholder="Songs, artists, a YouTube link"
          placeholderTextColor={color.faint}
          returnKeyType="search"
          autoCorrect={false}
          autoCapitalize="none"
          clearButtonMode="while-editing"
          keyboardAppearance="dark"
        />
        {busy ? <ActivityIndicator color={color.amber} /> : null}
      </View>
      {error ? <Text style={styles.error}>{error}</Text> : null}
      <FlatList
        data={items}
        keyExtractor={(item) => item.iid}
        keyboardDismissMode="on-drag"
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={{ paddingBottom: 24 }}
        ListEmptyComponent={
          busy ? undefined : (
            <Text style={styles.empty}>
              {query ? 'Nothing yet. Press search.' : 'Pick a song: Kinora keeps the mix going with songs like it, beat-matched.'}
            </Text>
          )
        }
        renderItem={({ item }) => (
          <Pressable onPress={() => play(item)} style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
            <Image source={item.thumb || item.cover} style={styles.thumb} contentFit="cover" transition={120} />
            <View style={styles.texts}>
              <Text style={[styles.title, item.iid === current && { color: color.amber }]} numberOfLines={1}>
                {item.title}
              </Text>
              <Text style={styles.sub} numberOfLines={1}>
                {item.subtitle}
                {item.seconds > 0 ? `  ·  ${clock(item.seconds)}` : ''}
              </Text>
            </View>
            <Pressable hitSlop={12} onPress={() => queue(item)} style={styles.add}>
              <Icon name={queued[item.iid] ? 'checkmark' : 'plus'} size={16} tint={queued[item.iid] ? color.amber : color.dim} />
            </Pressable>
          </Pressable>
        )}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  field: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    marginHorizontal: 16,
    marginBottom: 8,
    paddingHorizontal: 12,
    height: 42,
    borderRadius: 12,
    backgroundColor: color.raised,
  },
  input: { flex: 1, color: color.text, fontSize: 16 },
  error: { color: color.red, paddingHorizontal: 20, paddingVertical: 6 },
  empty: { color: color.faint, paddingHorizontal: 24, paddingTop: 40, textAlign: 'center', lineHeight: 20 },
  row: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 16, paddingVertical: 8, gap: 12 },
  pressed: { backgroundColor: color.raised },
  thumb: { width: 52, height: 52, borderRadius: 8, backgroundColor: color.raised },
  texts: { flex: 1, gap: 2 },
  title: { color: color.text, fontSize: 15, fontWeight: '600' },
  sub: { color: color.dim, fontSize: 13 },
  add: { width: 32, height: 32, borderRadius: 16, alignItems: 'center', justifyContent: 'center', backgroundColor: color.raised },
});
