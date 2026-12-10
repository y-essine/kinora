import { useRouter } from 'expo-router';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ActionSheetIOS, ActivityIndicator, FlatList, KeyboardAvoidingView, Platform, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeInDown } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Icon } from '../../Icon';
import { playItem, queueItem, trackItem } from '../../play';
import { live, stamp } from '../../social/format';
import { useConversation, useSocialUser } from '../../social/hooks';
import { acceptConversation, deleteConversation, discardMessage, loadOlder, loadThread, retryMessage, sendMessage, useSocialState } from '../../social/store';
import { shownName, type ChatMessage, type Conversation, type Track, type UserCard } from '../../social/types';
import { showSong } from '../../state/songActions';
import { pickSong } from '../../state/socialActions';
import { Avatar } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Field } from '../../ui/Field';
import { Press } from '../../ui/Press';
import { toast } from '../../ui/Toast';
import { ease, font, ink, motion, radius, space, type } from '../../ui/tokens';
import { confirmSheet, Offline, Screen, SignedOut, useOpenProfile } from './parts';

const AVATAR = 28;
/** A new time line after this long without a message; a new group of bubbles after the shorter one. */
const STAMP_GAP = 60 * 60_000;
const GROUP_GAP = 5 * 60_000;

const rise = FadeInDown.duration(motion.base).easing(ease);

type Row = {
  m: ChatMessage;
  mine: boolean;
  /** Last bubble of a run from one person (it carries the avatar and the small corner). */
  last: boolean;
  /** Space above: a new run. */
  first: boolean;
  stamp: string | null;
  note: 'seen' | 'failed' | null;
};

function rowsOf(items: ChatMessage[], me: string, seen: number | null | undefined): Row[] {
  const rows: Row[] = [];
  const sent = items.filter((m) => !m.pending && !m.failed);
  const newest = sent.at(-1);
  items.forEach((m, i) => {
    const before = items[i - 1];
    const after = items[i + 1];
    const mine = m.author === me;
    const gap = before ? m.at - before.at : Infinity;
    const stamped = gap > STAMP_GAP;
    const first = stamped || !before || before.author !== m.author || gap > GROUP_GAP;
    const last = !after || after.author !== m.author || after.at - m.at > GROUP_GAP;
    // Message ids only grow: mine is seen when the other side has read up to it or past it.
    const isSeen = mine && newest === m && seen != null && Number(seen) >= Number(m.id);
    rows.push({ m, mine, first, last, stamp: stamped ? stamp(m.at) : null, note: m.failed ? 'failed' : isSeen ? 'seen' : null });
  });
  return rows;
}

/**
 * One conversation: bubbles grouped by sender, a time line where the talk paused, "Seen" under my last
 * message, songs as cards that play. A message request shows Accept / Delete instead of the composer.
 * Dev: `send` posts that text once on arrival (to preview a pending or failed message).
 */
