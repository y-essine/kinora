import { useEffect, useMemo, useState } from "react";
import { useRouter } from "expo-router";
import { Alert, FlatList, StyleSheet, Text, View } from "react-native";
import * as Kinora from "../../modules/kinora";
import type { Item, TrackView } from "../../modules/kinora";
import { useHistory } from "../data/history";
import { signInYouTube, useYouTubeSignedIn } from "../data/youtube";
import { createPlaylist, useLikes, usePlaylists } from "../data/library";
import { Icon } from "../Icon";
import type { HomeState } from "../data/useHome";
import { playItem } from "../play";
import { isSong, showSong } from "../state/songActions";
import { Cover } from "../ui/Cover";
import { GeneratedCover } from "../ui/GeneratedCover";
import { ListCover } from "../ui/ListCover";
import { Press } from "../ui/Press";
import { ink, radius, space, type } from "../ui/tokens";

type Filter = "playlists" | "played";

/** A row of the list: one of YouTube's (an Item) or one of the user's own (opens its page). */
type Row =
  | { item: Item }
  | {
      own: "liked" | "new" | string;
      title: string;
      sub: string;
      tracks: TrackView[];
    };

const asItem = (t: TrackView): Item => ({
  kind: "video",
  iid: t.id,
  title: t.title,
  subtitle: t.artist,
  cover: t.cover ?? "",
  thumb: t.cover ?? "",
  seconds: t.duration ?? 0,
  badge: "",
  wide: false,
});

/** The account's playlists (YouTube's, Liked music first) and what was played on this phone. */
export function LibraryScreen() {
  const history = useHistory();
  const [filter, setFilter] = useState<Filter>("playlists");
  const [playlists, setPlaylists] = useState<Item[]>(
    () => Kinora.kept<HomeState>("home")?.playlists ?? [],
  );
  const [error, setError] = useState<string | null>(null);
  const likes = useLikes();
  const mine = usePlaylists();
  const router = useRouter();

  const signedIn = useYouTubeSignedIn();
  const [attempt, setAttempt] = useState(0);
  const retry = () => setAttempt((n) => n + 1);
  useEffect(() => {
    setError(null);
    if (!signedIn) {
      setPlaylists([]);
      return;
    }
    let live = true;
    Kinora.playlists().then((r) => {
      if (!live) return;
      if (Kinora.failed(r)) setError(r.error);
      else setPlaylists(r.items);
    });
    return () => {
      live = false;
    };
  }, [signedIn, attempt]);

  const data = useMemo((): Row[] => {
    if (filter === "played")
      return history.tracks.map((t) => ({ item: asItem(t) }));
    const own: Row[] = [
      {
        own: "liked",
        title: "Liked songs",
        sub: `${likes.length} ${likes.length === 1 ? "song" : "songs"} · Kinora`,
        tracks: [],
      },
      ...mine.map((p) => ({
        own: p.id,
        title: p.name,
        sub: `${p.tracks.length} ${p.tracks.length === 1 ? "song" : "songs"} · Kinora`,
        tracks: p.tracks,
      })),
      { own: "new", title: "New playlist", sub: "", tracks: [] },
    ];
    const liked = playlists.filter((p) => p.iid === "LL");
    const yt = [
      ...liked,
      ...playlists.filter((p) => p.iid !== "LL"),
      ...history.sources.filter((s) => !playlists.some((p) => p.iid === s.iid)),
    ];
    return [...own, ...yt.map((item) => ({ item }))];
  }, [filter, playlists, history, likes.length, mine]);

  const openOwn = (id: string) => {
    if (id !== "new")
      return router.push({ pathname: "/list/[id]", params: { id } });
    Alert.prompt(
      "New playlist",
      "Add songs from the player: the + next to the title.",
      (name) => {
        if (!name?.trim()) return;
        const p = createPlaylist(name);
        router.push({ pathname: "/list/[id]", params: { id: p.id } });
      },
    );
  };

  return (
    <FlatList
      style={{ backgroundColor: ink.bg }}
      contentInsetAdjustmentBehavior="automatic"
      data={data}
      keyExtractor={(r, n) =>
        ("own" in r ? `own${r.own}` : r.item.kind + r.item.iid) + n
      }
      ListHeaderComponent={
        <View style={{ paddingTop: space.s }}>
          <View style={styles.top}>
            <Text style={[type.display, styles.title]}>Library</Text>
            <Press
              onPress={() => router.push("/settings")}
              haptic="select"
              accessibilityLabel="Settings"
              style={styles.gear}
            >
              <Icon name="gearshape" size={20} />
            </Press>
          </View>
          <View style={styles.filters}>
            {(["playlists", "played"] as Filter[]).map((f) => (
              <Press
                key={f}
                onPress={() => setFilter(f)}
                haptic="select"
                style={[styles.filter, filter === f && styles.filterOn]}
              >
                <Text
                  style={[
                    type.label,
                    { color: filter === f ? ink.bg : ink.text },
                  ]}
                >
                  {f === "playlists" ? "Playlists" : "Played lately"}
                </Text>
              </Press>
            ))}
          </View>
          {filter === "playlists" && (!signedIn || error) ? (
            <View style={styles.ytCard}>
              <View style={{ flex: 1, gap: 2 }}>
                <Text style={[type.label, { color: ink.text }]}>
                  {!signedIn
                    ? "Your YouTube playlists"
                    : lostSignIn(error)
                      ? "YouTube signed you out"
                      : "YouTube playlists did not load"}
                </Text>
                <Text style={[type.caption, { color: ink.dim }]} numberOfLines={2}>
                  {!signedIn
                    ? "Sign in to see them here, Liked music first."
                    : lostSignIn(error)
                      ? "Sign in again to see your playlists."
                      : error}
                </Text>
              </View>
              <Press
                haptic="light"
                onPress={() => (signedIn && !lostSignIn(error) ? retry() : signInYouTube())}
                style={styles.ytButton}
              >
                <Text style={[type.label, { color: ink.bg }]}>
                  {signedIn && !lostSignIn(error) ? "Retry" : "Sign in"}
                </Text>
              </Press>
            </View>
          ) : null}
        </View>
      }
      ListEmptyComponent={
        <Text style={[type.bodyMedium, styles.empty]}>
          {filter === "played"
            ? "What you play shows up here."
            : "No playlists yet."}
        </Text>
      }
      ListFooterComponent={<View style={{ height: 140 }} />}
      renderItem={({ item: row }) => {
        if ("own" in row) {
          return (
            <Press
              onPress={() => openOwn(row.own)}
              scale={0.985}
              style={styles.row}
            >
              {row.own === "new" ? (
                <View style={styles.newCover}>
                  <Icon name="plus" size={24} />
                </View>
              ) : (
                <ListCover
                  title={row.title}
                  tracks={row.tracks}
                  size={60}
                  radius={radius.tile}
                  glyph={row.own === "liked" ? "heart.fill" : undefined}
                />
              )}
              <View style={{ flex: 1, minWidth: 0 }}>
                <Text
                  style={[type.body, { color: ink.text }]}
                  numberOfLines={1}
                >
                  {row.title}
                </Text>
                {row.sub ? (
                  <Text
                    style={[type.caption, { color: ink.dim, marginTop: 2 }]}
                    numberOfLines={1}
                  >
                    {row.sub}
                  </Text>
                ) : null}
              </View>
            </Press>
          );
        }
        const item = row.item;
        return (
          <Press
            onPress={() => playItem(item)}
            onLongPress={isSong(item) ? () => showSong(item) : undefined}
            scale={0.985}
            style={styles.row}
          >
            {item.cover ? (
              <Cover
                url={item.thumb || item.cover}
                size={60}
                radius={radius.tile}
                recyclingKey={item.iid}
              />
            ) : (
              <GeneratedCover
                title={item.title}
                size={60}
                radius={radius.tile}
                glyph={item.iid === "LL" ? "heart.fill" : undefined}
              />
            )}
            <View style={{ flex: 1, minWidth: 0 }}>
              <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
                {item.title}
              </Text>
              <Text
                style={[type.caption, { color: ink.dim, marginTop: 2 }]}
                numberOfLines={1}
              >
                {item.subtitle}
              </Text>
            </View>
          </Press>
        );
      }}
    />
  );
}

