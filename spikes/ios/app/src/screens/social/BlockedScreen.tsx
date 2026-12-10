import { FlatList, StyleSheet, Text } from 'react-native';
import { useBlocks, useSocialUser } from '../../social/hooks';
import { unblock } from '../../social/store';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { Empty, PersonRow, RowsSkeleton, Screen, SignedOut } from './parts';

/** Accounts I blocked: neither of us can find, see or message the other until I unblock. */
export function BlockedScreen() {
  const user = useSocialUser();
  const blocks = useBlocks();
  return (
    <Screen title="Blocked accounts" large>
      {!user ? (
        <SignedOut />
      ) : blocks === null ? (
        <RowsSkeleton rows={3} />
      ) : (
        <FlatList
          data={blocks}
          keyExtractor={(u) => u.id}
          showsVerticalScrollIndicator={false}
          contentContainerStyle={styles.list}
          ListEmptyComponent={<Empty icon="hand.raised" title="No blocked accounts" body="Block someone from their profile. They aren’t told." />}
          ListFooterComponent={blocks.length > 0 ? <Text style={[type.caption, styles.note]}>They can’t find you, see your profile or message you. They aren’t told.</Text> : undefined}
          renderItem={({ item }) => (
            <PersonRow
              user={item}
              onPress={() => {}}
              trailing={
                <Press onPress={() => void unblock(item)} haptic="select" accessibilityLabel={`Unblock ${item.name}`} style={styles.unblock}>
                  <Text style={[type.label, { color: ink.text }]}>Unblock</Text>
                </Press>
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
  note: { color: ink.faint, paddingHorizontal: space.xl, marginTop: space.l, lineHeight: 17 },
  unblock: { height: 34, paddingHorizontal: space.l, borderRadius: radius.pill, backgroundColor: ink.tile, justifyContent: 'center' },
});