export function ChatScreen({ id, send }: { id: string; send?: string }) {
  const user = useSocialUser();
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const openProfile = useOpenProfile();
  const { conversation, thread, failed } = useConversation(id);
  const me = user?.id ?? '';
  const rows = useMemo(() => rowsOf(thread.items, me, conversation?.seen).reverse(), [thread.items, me, conversation?.seen]);
  // Only what arrives after the chat opened animates in.
  const opened = useRef(Date.now());
  const sentDemo = useRef(false);
  useEffect(() => {
    if (__DEV__ && send && thread.loaded && !sentDemo.current) {
      sentDemo.current = true;
      void sendMessage(id, { text: send });
    }
  }, [thread.loaded]);

  if (!user) {
    return (
      <Screen>
        <SignedOut title="Send songs to friends" body="Pick a Kinora name to message friends and send each other songs." />
      </Screen>
    );
  }

  const them = conversation?.with;
  const waiting = !!conversation?.request;
  const more = () => {
    if (!them) return;
    const remove = () =>
      confirmSheet(`Delete the conversation with ${shownName(them)}?`, 'It is removed for you only.', 'Delete conversation', async () => {
        if (await deleteConversation(id)) router.back();
      });
    if (Platform.OS !== 'ios') return openProfile(them.name);
    ActionSheetIOS.showActionSheetWithOptions(
      { options: ['View profile', 'Delete conversation', 'Cancel'], destructiveButtonIndex: 1, cancelButtonIndex: 2, userInterfaceStyle: 'dark' },
      (i) => (i === 0 ? openProfile(them.name) : i === 1 ? remove() : undefined),
    );
  };

  return (
    <Screen
      center={them ? <Who user={them} onPress={() => openProfile(them.name)} /> : null}
      actions={
        them ? (
          <Press onPress={more} accessibilityLabel="More" hitSlop={6} style={styles.more}>
            <Icon name="ellipsis" size={18} />
          </Press>
        ) : undefined
      }
    >
      <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={{ flex: 1 }}>
        {!thread.loaded ? (
          <View style={styles.wait}>{failed ? <Offline onRetry={() => loadThread(id)} /> : <ActivityIndicator color={ink.dim} />}</View>
        ) : rows.length === 0 && them ? (
          <View style={styles.wait}>
            <Avatar name={shownName(them)} seed={them.seed} size={72} />
            <Text style={[type.heading, { color: ink.text, marginTop: space.l }]}>{shownName(them)}</Text>
            <Text style={[type.bodyMedium, { color: ink.dim, marginTop: space.xs }]}>Say hi, or send a song.</Text>
          </View>
        ) : (
          <FlatList
            inverted
            data={rows}
            keyExtractor={(r) => String(r.m.id)}
            style={{ flex: 1 }}
            contentContainerStyle={styles.list}
            showsVerticalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            keyboardDismissMode="interactive"
            onEndReached={() => loadOlder(id)}
            onEndReachedThreshold={0.4}
            ListFooterComponent={thread.loading && thread.more ? <ActivityIndicator color={ink.dim} style={{ marginVertical: space.l }} /> : undefined}
            renderItem={({ item }) => <MessageRow row={item} them={them} conversation={id} fresh={item.m.at > opened.current} />}
          />
        )}
        {waiting && conversation ? (
          <RequestBar conversation={conversation} bottom={insets.bottom} onGone={() => router.back()} />
        ) : (
          <Composer conversation={id} bottom={insets.bottom} />
        )}
      </KeyboardAvoidingView>
    </Screen>
  );
}

/** The bar's middle: who this is, and what they play if it is live. */
function Who({ user, onPress }: { user: UserCard; onPress: () => void }) {
  const now = useSocialState((s) => s.friendsNow?.find((f) => f.user.id === user.id) ?? null);
  const name = shownName(user);
  return (
    <Press onPress={onPress} scale={0.98} accessibilityLabel={`${name}, profile`} style={styles.who}>
      <Avatar name={name} seed={user.seed} size={30} />
      <View style={{ flexShrink: 1 }}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {name}
        </Text>
        {now && live(now) ? (
          <Text style={[type.caption, { color: ink.dim, fontSize: 11 }]} numberOfLines={1}>
            Listening to {now.track.title}
          </Text>
        ) : null}
      </View>
    </Press>
  );
}

