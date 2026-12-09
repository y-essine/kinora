import { useMemo } from 'react';
import { ScrollView, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { GENRES, topArtists, type Genre } from '../data/browse';
import { useHistory } from '../data/history';
import { Icon } from '../Icon';
import { Avatar } from './Avatar';
import { Cover } from './Cover';
import { Press } from './Press';
import { font, ink, radius, space, type } from './tokens';

const ARTIST = 84;
const GAP = space.m;

/**
 * Search before anything is typed: recent searches, the artists heard most here (local history) and
 * genres to browse. Everything runs a plain search (`onPick`); nothing is invented.
 */
export function SearchBrowse({
  recent,
  onClearRecent,
  onPick,
}: {
  recent: string[];
  onClearRecent: () => void;
  onPick: (query: string) => void;
}) {
  const history = useHistory();
  const artists = useMemo(() => topArtists(history.tracks), [history.tracks]);
  const { width } = useWindowDimensions();
  const tile = Math.floor((width - space.l * 2 - GAP) / 2);

  return (
    <View>
      {recent.length > 0 ? (
        <View style={styles.block}>
          <View style={styles.head}>
            <Text style={[type.heading, { color: ink.text }]}>Recent searches</Text>
            <Press onPress={onClearRecent} haptic="light" accessibilityLabel="Clear recent searches" style={styles.clear}>
              <Text style={[type.label, { color: ink.dim }]}>Clear</Text>
            </Press>
          </View>
          <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.chips}>
            {recent.map((r) => (
              <Press key={r} onPress={() => onPick(r)} haptic="select" style={styles.chip}>
                <Icon name="clock.arrow.circlepath" size={14} tint={ink.dim} />
                <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
                  {r}
                </Text>
              </Press>
            ))}
          </ScrollView>
        </View>
      ) : null}

      {artists.length > 0 ? (
        <View style={styles.block}>
          <Text style={[type.heading, styles.title]}>Your artists</Text>
          <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.artists}>
            {artists.map((a) => (
              <Press key={a.name} onPress={() => onPick(a.name)} haptic="select" scale={0.96} style={styles.artist}>
                {a.cover ? (
                  <Cover url={a.cover} size={ARTIST} radius={ARTIST / 2} recyclingKey={a.name} />
                ) : (
                  <Avatar name={a.name} size={ARTIST} />
                )}
                <Text style={[type.label, styles.artistName]} numberOfLines={1}>
                  {a.name}
                </Text>
              </Press>
            ))}
          </ScrollView>
        </View>
      ) : null}

      <View style={styles.block}>
        <Text style={[type.heading, styles.title]}>Browse</Text>
        <View style={styles.grid}>
          {GENRES.map((g) => (
            <GenreTile key={g.label} genre={g} width={tile} onPress={() => onPick(g.query)} />
          ))}
        </View>
      </View>
    </View>
  );
}

function GenreTile({ genre, width, onPress }: { genre: Genre; width: number; onPress: () => void }) {
  return (
    <Press
      onPress={onPress}
      haptic="select"
      scale={0.97}
      accessibilityLabel={genre.label}
      style={[styles.tile, { width, backgroundColor: genre.tone }]}
    >
      {/* A record peeking out of the corner, as on the generated covers. */}
      <View style={styles.disc}>
        <View style={styles.groove}>
          <View style={styles.hole} />
        </View>
      </View>
      <Text style={styles.tileText} numberOfLines={2}>
        {genre.label}
      </Text>
    </Press>
  );
}

const DISC = 92;
const styles = StyleSheet.create({
  block: { marginTop: space.xxl },
  title: { color: ink.text, paddingHorizontal: space.l },
  head: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingLeft: space.l, paddingRight: space.s },
  clear: { paddingHorizontal: space.s, height: 36, justifyContent: 'center' },
  chips: { gap: space.s, paddingHorizontal: space.l, paddingTop: space.s },
  chip: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    height: 36,
    maxWidth: 220,
    paddingHorizontal: space.m,
    borderRadius: radius.pill,
    backgroundColor: ink.tile,
  },
  artists: { gap: space.l, paddingHorizontal: space.l, paddingTop: space.m },
  artist: { width: ARTIST, alignItems: 'center' },
  artistName: { color: ink.text, marginTop: space.s, textAlign: 'center', maxWidth: ARTIST },
  grid: { flexDirection: 'row', flexWrap: 'wrap', gap: GAP, paddingHorizontal: space.l, paddingTop: space.m },
  tile: { height: 88, borderRadius: radius.button, overflow: 'hidden' },
  tileText: { position: 'absolute', left: space.m, top: space.m, right: 56, color: ink.text, fontFamily: font.heavy, fontSize: 17, letterSpacing: -0.3 },
  disc: {
    position: 'absolute',
    right: -DISC * 0.3,
    bottom: -DISC * 0.36,
    width: DISC,
    height: DISC,
    borderRadius: DISC / 2,
    backgroundColor: 'rgba(0,0,0,0.28)',
    alignItems: 'center',
    justifyContent: 'center',
    transform: [{ rotate: '-18deg' }],
  },
  groove: {
    width: DISC * 0.62,
    height: DISC * 0.62,
    borderRadius: DISC * 0.31,
    borderWidth: 1,
    borderColor: 'rgba(255,255,255,0.16)',
    alignItems: 'center',
    justifyContent: 'center',
  },
  hole: { width: DISC * 0.26, height: DISC * 0.26, borderRadius: DISC * 0.13, backgroundColor: 'rgba(255,255,255,0.22)' },
});
