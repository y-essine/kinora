import { FlatList, StyleSheet, Text, View } from 'react-native';
import { Icon } from '../../Icon';
import { playItem, trackItem } from '../../play';
import { activity, live } from '../../social/format';
import { shownName, type FriendNow, type Now } from '../../social/types';
import { showSong } from '../../state/songActions';
import { Avatar } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { toast } from '../../ui/Toast';
import { ink, radius, space, type } from '../../ui/tokens';
import { useOpenProfile } from './parts';

const SIZE = 132;

/** Plays what a friend is playing (mixed in if something already plays). */
export async function playSame(now: Now) {
  const error = await playItem(trackItem(now.track));
  if (error) toast(error);
}

/**
 * Friends and what they play, side by side: the cover plays the same song here, the name opens the
 * profile. Live ones come first and say "Listening now"; the others say how long ago.
 */
export function FriendsNowRow({ friends }: { friends: FriendNow[] }) {
  const open = useOpenProfile();
  return (
    <FlatList
      horizontal
      data={friends}
      keyExtractor={(f) => f.user.id}
      showsHorizontalScrollIndicator={false}
      contentContainerStyle={styles.row}
      renderItem={({ item }) => {
        const name = shownName(item.user);
        const on = live(item);
        return (
          <View style={{ width: SIZE }}>
            <Press onPress={() => playSame(item)} onLongPress={() => showSong(item.track)} haptic="select" scale={0.97} accessibilityLabel={`Play ${item.track.title}, what ${name} is playing`}>
              <Cover url={item.track.cover} size={SIZE} radius={radius.card} recyclingKey={item.track.id} style={on ? undefined : styles.earlier} />
              {on ? (
                <View style={styles.live}>
                  <Icon name="waveform" size={11} tint={ink.bg} />
                </View>
              ) : null}
            </Press>
            <Press onPress={() => open(item.user.name)} scale={0.98} accessibilityLabel={`${name}, profile`} style={styles.who}>
              <Avatar name={name} seed={item.user.seed} size={22} />
              <Text style={[type.label, { color: ink.text, flexShrink: 1 }]} numberOfLines={1}>
                {name}
              </Text>
            </Press>
            <Text style={[type.caption, { color: ink.text }]} numberOfLines={1}>
              {item.track.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim, marginTop: 1 }]} numberOfLines={1}>
              {on ? item.track.artist : `${item.track.artist} · ${activity(item)}`}
            </Text>
          </View>
        );
      }}
    />
  );
}

const styles = StyleSheet.create({
  row: { gap: 14, paddingHorizontal: space.l },
  earlier: { opacity: 0.55 },
  live: { position: 'absolute', right: 8, bottom: 8, width: 24, height: 24, borderRadius: 12, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  who: { flexDirection: 'row', alignItems: 'center', gap: 6, height: 38 },
});