function MessageRow({ row, them, conversation, fresh }: { row: Row; them: UserCard | undefined; conversation: string; fresh: boolean }) {
  const { m, mine } = row;
  const tail = row.last ? (mine ? { borderBottomRightRadius: 6 } : { borderBottomLeftRadius: 6 }) : null;
  const retry = () => {
    if (Platform.OS !== 'ios') return void retryMessage(conversation, m.id);
    ActionSheetIOS.showActionSheetWithOptions(
      { title: 'This message wasn’t sent', options: ['Try again', 'Delete', 'Cancel'], destructiveButtonIndex: 1, cancelButtonIndex: 2, userInterfaceStyle: 'dark' },
      (i) => (i === 0 ? void retryMessage(conversation, m.id) : i === 1 ? discardMessage(conversation, m.id) : undefined),
    );
  };
  return (
    <Animated.View entering={fresh ? rise : undefined} style={{ marginTop: row.first ? space.m : 3 }}>
      {row.stamp ? <Text style={[type.caption, styles.stamp]}>{row.stamp}</Text> : null}
      <View style={[styles.line, mine && styles.lineMine]}>
        {mine ? null : <View style={{ width: AVATAR }}>{row.last && them ? <Avatar name={shownName(them)} seed={them.seed} size={AVATAR} /> : null}</View>}
        <Press
          disabled={!m.failed}
          onPress={retry}
          scale={1}
          accessibilityLabel={m.failed ? 'Not sent. Try again' : (m.text ?? m.track?.title ?? 'Message')}
          style={[styles.stack, mine ? styles.stackMine : styles.stackTheirs, (m.pending || m.failed) && styles.unsent]}
        >
          {m.track ? <SongCard track={m.track} mine={mine} tail={m.text ? null : tail} /> : null}
          {m.text ? (
            <View style={[styles.bubble, mine ? styles.bubbleMine : styles.bubbleTheirs, tail]}>
              <Text style={[type.bodyMedium, styles.text, { color: mine ? ink.bg : ink.text }]}>{m.text}</Text>
            </View>
          ) : null}
        </Press>
      </View>
      {row.note === 'seen' ? <Text style={[type.caption, styles.note]}>Seen</Text> : null}
      {row.note === 'failed' ? (
        <Press onPress={retry} accessibilityLabel="Try sending again" style={styles.failed}>
          <Icon name="exclamationmark.circle.fill" size={13} tint={ink.danger} />
          <Text style={[type.caption, { color: ink.danger }]}>Not sent · Tap to try again</Text>
        </Press>
      ) : null}
    </Animated.View>
  );
}

