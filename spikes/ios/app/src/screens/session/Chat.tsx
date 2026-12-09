import { useEffect, useMemo, useRef, useState, type ComponentRef } from 'react';
import { KeyboardAvoidingView, Modal, Platform, ScrollView, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeInDown } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { SessionEvent } from '../../api/session';
import { Icon } from '../../Icon';
import { Avatar } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Field } from '../../ui/Field';
import { Press } from '../../ui/Press';
import { ease, font, ink, motion, radius, space, type } from '../../ui/tokens';

const REACTIONS = ['🔥', '🙌', '💀', '❤️'];
/** What the room shows before "Show all". */
const PREVIEW = 3;
const AVATAR = 28;

const rise = FadeInDown.duration(motion.base).easing(ease);

/** One thing someone put in the room. Reactions in a row from one person are one item. */
type Item = { key: number; author: string } & (
  | { kind: 'text'; text: string }
  | { kind: 'reactions'; emoji: string[] }
  | { kind: 'song'; title: string; artist: string; cover: string | null }
);
type Group = { key: number; author: string; items: Item[] };

function itemsOf(events: SessionEvent[]): Item[] {
  const items: Item[] = [];
  for (const e of events) {
    const b = e.body as Record<string, unknown>;
    const last = items.at(-1);
    if (b.kind === 'chat') items.push({ key: e.seq, author: e.author, kind: 'text', text: String(b.text ?? '') });
    else if (b.kind === 'reaction') {
      if (last?.kind === 'reactions' && last.author === e.author && last.emoji.length < 8) last.emoji.push(String(b.emoji ?? ''));
      else items.push({ key: e.seq, author: e.author, kind: 'reactions', emoji: [String(b.emoji ?? '')] });
    } else if (b.kind === 'queue.add')
      items.push({ key: e.seq, author: e.author, kind: 'song', title: String(b.title ?? 'A song'), artist: String(b.artist ?? ''), cover: (b.cover as string | null) ?? null });
    // Anything else in the log (votes, the host's controls) is not conversation.
  }
  return items;
}

/** Consecutive items from one person: one name, one avatar, their bubbles stacked. */
function groupsOf(items: Item[]): Group[] {
  const groups: Group[] = [];
  for (const item of items) {
    const last = groups.at(-1);
    if (last && last.author === item.author) last.items.push(item);
    else groups.push({ key: item.key, author: item.author, items: [item] });
  }
  return groups;
}

type People = { me: string | undefined; nameOf: (id: string) => string };

/**
 * The room's chat, collapsed: the last few messages grouped by sender, the composer right under
 * them, and "Show all" for the whole conversation in a sheet.
 */
export function Chat({
  events,
  me,
  nameOf,
  canWrite,
  onSend,
  startOpen = false,
}: People & { events: SessionEvent[]; canWrite: boolean; onSend: (body: SessionEvent['body']) => boolean; startOpen?: boolean }) {
  const [open, setOpen] = useState(startOpen);
  const items = useMemo(() => itemsOf(events), [events]);
  const preview = useMemo(() => groupsOf(items.slice(-PREVIEW)), [items]);
  // Only what arrives after opening the room animates in; its history is just there.
  const seen = useRef(items.at(-1)?.key ?? 0);

  return (
    <View>
      <View style={styles.head}>
        <Text style={[type.heading, { color: ink.text, flex: 1 }]}>Chat</Text>
        {items.length > PREVIEW ? (
          <Press onPress={() => setOpen(true)} accessibilityLabel={`Show all ${items.length}`} style={styles.all}>
            <Text style={[type.label, { color: ink.dim }]}>Show all {items.length}</Text>
          </Press>
        ) : null}
      </View>

      {items.length === 0 ? (
        <Text style={[type.bodyMedium, styles.quiet]}>Nothing yet. Say hi.</Text>
      ) : (
        <Groups groups={preview} me={me} nameOf={nameOf} after={seen.current} />
      )}
      {canWrite ? <Composer name="chat" onSend={onSend} style={{ marginTop: space.l }} /> : null}

      <Modal visible={open} animationType="slide" presentationStyle="pageSheet" onRequestClose={() => setOpen(false)}>
        <ChatSheet items={items} me={me} nameOf={nameOf} canWrite={canWrite} onSend={onSend} onClose={() => setOpen(false)} />
      </Modal>
    </View>
  );
}

function ChatSheet({ items, me, nameOf, canWrite, onSend, onClose }: People & { items: Item[]; canWrite: boolean; onSend: (body: SessionEvent['body']) => boolean; onClose: () => void }) {
  const insets = useSafeAreaInsets();
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  const groups = useMemo(() => groupsOf(items), [items]);
  const seen = useRef(items.at(-1)?.key ?? 0);
  // Opens at the newest message and stays there as more arrive.
  const first = useRef(true);
  const toEnd = () => {
    scroll.current?.scrollToEnd({ animated: !first.current });
    first.current = false;
  };
  useEffect(() => {
    const t = setTimeout(toEnd, 60);
    return () => clearTimeout(t);
  }, [items.length]);

  return (
    <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={styles.sheet}>
      <View style={styles.sheetHead}>
        <Text style={[type.heading, { color: ink.text, flex: 1 }]}>Chat</Text>
        <Press onPress={onClose} accessibilityLabel="Close chat" style={styles.all}>
          <Text style={[type.body, { color: ink.text }]}>Done</Text>
        </Press>
      </View>
      <ScrollView
        ref={scroll}
        style={{ flex: 1 }}
        contentContainerStyle={styles.sheetList}
        keyboardShouldPersistTaps="handled"
        keyboardDismissMode="interactive"
        showsVerticalScrollIndicator={false}
      >
        <Groups groups={groups} me={me} nameOf={nameOf} after={seen.current} />
      </ScrollView>
      {canWrite ? <Composer name="chat-sheet" onSend={onSend} style={[styles.sheetComposer, { paddingBottom: Math.max(insets.bottom, space.m) }]} /> : null}
    </KeyboardAvoidingView>
  );
}

