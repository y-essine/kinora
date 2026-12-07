import { Image } from "expo-image";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  FlatList,
  Pressable,
  RefreshControl,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from "react-native";
import * as Kinora from "../modules/kinora";
import type { Chip, FeedPage, Item } from "../modules/kinora";
import { Icon } from "./Icon";
import { isTrack, playItem, queueItem } from "./play";
import { clock, color } from "./theme";

/** The chip a first Home opens on, as on the desktop. */
const DEFAULT_CHIP = "Music";
const FRESH_MS = 15 * 60 * 1000;

type HomeState = {
  saved: number;
  chips: Chip[];
  chip: number;
  /** The first page's mixes and playlists: the "Made for you" shelf. */
  mixes: Item[];
  playlists: Item[];
  feed: Item[];
  next: string | null;
  /** The first chip's feed, to go back to without asking again. */
  all: { feed: Item[]; next: string | null } | null;
};

const EMPTY: HomeState = {
  saved: 0,
  chips: [],
  chip: 0,
  mixes: [],
  playlists: [],
  feed: [],
  next: null,
  all: null,
};

const MY_MIX = (signedIn: boolean): Item => ({
  kind: "mymix",
  iid: "mymix",
  title: signedIn ? "My Mix" : "Popular Mix",
  subtitle: signedIn
    ? "Picked for you, without an end"
    : "What plays everywhere right now",
  cover: "",
  thumb: "",
  seconds: 0,
  badge: "",
  wide: true,
});

/** A chip's feed: its mixes and playlists first, without repeating the shelf's. */
function feedOf(page: FeedPage, mixes: Item[]): Item[] {
  let lists = page.lists;
  if (page.videos.length > 0)
    lists = lists.filter((l) => !mixes.some((m) => m.iid === l.iid));
  return [...lists, ...page.videos];
}