/** The core's words for a sign-in YouTube no longer takes (library.rs SIGN_IN_LOST). */
const lostSignIn = (error: string | null) => !!error && error.startsWith("Signing in to YouTube did not work");

const styles = StyleSheet.create({
  top: {
    flexDirection: "row",
    alignItems: "center",
    paddingLeft: space.l,
    paddingRight: space.xs,
    marginTop: space.s,
  },
  title: { flex: 1, color: ink.text },
  gear: { width: 44, height: 44, alignItems: "center", justifyContent: "center" },
  filters: {
    flexDirection: "row",
    gap: space.s,
    paddingHorizontal: space.l,
    marginTop: space.m,
    marginBottom: space.m,
  },
  filter: {
    height: 32,
    paddingHorizontal: 14,
    borderRadius: radius.pill,
    backgroundColor: ink.tile,
    justifyContent: "center",
  },
  filterOn: { backgroundColor: ink.text },
  row: {
    flexDirection: "row",
    alignItems: "center",
    gap: space.m,
    paddingHorizontal: space.l,
    paddingVertical: 6,
  },
  ytCard: {
    flexDirection: "row",
    alignItems: "center",
    gap: space.m,
    marginHorizontal: space.l,
    marginBottom: space.m,
    padding: space.m,
    paddingLeft: space.l,
    borderRadius: radius.card,
    backgroundColor: ink.tile,
  },
  ytButton: {
    height: 36,
    paddingHorizontal: space.l,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    justifyContent: "center",
  },
  newCover: {
    width: 60,
    height: 60,
    borderRadius: radius.tile,
    backgroundColor: ink.tile,
    alignItems: "center",
    justifyContent: "center",
  },
  empty: { color: ink.dim, paddingHorizontal: space.l, marginTop: space.xl },
});
