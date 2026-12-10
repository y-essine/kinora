import { useRouter } from 'expo-router';
import { FlatList, RefreshControl, StyleSheet, Text, View } from 'react-native';
import { useState } from 'react';
import { Icon } from '../../Icon';
import { ago } from '../../social/format';
import { useConversations, useSocialUser, useUnread } from '../../social/hooks';
import { deleteConversation, previewOf } from '../../social/store';
import { shownName, type Conversation } from '../../social/types';
import { newMessage } from '../../state/socialActions';
import { Avatar } from '../../ui/Avatar';
import { Press } from '../../ui/Press';
import { ink, space, type } from '../../ui/tokens';
import { Badge, confirmSheet, Empty, Offline, RoundButton, RowsSkeleton, Screen, SignedOut } from './parts';

/**
 * The inbox: conversations, newest first, with a "Requests" row on top when people I don't follow have
 * written. With `requests`: those conversations (reading one doesn't tell its sender until accepted).
 */
export function MessagesScreen({ requests }: { requests?: boolean }) {
  const router = useRouter();
  const user = useSocialUser();
  const { conversations: all, failed, reload } = useConversations(requests);
  // One just opened and never written in isn't a conversation yet (the server doesn't list it either).
  const conversations = all?.filter((c) => c.last) ?? null;
  const unread = useUnread();
  const [refreshing, setRefreshing] = useState(false);
  const open = (c: Conversation) => router.push({ pathname: '/chat/[id]', params: { id: c.id } });

  const refresh = async () => {
    setRefreshing(true);
    await reload();
    setRefreshing(false);
  };

  return (
    <Screen
      title={requests ? 'Requests' : 'Messages'}
      large
      actions={user && !requests ? <RoundButton icon="square.and.pencil" label="New message" onPress={() => newMessage()} /> : undefined}
    >
      {!user ? (
        <SignedOut title="Send songs to friends" body="Pick a Kinora name to message friends and send each other songs." />
      ) : conversations === null ? (
        failed ? (
          <Offline onRetry={reload} />
        ) : (
          <RowsSkeleton rows={6} />
        )
      ) : (
        <FlatList
          data={conversations}
          keyExtractor={(c) => c.id}
          showsVerticalScrollIndicator={false}
          contentContainerStyle={styles.list}
          refreshControl={<RefreshControl refreshing={refreshing} onRefresh={refresh} tintColor={ink.dim} />}
          ListHeaderComponent={
            requests ? (
              conversations.length > 0 ? (
                <Text style={[type.caption, styles.note]}>From people you don’t follow. They only see that you’ve read a message once you accept.</Text>
              ) : undefined
            ) : unread.requests > 0 ? (
              <Press onPress={() => router.push('/messages/requests')} scale={0.985} accessibilityLabel={`Requests, ${unread.requests}`} style={styles.requests}>
                <View style={styles.requestsIcon}>
                  <Icon name="tray" size={20} />
                </View>
                <View style={styles.text}>
                  <Text style={[type.body, { color: ink.text }]}>Requests</Text>
                  <Text style={[type.caption, { color: ink.dim }]}>{unread.requests === 1 ? '1 person you don’t follow' : `${unread.requests} people you don’t follow`}</Text>
                </View>
                <Badge n={unread.requests} />
                <Icon name="chevron.right" size={13} tint={ink.faint} weight="bold" />
              </Press>
            ) : undefined
          }
          ListEmptyComponent={
            requests ? (
              <Empty icon="tray" title="No requests" body="Messages from people you don’t follow wait here." />
            ) : unread.requests > 0 ? undefined : (
              <Empty icon="paperplane" title="No messages yet" body="Send a friend a song, or just say hi." action="New message" onAction={() => newMessage()} />
            )
          }
          renderItem={({ item }) => (
            <ConversationRow
              c={item}
              me={user.id}
              onPress={() => open(item)}
              onLongPress={() =>
                confirmSheet(`Delete the conversation with ${shownName(item.with)}?`, 'It is removed for you only.', requests ? 'Delete request' : 'Delete conversation', () => void deleteConversation(item.id))
              }
            />
          )}
        />
      )}
    </Screen>
  );
}

function ConversationRow({ c, me, onPress, onLongPress }: { c: Conversation; me: string; onPress: () => void; onLongPress: () => void }) {
  const fresh = c.unread > 0;
  const name = shownName(c.with);
  return (
    <Press onPress={onPress} onLongPress={onLongPress} scale={0.985} accessibilityLabel={`${name}${fresh ? `, ${c.unread} unread` : ''}`} style={styles.row}>
      <Avatar name={name} seed={c.with.seed} size={52} />
      <View style={styles.text}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {name}
        </Text>
        <View style={styles.second}>
          {c.last?.track ? <Icon name="music.note" size={11} tint={fresh ? ink.text : ink.dim} /> : null}
          <Text style={[fresh ? type.label : type.caption, styles.preview, { color: fresh ? ink.text : ink.dim }]} numberOfLines={1}>
            {previewOf(c.last, me)}
          </Text>
          {c.last ? (
            <Text style={[type.caption, styles.when]} numberOfLines={1}>
              · {ago(c.last.at)}
            </Text>
          ) : null}
        </View>
      </View>
      <Badge n={c.unread} />
    </Press>
  );
}

const styles = StyleSheet.create({
  list: { paddingBottom: space.huge * 2, flexGrow: 1 },
  note: { color: ink.faint, paddingHorizontal: space.xl, paddingBottom: space.m, lineHeight: 17 },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 72 },
  text: { flex: 1, minWidth: 0, gap: 3 },
  second: { flexDirection: 'row', alignItems: 'center', gap: 4 },
  preview: { flexShrink: 1, fontSize: 13 },
  when: { color: ink.faint, flexShrink: 0 },
  requests: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 72 },
  requestsIcon: { width: 52, height: 52, borderRadius: 26, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
});
