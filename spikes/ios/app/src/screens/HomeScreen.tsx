import { useRouter } from 'expo-router';
import { memo, useCallback, useMemo } from 'react';
import { FlatList, RefreshControl, ScrollView, StyleSheet, Text, View } from 'react-native';
import type { Item, TrackView } from '../../modules/kinora';
import { useHistory } from '../data/history';
import { MY_MIX, useHome } from '../data/useHome';
import { Icon } from '../Icon';
import { showSong, isSong } from '../state/songActions';
import { playItem } from '../play';
import { useUnread } from '../social/hooks';
import { Cover } from '../ui/Cover';
import { GeneratedCover } from '../ui/GeneratedCover';
import { Press } from '../ui/Press';
import { Skeleton } from '../ui/Skeleton';
import { ink, radius, space, type } from '../ui/tokens';

function greeting(now = new Date()): string {
  const h = now.getHours();
  if (h < 5) return 'Up late';
  if (h < 12) return 'Good morning';
  if (h < 18) return 'Good afternoon';
  return 'Good evening';
}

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

export const HomeScreen = memo(function HomeScreen({
  current,
  onSettings,
}: {
  current?: string;
  onSettings?: () => void;
}) {
  const h = useHome();
  const router = useRouter();
  const history = useHistory();
  const { home, signedIn } = h;

  const play = useCallback(async (item: Item) => {
    const err = await playItem(item);
    if (err) h.setError(err);
  }, []);

  // Six quick picks, all from YouTube or from what was played here: Liked music, My Mix,
  // the mixes and playlists started lately, then the account's playlists.
  const quick = useMemo(() => {
    const liked = home.playlists.find((p) => p.iid === 'LL');
    const picks: Item[] = [...(liked ? [liked] : []), MY_MIX(signedIn), ...history.sources, ...home.playlists];
    const seen = new Set<string>();
    return picks.filter((p) => !seen.has(p.iid) && seen.add(p.iid) && p.iid !== 'WL').slice(0, 6);
  }, [home.playlists, history.sources, signedIn]);

  const recent = useMemo(() => history.tracks.slice(0, 12).map(asItem), [history.tracks]);
  const chipTitle = home.chips[home.chip]?.title;

  const header = (
    <View style={{ paddingTop: space.s }}>
      <View style={styles.top}>
        <Press onPress={() => router.push('/settings')} haptic="select" accessibilityLabel="Settings" hitSlop={6} style={styles.avatar}>
          <Icon name={signedIn ? 'person.fill' : 'person'} size={15} tint={ink.bg} />
        </Press>
        <Text style={[type.display, styles.greeting]} numberOfLines={1}>
          {greeting()}
        </Text>
        <Inbox />
        {onSettings ? (
          <Press onPress={onSettings} accessibilityLabel="Settings" style={styles.iconButton}>
            <Icon name="slider.horizontal.3" size={20} />
          </Press>
        ) : null}
      </View>

      {!signedIn ? (
        <View style={styles.signIn}>
          <Text style={[type.heading, { color: ink.text }]}>Your YouTube, mixed</Text>
          <Text style={[type.bodyMedium, { color: ink.dim, marginTop: space.xs }]}>
            Sign in for your Home, your mixes, Liked music and your playlists.
          </Text>
          <Press onPress={h.signIn} haptic="light" style={styles.signInButton}>
            <Text style={[type.label, { color: ink.bg }]}>Sign in with YouTube</Text>
          </Press>
        </View>
      ) : null}
      {h.error ? <Text style={[type.caption, styles.error]}>{h.error}</Text> : null}

      {home.chips.length > 0 ? (
        <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.chips}>
          {home.chips.map((chip, i) => {
            const on = i === home.chip;
            return (
              <Press key={chip.title + i} onPress={() => h.pickChip(i)} haptic="select" style={[styles.chip, on && styles.chipOn]}>
                <Text style={[type.label, { color: on ? ink.bg : ink.text }]}>{chip.title}</Text>
              </Press>
            );
          })}
        </ScrollView>
      ) : signedIn && h.busy ? (
        <View style={styles.chips}>
          {[64, 96, 72, 84].map((w, i) => (
            <Skeleton key={i} width={w} height={32} radius={radius.pill} />
          ))}
        </View>
      ) : null}

      <View style={styles.quick}>
        {quick.map((item) => (
          <Press key={item.iid} onPress={() => play(item)} haptic="select" scale={0.98} style={styles.quickTile}>
            {item.cover ? (
              <Cover url={item.thumb || item.cover} size={56} radius={0} />
            ) : (
              <GeneratedCover title={item.title} size={56} radius={0} glyph={item.iid === 'LL' ? 'heart.fill' : 'infinity'} />
            )}
            <Text style={[type.label, styles.quickText]} numberOfLines={2}>
              {item.title}
            </Text>
          </Press>
        ))}
      </View>

      {home.mixes.length > 0 ? (
        <Shelf title="Your YouTube mixes" items={home.mixes} size={152} onPlay={play} subtitles />
      ) : signedIn && h.busy ? (
        <ShelfSkeleton size={152} />
      ) : null}
      {recent.length > 0 ? <Shelf title="Played lately" items={recent} size={120} onPlay={play} /> : null}
      {home.playlists.length > 0 ? (
        <Shelf title="Your playlists" items={home.playlists} size={136} onPlay={play} subtitles />
      ) : null}

      {signedIn && chipTitle ? <Text style={[type.heading, styles.feedTitle]}>{chipTitle}</Text> : null}
      {h.feedBusy && home.feed.length === 0
        ? [0, 1, 2, 3].map((i) => (
            <View key={i} style={styles.row}>
              <Skeleton width={52} height={52} />
              <View style={{ flex: 1, gap: 6 }}>
                <Skeleton width="70%" height={14} />
                <Skeleton width="40%" height={12} />
              </View>
            </View>
          ))
        : null}
    </View>
  );

  return (
    <FlatList
      style={{ backgroundColor: ink.bg }}
      contentInsetAdjustmentBehavior="automatic"
      data={home.feed}
      keyExtractor={(item, i) => item.kind + item.iid + i}
      ListHeaderComponent={header}
      renderItem={({ item }) => (
        <FeedRow item={item} playing={item.iid === current} onPlay={play} />
      )}
      onEndReached={h.more}
      onEndReachedThreshold={0.6}
      ListFooterComponent={<View style={{ height: 140 }} />}
      refreshControl={<RefreshControl refreshing={h.busy && home.saved > 0} onRefresh={h.refresh} tintColor={ink.dim} />}
    />
  );
});

