import { useRouter } from 'expo-router';
import { useEffect, useRef, useState } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../../modules/kinora';
import type { TrackView } from '../../../modules/kinora';
import { useHistory } from '../../data/history';
import { useLikes } from '../../data/library';
import { useSnap } from '../../state/dj';
import { shownTrack } from '../../state/handover';
import { pickAsk } from '../../state/socialActions';
import { toTrack } from '../../state/songActions';
import { ink, space, type } from '../../ui/tokens';
import { Empty, Overline, RowsSkeleton, SheetHead, TrackRow } from './parts';
import { SearchField } from './SearchField';

/**
 * A sheet to pick one song for a message: what plays now, what was played lately, liked songs, or a
 * search. The song tapped goes to whoever opened the sheet (state/socialActions.ts `pickSong`).
 */
export function PickSong() {
  const [onPick] = useState(() => pickAsk());
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const playing = shownTrack(useSnap());
  const history = useHistory();
  const likes = useLikes();
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<TrackView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const ticket = useRef(0);

  // Searches 350 ms after the last key, like the Search tab.
  useEffect(() => {
    const q = query.trim();
    const mine = ++ticket.current;
    setError(null);
    if (!q) return setFound(null);
    const timer = setTimeout(async () => {
      const got = await Kinora.search(q);
      if (mine !== ticket.current) return;
      if (got.error !== undefined) {
        setError(got.error);
        setFound([]);
      } else setFound(got.tracks.map(toTrack));
    }, 350);
    return () => clearTimeout(timer);
  }, [query]);

  const pick = (t: TrackView) => {
    router.back();
    onPick?.(t);
  };
  const recent = history.tracks.filter((t) => t.id !== playing?.id).slice(0, 6);
  const liked = likes.map((l) => l.track).slice(0, 20);
  const asking = query.trim().length > 0;
  const nothing = !playing && recent.length === 0 && liked.length === 0;

  return (
    <View style={styles.root}>
      <SheetHead title="Send a song" onDone={() => router.back()} done="Cancel" />
      <SearchField name="song-search" value={query} onChange={setQuery} placeholder="Search songs" />
      <ScrollView keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" showsVerticalScrollIndicator={false} contentContainerStyle={{ paddingBottom: insets.bottom + space.xl }}>
        {asking ? (
          found === null ? (
            <View style={{ marginTop: space.m }}>
              <RowsSkeleton rows={5} round={false} />
            </View>
          ) : found.length === 0 ? (
            <Empty icon="magnifyingglass" title={error ? 'Search didn’t work' : 'No songs found'} body={error ?? undefined} style={styles.empty} />
          ) : (
            <View style={{ marginTop: space.m }}>
              {found.map((t) => (
                <TrackRow key={t.id} track={t} onPress={() => pick(t)} />
              ))}
            </View>
          )
        ) : nothing ? (
          <Empty icon="music.note" title="Search for a song" body="What you play and like shows here next time." style={styles.empty} />
        ) : (
          <>
            {playing ? (
              <>
                <Overline>Playing now</Overline>
                <TrackRow track={playing} onPress={() => pick(playing)} />
              </>
            ) : null}
            {recent.length > 0 ? (
              <>
                <Overline>Played lately</Overline>
                {recent.map((t) => (
                  <TrackRow key={t.id} track={t} onPress={() => pick(t)} />
                ))}
              </>
            ) : null}
            {liked.length > 0 ? (
              <>
                <Overline>Liked songs</Overline>
                {liked.map((t) => (
                  <TrackRow key={t.id} track={t} onPress={() => pick(t)} />
                ))}
              </>
            ) : null}
          </>
        )}
        {error && found?.length ? <Text style={[type.caption, { color: ink.danger, padding: space.l }]}>{error}</Text> : null}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.raised },
  empty: { marginTop: space.huge },
});