/** A song someone sent: tap it for the song sheet; play it now (mixed in if something plays) or queue it. */
function SongCard({ track, mine, tail }: { track: Track; mine: boolean; tail: object | null }) {
  const play = async () => {
    const error = await playItem(trackItem(track));
    if (error) toast(error);
  };
  const queue = () => {
    const error = queueItem(trackItem(track));
    toast(error ?? 'Added to the queue');
  };
  return (
    <View style={[styles.card, tail]}>
      <Press onPress={() => showSong(track)} scale={0.98} accessibilityLabel={`${track.title}, ${track.artist}. More`} style={styles.cardHead}>
        <Cover url={track.cover} size={52} recyclingKey={track.id} />
        <View style={{ flex: 1, minWidth: 0 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {track.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
      </Press>
      <View style={styles.cardActions}>
        <Press onPress={play} scale={0.96} accessibilityLabel={`Play ${track.title} now`} style={[styles.cardButton, styles.cardPlay]}>
          <Icon name="play.fill" size={12} tint={ink.bg} />
          <Text style={[type.label, { color: ink.bg }]}>Play now</Text>
        </Press>
        <Press onPress={queue} scale={0.96} accessibilityLabel={`Add ${track.title} to the queue`} style={[styles.cardButton, styles.cardQueue]}>
          <Icon name="text.append" size={13} />
          <Text style={[type.label, { color: ink.text }]}>{mine ? 'Queue' : 'Add to queue'}</Text>
        </Press>
      </View>
    </View>
  );
}

function Composer({ conversation, bottom }: { conversation: string; bottom: number }) {
  const [text, setText] = useState('');
  const ready = text.trim().length > 0;
  const send = () => {
    if (!ready) return;
    void sendMessage(conversation, { text: text.trim() });
    setText('');
  };
  return (
    <View style={[styles.composer, { paddingBottom: Math.max(bottom, space.m) }]}>
      <Press
        onPress={() => pickSong((track) => void sendMessage(conversation, { track }))}
        haptic="select"
        scale={0.92}
        accessibilityLabel="Send a song"
        style={styles.songButton}
      >
        <Icon name="music.note" size={18} />
      </Press>
      <Field name="message" value={text} onChangeText={setText} placeholder="Message" maxLength={2000} returnKeyType="send" submitBehavior="submit" onSubmitEditing={send} style={styles.input} />
      {ready ? (
        <Press onPress={send} haptic="light" scale={0.92} accessibilityLabel="Send" style={styles.send}>
          <Icon name="arrow.up" size={17} tint={ink.bg} weight="bold" />
        </Press>
      ) : null}
    </View>
  );
}

/** A message request: nothing is told to the sender until it is accepted. */
function RequestBar({ conversation, bottom, onGone }: { conversation: Conversation; bottom: number; onGone: () => void }) {
  const name = shownName(conversation.with);
  return (
    <View style={[styles.request, { paddingBottom: Math.max(bottom, space.l) }]}>
      <Text style={[type.body, { color: ink.text, textAlign: 'center' }]}>{name} wants to message you</Text>
      <Text style={[type.caption, styles.requestBody]}>You don’t follow each other. They won’t know you’ve seen this unless you accept.</Text>
      <View style={styles.requestActions}>
        <Press
          onPress={() => confirmSheet(`Delete ${name}’s request?`, 'They can’t message you again unless you follow each other.', 'Delete', async () => (await deleteConversation(conversation.id)) && onGone())}
          haptic="light"
          style={[styles.requestButton, { backgroundColor: ink.tile }]}
        >
          <Text style={[type.body, { color: ink.danger }]}>Delete</Text>
        </Press>
        <Press onPress={() => void acceptConversation(conversation.id)} haptic="light" style={[styles.requestButton, { backgroundColor: ink.text }]}>
          <Text style={[type.body, { color: ink.bg }]}>Accept</Text>
        </Press>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  who: { flexDirection: 'row', alignItems: 'center', gap: space.s, height: 44, maxWidth: '100%' },
  more: { width: 36, height: 36, alignItems: 'center', justifyContent: 'center' },
  wait: { flex: 1, alignItems: 'center', justifyContent: 'center', paddingBottom: space.huge },
  list: { paddingHorizontal: space.l, paddingVertical: space.m },

  stamp: { color: ink.faint, textAlign: 'center', marginTop: space.m, marginBottom: space.m },
  line: { flexDirection: 'row', alignItems: 'flex-end', gap: space.s },
  lineMine: { justifyContent: 'flex-end' },
  stack: { flexShrink: 1, maxWidth: '78%', gap: 3 },
  stackTheirs: { alignItems: 'flex-start' },
  stackMine: { alignItems: 'flex-end' },
  unsent: { opacity: 0.55 },
  bubble: { paddingHorizontal: 14, paddingVertical: 9, borderRadius: 19 },
  bubbleMine: { backgroundColor: ink.text },
  bubbleTheirs: { backgroundColor: 'rgba(255,255,255,0.1)' },
  text: { lineHeight: 20 },
  note: { color: ink.faint, textAlign: 'right', marginTop: 4, marginRight: 2 },
  failed: { flexDirection: 'row', alignItems: 'center', justifyContent: 'flex-end', gap: 4, height: 26 },

  card: { width: 248, padding: space.s, borderRadius: 19, backgroundColor: 'rgba(255,255,255,0.1)', gap: space.s },
  cardHead: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingRight: space.s },
  cardActions: { flexDirection: 'row', gap: 6 },
  cardButton: { flex: 1, height: 34, borderRadius: radius.pill, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 6 },
  cardPlay: { backgroundColor: ink.text },
  cardQueue: { backgroundColor: 'rgba(255,255,255,0.1)' },

  composer: { flexDirection: 'row', alignItems: 'center', gap: space.s, paddingHorizontal: space.l, paddingTop: space.s },
  songButton: { width: 44, height: 44, borderRadius: 22, backgroundColor: 'rgba(255,255,255,0.07)', alignItems: 'center', justifyContent: 'center' },
  input: { flex: 1, minWidth: 0, height: 44, borderRadius: radius.pill, paddingHorizontal: space.l, fontFamily: font.medium, fontSize: 16 },
  send: { width: 44, height: 44, borderRadius: 22, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },

  request: { paddingHorizontal: space.xl, paddingTop: space.l, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  requestBody: { color: ink.dim, textAlign: 'center', marginTop: space.xs, lineHeight: 17 },
  requestActions: { flexDirection: 'row', gap: space.m, marginTop: space.l },
  requestButton: { flex: 1, height: 48, borderRadius: radius.pill, alignItems: 'center', justifyContent: 'center' },
});
