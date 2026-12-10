import { FlatList, StyleSheet, Text } from 'react-native';
import { useFollowList, useSocialUser } from '../../social/hooks';
import { removeFollower, type ListKind } from '../../social/store';
import { shownName } from '../../social/types';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { confirmSheet, Empty, FollowButton, PersonRow, RowsSkeleton, Screen, SignedOut } from './parts';

/** Someone's followers or the people they follow. On my own followers: Remove. */
export function FollowList({ name, kind }: { name: string; kind: ListKind }) {
  const user = useSocialUser();
  const list = useFollowList(name, kind);
  const mine = user?.name?.toLowerCase() === name.toLowerCase();
  return (
    <Screen title={kind === 'followers' ? 'Followers' : 'Following'} large>
      {!user ? (
        <SignedOut />
      ) : list === undefined ? (
        <RowsSkeleton rows={6} />
      ) : list === 'private' ? (
        <Empty icon="lock.fill" title="This profile is private" body={`Follow ${name} to see who they know.`} />
      ) : (
        <FlatList
          data={list}
          keyExtractor={(u) => u.id}
          showsVerticalScrollIndicator={false}
          contentContainerStyle={styles.list}
          ListEmptyComponent={
            <Empty
              icon="person.2"
              title={kind === 'followers' ? 'No followers yet' : 'Not following anyone yet'}
              body={mine ? (kind === 'followers' ? 'People who follow you show here.' : 'People you follow show here.') : undefined}
            />
          }
          renderItem={({ item }) => (
            <PersonRow
              user={item}
              trailing={
                item.id === user.id ? null : mine && kind === 'followers' ? (
                  <Press
                    onPress={() => confirmSheet(`Remove ${shownName(item)}?`, 'They stop following you, and aren’t told.', 'Remove follower', () => void removeFollower(item))}
                    haptic="select"
                    accessibilityLabel={`Remove ${item.name}`}
                    style={styles.remove}
                  >
                    <Text style={[type.label, { color: ink.text }]}>Remove</Text>
                  </Press>
                ) : (
                  <FollowButton user={item} />
                )
              }
            />
          )}
        />
      )}
    </Screen>
  );
}

const styles = StyleSheet.create({
  list: { paddingBottom: space.huge * 2, flexGrow: 1 },
  remove: { height: 34, paddingHorizontal: space.l, borderRadius: radius.pill, backgroundColor: ink.tile, justifyContent: 'center' },
});
