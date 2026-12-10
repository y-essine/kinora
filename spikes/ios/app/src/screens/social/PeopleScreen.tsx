import { useRouter } from 'expo-router';
import { useEffect, useRef, useState } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';
import { Icon } from '../../Icon';
import { useFriendsNow, useSocialUser, useSuggested, useUnread } from '../../social/hooks';
import { clearSearch, searchUsers, useSocialState } from '../../social/store';
import { Press } from '../../ui/Press';
import { ink, space, type } from '../../ui/tokens';
import { FriendsNowRow } from './FriendsNow';
import { Badge, Empty, FollowButton, PersonRow, RowsSkeleton, Screen, SignedOut } from './parts';
import { SearchField } from './SearchField';

/**
 * Find people: search by name; before that, the follow requests waiting, what friends play now, and
 * people Kinora suggests, each with why. `q` (dev previews) starts with a search.
 */
export function PeopleScreen({ q }: { q?: string }) {
  const user = useSocialUser();
  const router = useRouter();
  const [query, setQuery] = useState(q ?? '');
  const found = useSocialState((s) => s.searches.people ?? null);
  const [searching, setSearching] = useState(false);
  const ticket = useRef(0);
  const suggested = useSuggested();
  const friends = useFriendsNow();
  const unread = useUnread();

  // Searches 300 ms after the last key.
  useEffect(() => {
    const text = query.trim();
    const mine = ++ticket.current;
    if (!user || text.length < 2) {
      clearSearch('people');
      setSearching(false);
      return;
    }
    setSearching(true);
    const timer = setTimeout(async () => {
      await searchUsers('people', text);
      if (mine === ticket.current) setSearching(false);
    }, 300);
    return () => clearTimeout(timer);
  }, [query, user?.id]);
  useEffect(() => () => clearSearch('people'), []);

  if (!user) {
    return (
      <Screen title="Find people" large>
        <SignedOut />
      </Screen>
    );
  }

  const asking = query.trim().length >= 2;
  return (
    <Screen title="Find people" large>
      <SearchField name="people" value={query} onChange={setQuery} placeholder="Search by name" />
      <ScrollView showsVerticalScrollIndicator={false} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" contentContainerStyle={styles.content}>
        {asking ? (
          found === null || (searching && found.length === 0) ? (
            <RowsSkeleton rows={4} />
          ) : found.length === 0 ? (
            <Empty icon="magnifyingglass" title="No one by that name" body="Check the spelling, or ask them for their Kinora name." />
          ) : (
            found.map((u) => <PersonRow key={u.id} user={u} trailing={<FollowButton user={u} />} />)
          )
        ) : (
          <>
            {unread.follow_requests > 0 ? (
              <Press onPress={() => router.push('/follow-requests')} scale={0.985} accessibilityLabel={`Follow requests, ${unread.follow_requests}`} style={styles.requests}>
                <View style={styles.requestsIcon}>
                  <Icon name="person.badge.plus" size={20} />
                </View>
                <View style={{ flex: 1 }}>
                  <Text style={[type.body, { color: ink.text }]}>Follow requests</Text>
                  <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>Approve or delete them</Text>
                </View>
                <Badge n={unread.follow_requests} />
                <Icon name="chevron.right" size={13} tint={ink.faint} weight="bold" />
              </Press>
            ) : null}

            {friends && friends.length > 0 ? (
              <View style={styles.section}>
                <Text style={[type.heading, styles.title]}>Friends listening</Text>
                <FriendsNowRow friends={friends} />
              </View>
            ) : null}

            <View style={styles.section}>
              <Text style={[type.heading, styles.title, { marginBottom: space.xs }]}>Suggested</Text>
              {suggested === null ? (
                <RowsSkeleton rows={4} />
              ) : suggested.length === 0 ? (
                <Text style={[type.bodyMedium, styles.quiet]}>Nobody to suggest yet. Search for a friend by their Kinora name.</Text>
              ) : (
                suggested.map((u) => <PersonRow key={u.id} user={u} sub={u.reason} trailing={<FollowButton user={u} />} />)
              )}
            </View>
          </>
        )}
      </ScrollView>
    </Screen>
  );
}

const styles = StyleSheet.create({
  content: { paddingTop: space.m, paddingBottom: space.huge * 2 },
  section: { marginTop: space.xl },
  title: { color: ink.text, paddingHorizontal: space.l, marginBottom: space.m },
  quiet: { color: ink.faint, paddingHorizontal: space.l, lineHeight: 21 },
  requests: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 68 },
  requestsIcon: { width: 48, height: 48, borderRadius: 24, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
});