/** The way to Messages, with a dot when something is unread or someone new wrote. */
function Inbox() {
  const router = useRouter();
  const unread = useUnread();
  const fresh = unread.messages + unread.requests > 0;
  return (
    <Press onPress={() => router.push('/messages')} haptic="select" accessibilityLabel={fresh ? 'Messages, unread' : 'Messages'} hitSlop={6} style={styles.inbox}>
      <Icon name="paperplane" size={21} />
      {fresh ? <View style={styles.inboxDot} /> : null}
    </Press>
  );
}

function Shelf({
  title,
  items,
  size,
  onPlay,
  subtitles,
}: {
  title: string;
  items: Item[];
  size: number;
  onPlay: (item: Item) => void;
  subtitles?: boolean;
}) {
  return (
    <View style={styles.shelf}>
      <Text style={[type.heading, styles.shelfTitle]}>{title}</Text>
      <FlatList
        horizontal
        data={items}
        keyExtractor={(item, i) => item.kind + item.iid + i}
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={styles.shelfRow}
        renderItem={({ item }) => (
          <Press onPress={() => onPlay(item)} onLongPress={isSong(item) ? () => showSong(item) : undefined} haptic="select" scale={0.98} style={{ width: size }}>
            {item.cover ? (
              <Cover url={item.cover} size={size} radius={radius.card} recyclingKey={item.iid} />
            ) : (
              <GeneratedCover title={item.title} size={size} radius={radius.card} />
            )}
            <Text style={[type.label, styles.shelfName]} numberOfLines={1}>
              {item.title}
            </Text>
            {subtitles && item.subtitle ? (
              <Text style={[type.caption, { color: ink.dim }]} numberOfLines={2}>
                {item.subtitle}
              </Text>
            ) : null}
          </Press>
        )}
      />
    </View>
  );
}

