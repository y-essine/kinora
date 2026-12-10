import { useRouter } from 'expo-router';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { TrackView } from '../../../modules/kinora';
import { Icon } from '../../Icon';
import { useConversations, useFollowList, useSocialUser } from '../../social/hooks';
import { clearSearch, openConversation, searchUsers, sendTrackTo, useSocialState } from '../../social/store';
import type { UserCard } from '../../social/types';
import { sendAsk } from '../../state/socialActions';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';
import { Empty, PersonRow, RowsSkeleton, SheetHead, SignedOut } from './parts';
import { SearchField } from './SearchField';

type Sent = 'sending' | 'sent' | 'failed';

/**
 * A sheet to pick a friend: the people I talk to first, then the ones I follow, or anyone by name.
 * With a song (the song sheet's "Send to a friend"): each gets it with one tap, and the sheet stays
 * open for the next. Without: the friend tapped opens their conversation.
 */
export function SendToFriend({ demoTrack }: { demoTrack?: TrackView }) {
  const [track] = useState<TrackView | null>(() => demoTrack ?? sendAsk());
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const user = useSocialUser();
  const { conversations } = useConversations();
  const following = useFollowList(user?.name ?? '', 'following');
  const found = useSocialState((s) => s.searches.send ?? null);
  const [query, setQuery] = useState('');
  const [sent, setSent] = useState<Record<string, Sent>>({});
  const [opening, setOpening] = useState<string | null>(null);
  const ticket = useRef(0);

  useEffect(() => {
    const text = query.trim();
    const mine = ++ticket.current;
    if (!user || text.length < 2) return clearSearch('send');
    const timer = setTimeout(() => mine === ticket.current && void searchUsers('send', text), 300);
    return () => clearTimeout(timer);
  }, [query, user?.id]);
  useEffect(() => () => clearSearch('send'), []);

  // Recent conversations first, then everyone else I follow.
  const friends = useMemo(() => {
    const seen = new Set<string>();
    const all = [...(conversations ?? []).map((c) => c.with), ...(Array.isArray(following) ? following : [])];
    return all.filter((u) => !seen.has(u.id) && !!seen.add(u.id));
  }, [conversations, following]);
  const loading = conversations === null && following === undefined;
  const asking = query.trim().length >= 2;
  const people = asking ? found : friends;

  const send = async (u: UserCard) => {
    if (!track || sent[u.id] === 'sending' || sent[u.id] === 'sent') return;
    setSent((s) => ({ ...s, [u.id]: 'sending' }));
    const ok = await sendTrackTo(u.name, track);
    setSent((s) => ({ ...s, [u.id]: ok ? 'sent' : 'failed' }));
  };
  const open = async (u: UserCard) => {
    if (opening) return;
    setOpening(u.id);
    const c = await openConversation(u.name);
    setOpening(null);
    if (c) router.replace({ pathname: '/chat/[id]', params: { id: c.id } });
  };

  return (
    <View style={styles.root}>
      <SheetHead title={track ? 'Send to' : 'New message'} onDone={() => router.back()} />
      {!user ? (
        <SignedOut title="Send songs to friends" />
      ) : (
        <>
          {track ? (
            <View style={styles.song}>
              <Cover url={track.cover} size={44} recyclingKey={track.id} />
              <View style={{ flex: 1, minWidth: 0 }}>
                <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
                  {track.title}
                </Text>
                <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
                  {track.artist}
                </Text>
              </View>
            </View>
          ) : null}
          <SearchField name="send-search" value={query} onChange={setQuery} placeholder="Search people" />
          <ScrollView keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" showsVerticalScrollIndicator={false} contentContainerStyle={{ paddingTop: space.m, paddingBottom: insets.bottom + space.xl }}>
            {people === null || (!asking && loading) ? (
              <RowsSkeleton rows={4} />
            ) : people.length === 0 ? (
              asking ? (
                <Empty icon="magnifyingglass" title="No one by that name" style={styles.empty} />
              ) : (
                <Empty icon="person.2" title="No friends here yet" body="Search for someone by their Kinora name." style={styles.empty} />
              )
            ) : (
              people.map((u) => (
                <PersonRow
                  key={u.id}
                  user={u}
                  onPress={() => (track ? send(u) : open(u))}
                  trailing={track ? <SendPill state={sent[u.id]} /> : opening === u.id ? <ActivityIndicator size="small" color={ink.dim} /> : null}
                />
              ))
            )}
          </ScrollView>
        </>
      )}
    </View>
  );
}

function SendPill({ state }: { state: Sent | undefined }) {
  if (state === 'sending') return <ActivityIndicator size="small" color={ink.dim} style={styles.pill} />;
  if (state === 'sent')
    return (
      <View style={[styles.pill, styles.pillSent]}>
        <Icon name="checkmark" size={11} tint={ink.dim} weight="bold" />
        <Text style={[type.label, { color: ink.dim }]}>Sent</Text>
      </View>
    );
  return (
    <View style={[styles.pill, styles.pillSend]}>
      <Text style={[type.label, { color: ink.bg }]}>{state === 'failed' ? 'Retry' : 'Send'}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.raised },
  song: { flexDirection: 'row', alignItems: 'center', gap: space.m, marginHorizontal: space.l, marginBottom: space.l, padding: space.s, paddingRight: space.l, borderRadius: radius.button, backgroundColor: 'rgba(255,255,255,0.06)' },
  empty: { marginTop: space.huge },
  pill: { height: 34, minWidth: 76, paddingHorizontal: space.l, borderRadius: radius.pill, flexDirection: 'row', gap: 5, alignItems: 'center', justifyContent: 'center' },
  pillSend: { backgroundColor: ink.text },
  pillSent: { backgroundColor: ink.tile },
});