function Groups({ groups, me, nameOf, after }: People & { groups: Group[]; after: number }) {
  return (
    <View style={{ gap: space.m }}>
      {groups.map((g) => {
        const mine = g.author === me;
        const name = nameOf(g.author);
        return (
          <View key={g.key} style={[styles.group, mine && styles.groupMine]}>
            {mine ? null : <Avatar name={name} seed={g.author} size={AVATAR} />}
            <View style={[styles.stack, mine ? styles.stackMine : styles.stackTheirs]}>
              {mine ? null : <Text style={[type.caption, styles.name]}>{name}</Text>}
              {g.items.map((item, i) => (
                <Animated.View key={item.key} entering={item.key > after ? rise : undefined} style={{ maxWidth: '100%' }}>
                  <Bubble item={item} mine={mine} last={i === g.items.length - 1} />
                </Animated.View>
              ))}
            </View>
          </View>
        );
      })}
    </View>
  );
}

function Bubble({ item, mine, last }: { item: Item; mine: boolean; last: boolean }) {
  if (item.kind === 'reactions') return <Text style={styles.emoji}>{item.emoji.join(' ')}</Text>;
  // The group's last bubble has the small corner next to its sender, as in Messages.
  const tail = last ? (mine ? { borderBottomRightRadius: 6 } : { borderBottomLeftRadius: 6 }) : null;
  if (item.kind === 'song') {
    return (
      <View style={[styles.bubble, styles.song, tail]}>
        <Cover url={item.cover} size={40} />
        <View style={{ flexShrink: 1 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {item.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 1 }]} numberOfLines={1}>
            {item.artist ? `${item.artist} · added to the queue` : 'Added to the queue'}
          </Text>
        </View>
      </View>
    );
  }
  return (
    <View style={[styles.bubble, mine ? styles.bubbleMine : styles.bubbleTheirs, tail]}>
      <Text style={[type.bodyMedium, styles.text, { color: mine ? ink.bg : ink.text }]}>{item.text}</Text>
    </View>
  );
}

/** Quick reactions and the message field. */
function Composer({ name, onSend, style }: { name: string; onSend: (body: SessionEvent['body']) => boolean; style?: React.ComponentProps<typeof View>['style'] }) {
  const [text, setText] = useState('');
  const ready = text.trim().length > 0;
  const send = () => {
    if (ready && onSend({ kind: 'chat', text: text.trim().slice(0, 500) })) setText('');
  };
  return (
    <View style={style}>
      <View style={styles.composer}>
        <Field
          name={name}
          value={text}
          onChangeText={setText}
          placeholder="Message"
          returnKeyType="send"
          submitBehavior="submit"
          onSubmitEditing={send}
          style={styles.input}
        />
        {ready ? (
          <Press onPress={send} haptic="light" accessibilityLabel="Send" style={styles.send}>
            <Icon name="arrow.up" size={17} tint={ink.bg} weight="bold" />
          </Press>
        ) : (
          <View style={styles.reactions}>
            {REACTIONS.map((r) => (
              <Press key={r} haptic="select" scale={0.88} accessibilityLabel={`React ${r}`} onPress={() => onSend({ kind: 'reaction', emoji: r })} style={styles.reaction}>
                <Text style={styles.reactionGlyph}>{r}</Text>
              </Press>
            ))}
          </View>
        )}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  head: { flexDirection: 'row', alignItems: 'center', height: 44 },
  all: { height: 44, paddingLeft: space.l, justifyContent: 'center' },
  quiet: { color: ink.faint, paddingVertical: space.s },

  group: { flexDirection: 'row', alignItems: 'flex-end', gap: space.s },
  groupMine: { justifyContent: 'flex-end' },
  stack: { flexShrink: 1, maxWidth: '80%', gap: 3 },
  stackTheirs: { alignItems: 'flex-start' },
  stackMine: { alignItems: 'flex-end' },
  name: { color: ink.dim, marginLeft: space.m, marginBottom: 1 },
  bubble: { paddingHorizontal: 14, paddingVertical: 9, borderRadius: 19 },
  bubbleMine: { backgroundColor: ink.text },
  bubbleTheirs: { backgroundColor: 'rgba(255,255,255,0.1)' },
  text: { lineHeight: 20 },
  emoji: { fontSize: 30, lineHeight: 38, marginHorizontal: space.xs },
  song: { flexDirection: 'row', alignItems: 'center', gap: space.m, padding: space.s, paddingRight: space.l, backgroundColor: 'rgba(255,255,255,0.1)' },

  composer: { flexDirection: 'row', alignItems: 'center', gap: space.s },
  input: { flex: 1, minWidth: 0, height: 44, borderRadius: radius.pill, paddingHorizontal: space.l, fontFamily: font.medium, fontSize: 16 },
  send: { width: 44, height: 44, borderRadius: 22, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  reactions: { flexDirection: 'row' },
  reaction: { width: 40, height: 44, alignItems: 'center', justifyContent: 'center' },
  reactionGlyph: { fontSize: 22 },

  sheet: { flex: 1, backgroundColor: ink.raised },
  sheetHead: { flexDirection: 'row', alignItems: 'center', height: 56, paddingHorizontal: space.l, marginTop: space.s },
  sheetList: { paddingHorizontal: space.l, paddingTop: space.s, paddingBottom: space.xl },
  sheetComposer: { paddingHorizontal: space.l, paddingTop: space.s },
});