function ShelfSkeleton({ size }: { size: number }) {
  return (
    <View style={styles.shelf}>
      <Skeleton width={180} height={20} style={{ marginHorizontal: space.l }} />
      <View style={[styles.shelfRow, { flexDirection: 'row', marginTop: space.m }]}>
        {[0, 1, 2].map((i) => (
          <Skeleton key={i} width={size} height={size} radius={radius.card} />
        ))}
      </View>
    </View>
  );
}

const FeedRow = memo(function FeedRow({
  item,
  playing,
  onPlay,
}: {
  item: Item;
  playing: boolean;
  onPlay: (item: Item) => void;
}) {
  const track = item.kind === 'song' || item.kind === 'video';
  return (
    <Press onPress={() => onPlay(item)} onLongPress={() => track && showSong(item)} scale={0.985} style={styles.row}>
      <Cover url={item.thumb || item.cover} size={52} recyclingKey={item.iid} />
      <View style={{ flex: 1, minWidth: 0 }}>
        <Text style={[type.body, { color: playing ? ink.text : ink.text }]} numberOfLines={1}>
          {playing ? '▶︎ ' : ''}
          {item.title}
        </Text>
        <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
          {item.subtitle}
        </Text>
      </View>
      {track ? (
        <Press onPress={() => showSong(item)} accessibilityLabel={`More for ${item.title}`} style={styles.iconButton} scale={0.9}>
          <Icon name="ellipsis" size={16} tint={ink.dim} />
        </Press>
      ) : null}
    </Press>
  );
});

const styles = StyleSheet.create({
  top: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 44 },
  avatar: {
    width: 32,
    height: 32,
    borderRadius: 16,
    backgroundColor: ink.text,
    alignItems: 'center',
    justifyContent: 'center',
  },
  greeting: { flex: 1, color: ink.text },
  inbox: { width: 40, height: 44, alignItems: 'flex-end', justifyContent: 'center' },
  inboxDot: { position: 'absolute', top: 9, right: -5, width: 8, height: 8, borderRadius: 4, backgroundColor: ink.text },
  iconButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  signIn: {
    marginHorizontal: space.l,
    marginTop: space.l,
    padding: space.xl,
    borderRadius: radius.sheet,
    backgroundColor: ink.raised,
  },
  signInButton: {
    alignSelf: 'flex-start',
    marginTop: space.l,
    height: 40,
    paddingHorizontal: space.xl,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    justifyContent: 'center',
  },
  error: { color: ink.danger, paddingHorizontal: space.l, marginTop: space.s },
  chips: { flexDirection: 'row', gap: space.s, paddingHorizontal: space.l, marginTop: space.m },
  chip: { height: 32, paddingHorizontal: 14, borderRadius: radius.pill, backgroundColor: ink.tile, justifyContent: 'center' },
  chipOn: { backgroundColor: ink.text },
  quick: { flexDirection: 'row', flexWrap: 'wrap', gap: space.s, paddingHorizontal: space.l, marginTop: space.l },
  quickTile: {
    width: '48.8%',
    flexGrow: 1,
    height: 56,
    borderRadius: radius.tile,
    overflow: 'hidden',
    backgroundColor: ink.tile,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
  },
  quickText: { flex: 1, color: ink.text, paddingRight: space.s },
  shelf: { marginTop: 28 },
  shelfTitle: { color: ink.text, paddingHorizontal: space.l },
  shelfRow: { gap: 14, paddingHorizontal: space.l, paddingTop: space.m },
  shelfName: { color: ink.text, marginTop: space.s },
  feedTitle: { color: ink.text, paddingHorizontal: space.l, marginTop: 28, marginBottom: space.s },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, paddingVertical: 6 },
});
