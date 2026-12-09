import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert } from 'react-native';
import * as Kinora from '../../modules/kinora';
import type { Chip, FeedPage, Item } from '../../modules/kinora';

/** The chip a first Home opens on, as on the desktop. */
const DEFAULT_CHIP = 'Music';
const FRESH_MS = 15 * 60 * 1000;

export type HomeState = {
  saved: number;
  chips: Chip[];
  chip: number;
  /** YouTube's own mixes from the first page ("My Mix", "Mix - Artist", ...). */
  mixes: Item[];
  /** The account's playlists (Liked music and Watch later included). */
  playlists: Item[];
  feed: Item[];
  next: string | null;
  /** The first chip's feed, to go back to without asking again. */
  all: { feed: Item[]; next: string | null } | null;
};

export const EMPTY_HOME: HomeState = {
  saved: 0,
  chips: [],
  chip: 0,
  mixes: [],
  playlists: [],
  feed: [],
  next: null,
  all: null,
};

/** YouTube's endless mix for the account (RDMM), or what's popular when signed out. */
export const MY_MIX = (signedIn: boolean): Item => ({
  kind: 'mymix',
  iid: 'mymix',
  title: signedIn ? 'My Mix' : 'Popular Mix',
  subtitle: signedIn ? 'YouTube’s endless mix for you' : 'What plays everywhere right now',
  cover: '',
  thumb: '',
  seconds: 0,
  badge: '',
  wide: true,
});

/** A chip's feed: its mixes and playlists first, without repeating the shelf's. */
function feedOf(page: FeedPage, mixes: Item[]): Item[] {
  let lists = page.lists;
  if (page.videos.length > 0) lists = lists.filter((l) => !mixes.some((m) => m.iid === l.iid));
  return [...lists, ...page.videos];
}

/** Home's data: YouTube's Home (chips, mixes, feed) and the account's playlists, kept between launches. */
export function useHome() {
  const [signedIn, setSignedIn] = useState(() => Kinora.signedIn());
  const [home, setHome] = useState<HomeState>(() => Kinora.kept<HomeState>('home') ?? EMPTY_HOME);
  const [busy, setBusy] = useState(false);
  const [feedBusy, setFeedBusy] = useState(false);
  const [moreBusy, setMoreBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ticket = useRef(0);
  const latest = useRef(home);
  latest.current = home;

  const save = (next: HomeState) => {
    setHome(next);
    Kinora.keep('home', next);
  };

  const refresh = useCallback(async () => {
    if (!Kinora.signedIn()) return;
    const home = latest.current;
    const mine = ++ticket.current;
    setBusy(true);
    setError(null);
    const [page, lists] = await Promise.all([Kinora.home(null), Kinora.playlists()]);
    if (mine !== ticket.current) return;
    setBusy(false);
    if (Kinora.failed(page)) {
      setError(page.error);
      return;
    }
    const playlists = Kinora.failed(lists) ? home.playlists : lists.items;
    const wanted = home.chips[home.chip]?.title ?? DEFAULT_CHIP;
    const index = Math.max(0, page.chips.findIndex((c) => c.title === wanted));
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
      if (!Kinora.failed(feed)) save({ ...base, feed: feedOf(feed, base.mixes), next: feed.next });
    }
  }, []);

  useEffect(() => {
    if (signedIn && (home.saved === 0 || Date.now() - home.saved > FRESH_MS)) refresh();
  }, [signedIn]);

  const pickChip = useCallback(async (index: number) => {
    const home = latest.current;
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
    else save({ ...latest.current, chip: index, feed: feedOf(page, home.mixes), next: page.next });
  }, []);

  const more = useCallback(async () => {
    const home = latest.current;
    if (!home.next || moreBusy || feedBusy) return;
    const mine = ticket.current;
    setMoreBusy(true);
    const page = await Kinora.homeMore(home.next);
    setMoreBusy(false);
    if (mine !== ticket.current || Kinora.failed(page)) return;
    const seen = new Set(home.feed.map((i) => i.iid));
    const added = [...page.lists, ...page.videos].filter((i) => !seen.has(i.iid));
    save({ ...latest.current, feed: [...home.feed, ...added], next: page.next });
  }, [moreBusy, feedBusy]);

  const signIn = useCallback(async () => {
    const ok = await Kinora.signIn();
    if (ok) {
      setSignedIn(true);
      setHome(EMPTY_HOME);
      latest.current = EMPTY_HOME;
      refresh();
    }
  }, []);

  const account = useCallback(() => {
    if (!Kinora.signedIn()) return signIn();
    Alert.alert('YouTube account', 'Kinora reads your Home, mixes and playlists with it.', [
      { text: 'Cancel', style: 'cancel' },
      {
        text: 'Sign out',
        style: 'destructive',
        onPress: async () => {
          await Kinora.signOut();
          setSignedIn(false);
          save(EMPTY_HOME);
        },
      },
    ]);
  }, []);

  return { home, signedIn, busy, feedBusy, moreBusy, error, setError, refresh, pickChip, more, signIn, account };
}
