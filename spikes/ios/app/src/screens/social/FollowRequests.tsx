import { FlatList, StyleSheet, Text, View } from 'react-native';
import { useRequests, useSocialUser } from '../../social/hooks';
import { answerFollowRequest } from '../../social/store';
import type { UserCard } from '../../social/types';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { Empty, Offline, PersonRow, RowsSkeleton, Screen, SignedOut } from './parts';

/** People who asked to follow me (my profile is private): confirm or delete, newest first. */
export function FollowRequests() {
  const user = useSocialUser();
  const { requests, failed, reload } = useRequests();
  return (
    <Screen title="Follow requests" large>
      {!user ? (
        <SignedOut />
      ) : requests === null ? (
        failed ? (
          <Offline onRetry={reload} />
        ) : (
          <RowsSkeleton rows={4} />
        )
      ) : (
        <FlatList
          data={requests}
          keyExtractor={(u) => u.id}
          showsVerticalScrollIndicator={false}
          contentContainerStyle={styles.list}
          ListEmptyComponent={<Empty icon="person.badge.plus" title="No requests" body="When someone asks to follow you, they wait here until you answer." />}
          renderItem={({ item }) => <RequestRow user={item} />}
        />
      )}
    </Screen>
  );
}

export function RequestRow({ user }: { user: UserCard }) {
  return (
    <PersonRow
      user={user}
      trailing={
        <View style={styles.answers}>
          <Press onPress={() => void answerFollowRequest(user, true)} haptic="light" accessibilityLabel={`Confirm ${user.name}`} style={[styles.answer, { backgroundColor: ink.text }]}>
            <Text style={[type.label, { color: ink.bg }]}>Confirm</Text>
          </Press>
          <Press onPress={() => void answerFollowRequest(user, false)} haptic="select" accessibilityLabel={`Delete ${user.name}’s request`} style={[styles.answer, { backgroundColor: ink.tile }]}>
            <Text style={[type.label, { color: ink.text }]}>Delete</Text>
          </Press>
        </View>
      }
    />
  );
}

const styles = StyleSheet.create({
  list: { paddingBottom: space.huge * 2, flexGrow: 1 },
  answers: { flexDirection: 'row', gap: space.s },
  answer: { height: 34, paddingHorizontal: space.l, borderRadius: radius.pill, justifyContent: 'center' },
});