export const Home = memo(function Home({
  current,
  onSearch,
}: {
  current?: string;
  onSearch: () => void;
}) {
  const [signedIn, setSignedIn] = useState(() => Kinora.signedIn());
  const [home, setHome] = useState<HomeState>(
    () => Kinora.kept<HomeState>("home") ?? EMPTY,
  );
  const [busy, setBusy] = useState(false);
  const [feedBusy, setFeedBusy] = useState(false);
  const [moreBusy, setMoreBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ticket = useRef(0);

  const save = (next: HomeState) => {
    setHome(next);
    Kinora.keep("home", next);
  };

  const refresh = useCallback(async () => {
    if (!Kinora.signedIn()) return;
    const mine = ++ticket.current;
    setBusy(true);
    setError(null);
    const [page, lists] = await Promise.all([
      Kinora.home(null),
      Kinora.playlists(),
    ]);
    if (mine !== ticket.current) return;
    setBusy(false);
    if (Kinora.failed(page)) {
      setError(page.error);
      return;
    }
    const playlists = Kinora.failed(lists) ? home.playlists : lists.items;
    const wanted = home.chips[home.chip]?.title ?? DEFAULT_CHIP;
    const index = Math.max(
      0,
      page.chips.findIndex((c) => c.title === wanted),
    );
    const token = index > 0 ? page.chips[index]?.token : null;
    const base: HomeState = {
      saved: Date.now(),
      chips: page.chips,
      chip: token ? index : 0,
      mixes: page.lists,
      playlists,
      feed: token ? home.feed : page.videos,
      next: token ? home.next : page.next,
      all: { feed: page.videos, next: page.next },
    };
    save(base);
    if (token) {
      setFeedBusy(true);
      const feed = await Kinora.home(token);
      setFeedBusy(false);
      if (mine !== ticket.current) return;
      if (!Kinora.failed(feed))
        save({ ...base, feed: feedOf(feed, base.mixes), next: feed.next });
    }
  }, [home]);

  useEffect(() => {
    if (signedIn && Date.now() - home.saved > FRESH_MS) refresh();
    else if (signedIn && home.saved === 0) refresh();
  }, [signedIn]);

  async function pickChip(index: number) {
    const chip = home.chips[index];
    if (!chip || index === home.chip) return;
    const mine = ++ticket.current;
    if (index === 0 && home.all) {
      save({ ...home, chip: 0, feed: home.all.feed, next: home.all.next });
      return;
    }
    setHome({ ...home, chip: index, feed: [], next: null });
    setFeedBusy(true);
    const page = await Kinora.home(chip.token);
    setFeedBusy(false);
    if (mine !== ticket.current) return;
    if (Kinora.failed(page)) setError(page.error);
    else
      save({
        ...home,
        chip: index,
        feed: feedOf(page, home.mixes),
        next: page.next,
      });
  }

  async function more() {
    if (!home.next || moreBusy || feedBusy) return;
    const mine = ticket.current;
    setMoreBusy(true);
    const page = await Kinora.homeMore(home.next);
    setMoreBusy(false);
    if (mine !== ticket.current || Kinora.failed(page)) return;
    const seen = new Set(home.feed.map((i) => i.iid));
    const added = [...page.lists, ...page.videos].filter(
      (i) => !seen.has(i.iid),
    );
    save({ ...home, feed: [...home.feed, ...added], next: page.next });
  }

  async function signIn() {
    const ok = await Kinora.signIn();
    if (ok) {
      setSignedIn(true);
      setHome(EMPTY);
      refresh();
    }
  }

  function account() {
    if (!signedIn) return signIn();
    Alert.alert(
      "YouTube account",
      "Kinora reads your Home, mixes and playlists with it.",
      [
        { text: "Cancel", style: "cancel" },
        {
          text: "Sign out",
          style: "destructive",
          onPress: async () => {
            await Kinora.signOut();
            setSignedIn(false);
            save(EMPTY);
          },
        },
      ],
    );
  }

  async function play(item: Item) {
    const err = await playItem(item);
    if (err) setError(err);
  }

  const shelves = [
    {
      key: "mixes",
      title: "Made for you",
      items: [MY_MIX(signedIn), ...home.mixes],
    },
    ...(home.playlists.length
      ? [{ key: "playlists", title: "Your playlists", items: home.playlists }]
      : []),
  ];

  const header = (
    <View>
      <View style={styles.bar}>
        <Text style={styles.brand}>Kinora</Text>
        <Pressable hitSlop={10} onPress={onSearch} style={styles.round}>
          <Icon name="magnifyingglass" size={18} />
        </Pressable>
        <Pressable hitSlop={10} onPress={account} style={styles.round}>
          <Icon
            name={signedIn ? "person.crop.circle.fill" : "person.crop.circle"}
            size={20}
            tint={signedIn ? color.amber : color.text}
          />
        </Pressable>
      </View>
      {!signedIn ? (
        <View style={styles.signIn}>
          <Text style={styles.signInText}>
            Sign in to YouTube for your Home, your mixes and your playlists.
          </Text>
          <Pressable onPress={signIn} style={styles.signInButton}>
            <Text style={styles.signInButtonText}>Sign in</Text>
          </Pressable>
        </View>
      ) : null}
      {error ? <Text style={styles.error}>{error}</Text> : null}
      {home.chips.length > 0 ? (
        <ScrollView
          horizontal
          showsHorizontalScrollIndicator={false}
          contentContainerStyle={styles.chips}
        >
          {home.chips.map((chip, i) => (
            <Pressable
              key={chip.title + i}
              onPress={() => pickChip(i)}
              style={[styles.chip, i === home.chip && styles.chipOn]}
            >
              <Text
                style={[styles.chipText, i === home.chip && styles.chipTextOn]}
              >
                {chip.title}
              </Text>
            </Pressable>
          ))}
        </ScrollView>
      ) : null}
      {shelves.map((shelf) => (
        <View key={shelf.key} style={styles.shelf}>
          <Text style={styles.shelfTitle}>{shelf.title}</Text>
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={styles.shelfRow}
          >
            {shelf.items.map((item) => (
              <Card
                key={item.kind + item.iid}
                item={item}
                onPress={() => play(item)}
              />
            ))}
          </ScrollView>
        </View>
      ))}
      {signedIn ? (
        <Text style={[styles.shelfTitle, { marginTop: 18 }]}>
          {home.chips[home.chip]?.title ?? "For you"}
        </Text>
      ) : null}
      {feedBusy && home.feed.length === 0 ? (
        <ActivityIndicator color={color.amber} style={{ marginTop: 24 }} />
      ) : null}
    </View>
  );

  return (
    <FlatList
      data={home.feed}
      keyExtractor={(item, i) => item.kind + item.iid + i}
      ListHeaderComponent={header}
      renderItem={({ item }) => (
        <Row
          item={item}
          current={current}
          onPress={() => play(item)}
          onQueue={() => queueItem(item)}
        />
      )}
      onEndReached={more}
      onEndReachedThreshold={0.6}
      ListFooterComponent={
        moreBusy ? (
          <ActivityIndicator color={color.amber} style={{ margin: 20 }} />
        ) : (
          <View style={{ height: 24 }} />
        )
      }
      refreshControl={
        <RefreshControl
          refreshing={busy}
          onRefresh={refresh}
          tintColor={color.amber}
        />
      }
      contentContainerStyle={{ paddingBottom: 120 }}
    />
  );
});

function Card({ item, onPress }: { item: Item; onPress: () => void }) {
  const wide = item.wide;
  const mine = item.kind === "mymix";
  return (
    <Pressable
      onPress={onPress}
      style={({ pressed }) => [
        { width: wide ? 220 : 150, opacity: pressed ? 0.7 : 1 },
      ]}
    >
      {mine ? (
        <View
          style={[
            styles.cardArt,
            styles.myMix,
            { aspectRatio: wide ? 16 / 9 : 1 },
          ]}
        >
          <Icon name="infinity" size={34} tint={color.bg} weight="bold" />
        </View>
      ) : (
        <View>
          <Image
            source={item.thumb || item.cover}
            style={[styles.cardArt, { aspectRatio: wide ? 16 / 9 : 1 }]}
            contentFit="cover"
            transition={150}
          />
          {item.badge ? (
            <View style={styles.cardBadge}>
              <Icon name="list.bullet" size={10} tint={color.text} />
              <Text style={styles.cardBadgeText}>{item.badge}</Text>
            </View>
          ) : null}
        </View>
      )}
      <Text style={styles.cardTitle} numberOfLines={2}>
        {item.title}
      </Text>
      <Text style={styles.cardSub} numberOfLines={1}>
        {item.subtitle}
      </Text>
    </Pressable>
  );
}

function Row({
  item,
  current,
  onPress,
  onQueue,
}: {
  item: Item;
  current?: string;
  onPress: () => void;
  onQueue: () => void;
}) {
  const track = isTrack(item);
  return (
    <Pressable
      onPress={onPress}
      style={({ pressed }) => [
        styles.row,
        pressed && { backgroundColor: color.raised },
      ]}
    >
      <View>
        <Image
          source={item.thumb || item.cover}
          style={styles.rowThumb}
          contentFit="cover"
          transition={120}
        />
        {item.seconds > 0 ? (
          <Text style={styles.rowTime}>{clock(item.seconds)}</Text>
        ) : null}
        {!track && item.badge ? (
          <Text style={styles.rowTime}>{item.badge} ▸</Text>
        ) : null}
      </View>
      <View style={{ flex: 1, gap: 3 }}>
        <Text
          style={[
            styles.rowTitle,
            item.iid === current && { color: color.amber },
          ]}
          numberOfLines={2}
        >
          {item.title}
        </Text>
        <Text style={styles.rowSub} numberOfLines={1}>
          {item.subtitle}
        </Text>
      </View>
      {track ? (
        <Pressable hitSlop={12} onPress={onQueue} style={styles.add}>
          <Icon name="plus" size={15} tint={color.dim} />
        </Pressable>
      ) : null}
    </Pressable>
  );
}

const styles = StyleSheet.create({
  bar: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingHorizontal: 20,
    paddingTop: 6,
    paddingBottom: 10,
  },
  brand: {
    flex: 1,
    color: color.text,
    fontSize: 30,
    fontWeight: "800",
    letterSpacing: -0.8,
  },
  round: {
    width: 38,
    height: 38,
    borderRadius: 19,
    backgroundColor: color.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  signIn: {
    marginHorizontal: 16,
    marginBottom: 8,
    padding: 16,
    borderRadius: 14,
    backgroundColor: color.raised,
    gap: 12,
  },
  signInText: { color: color.dim, fontSize: 14, lineHeight: 19 },
  signInButton: {
    alignSelf: "flex-start",
    paddingHorizontal: 18,
    paddingVertical: 9,
    borderRadius: 20,
    backgroundColor: color.amber,
  },
  signInButtonText: { color: color.bg, fontWeight: "700", fontSize: 14 },
  error: { color: color.red, paddingHorizontal: 20, paddingVertical: 6 },
  chips: { paddingHorizontal: 16, gap: 8, paddingVertical: 6 },
  chip: {
    paddingHorizontal: 14,
    paddingVertical: 7,
    borderRadius: 16,
    backgroundColor: color.raised,
  },
  chipOn: { backgroundColor: color.text },
  chipText: { color: color.text, fontSize: 14, fontWeight: "600" },
  chipTextOn: { color: color.bg },
  shelf: { marginTop: 14 },
  shelfTitle: {
    color: color.text,
    fontSize: 20,
    fontWeight: "700",
    paddingHorizontal: 20,
    marginBottom: 10,
  },
  shelfRow: { paddingHorizontal: 16, gap: 12 },
  cardArt: { width: "100%", borderRadius: 10, backgroundColor: color.raised },
  myMix: {
    backgroundColor: color.amber,
    alignItems: "center",
    justifyContent: "center",
  },
  cardBadge: {
    position: "absolute",
    right: 6,
    bottom: 6,
    flexDirection: "row",
    alignItems: "center",
    gap: 4,
    paddingHorizontal: 6,
    paddingVertical: 2,
    borderRadius: 6,
    backgroundColor: "rgba(0,0,0,0.7)",
  },
  cardBadgeText: { color: color.text, fontSize: 11, fontWeight: "700" },
  cardTitle: {
    color: color.text,
    fontSize: 14,
    fontWeight: "600",
    marginTop: 8,
  },
  cardSub: { color: color.dim, fontSize: 12, marginTop: 2 },
  row: {
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    paddingHorizontal: 16,
    paddingVertical: 8,
  },
  rowThumb: {
    width: 128,
    aspectRatio: 16 / 9,
    borderRadius: 8,
    backgroundColor: color.raised,
  },
  rowTime: {
    position: "absolute",
    right: 4,
    bottom: 4,
    color: color.text,
    fontSize: 11,
    fontWeight: "700",
    backgroundColor: "rgba(0,0,0,0.75)",
    paddingHorizontal: 4,
    borderRadius: 4,
    overflow: "hidden",
  },
  rowTitle: {
    color: color.text,
    fontSize: 14,
    fontWeight: "600",
    lineHeight: 18,
  },
  rowSub: { color: color.dim, fontSize: 12 },
  add: {
    width: 30,
    height: 30,
    borderRadius: 15,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.raised,
  },
});
