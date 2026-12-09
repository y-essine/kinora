import { useState } from 'react';
import { Share, StyleSheet, Text, View } from 'react-native';
import { Field } from '../../ui/Field';
import { leaveSession } from '../../api/activeSession';
import { currentUser } from '../../api/client';
import { useLiveSession, type LiveSession, type Mode, type Session, type SessionEvent } from '../../api/session';
import { Icon } from '../../Icon';
import { useSnap } from '../../state/dj';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { ink, radius, space, type } from '../../ui/tokens';

const MODE_NAME: Record<Mode, string> = { remote: 'Remote', party: 'Party', listen: 'Listen together' };
const REACTIONS = ['🔥', '🙌', '💀', '❤️'];

/** Inside a session: its code to share, who is here, and the room's feed. */
export function LiveView({ session, live }: { session: Session; live: LiveSession }) {
  const state = useLiveSession(live);
  const snap = useSnap();
  const [text, setText] = useState('');
  const me = currentUser()?.id;
  const host = session.host === me;
  if (!state) return null;

  const who = (id: string) => (id === me ? 'You' : state.names[id] ?? (id === session.host ? 'Host' : 'Guest'));
  const status =
    state.status === 'live' ? 'Live' : state.status === 'closed' ? 'Ended' : state.status === 'offline' ? 'Reconnecting…' : 'Connecting…';
  const canSuggest = session.mode === 'party' || host;
  const track = snap?.current;

  const chat = () => {
    if (text.trim() && live.send({ kind: 'chat', text: text.trim().slice(0, 500) })) setText('');
  };

  return (
    <View style={{ gap: space.m }}>
      <View style={styles.card}>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
          <Text style={[type.overline, { color: ink.dim }]}>{MODE_NAME[session.mode]}</Text>
          <View style={[styles.pill, state.status === 'live' && { backgroundColor: 'rgba(80,220,120,0.16)' }]}>
            <View style={[styles.dot, { backgroundColor: state.status === 'live' ? '#50DC78' : ink.faint }]} />
            <Text style={[type.micro, { color: ink.text }]}>{status}</Text>
          </View>
        </View>
        <Press
          onPress={() => Share.share({ message: `Join my Kinora session: ${session.code}` })}
          style={{ marginTop: space.m, flexDirection: 'row', alignItems: 'center', gap: space.m }}
        >
          <Text style={styles.code}>{session.code}</Text>
          <Icon name="square.and.arrow.up" size={20} />
        </Press>
        <Text style={[type.caption, { color: ink.dim, marginTop: space.s }]}>
          {state.online.length} here · {state.online.map(who).join(', ') || 'nobody yet'}
          {state.rtt != null ? `  ·  ${state.rtt} ms` : ''}
        </Text>
        {state.error && state.status === 'live' && (
          <Text style={[type.caption, { color: ink.danger, marginTop: space.s }]}>{state.error}</Text>
        )}
      </View>

      {state.status === 'live' && (
        <View style={{ flexDirection: 'row', gap: space.s }}>
          {REACTIONS.map((r) => (
            <Press key={r} haptic="select" onPress={() => live.send({ kind: 'reaction', emoji: r })} style={styles.reaction}>
              <Text style={{ fontSize: 22 }}>{r}</Text>
            </Press>
          ))}
          {canSuggest && track && (
            <Press
              haptic="light"
              onPress={() =>
                live.send({ kind: 'queue.add', id: track.id, title: track.title, artist: track.artist, cover: track.cover })
              }
              style={[styles.reaction, { flex: 1, flexDirection: 'row', gap: space.s, paddingHorizontal: space.m }]}
            >
              <Icon name="plus" size={16} />
              <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
                Add playing song
              </Text>
            </Press>
          )}
        </View>
      )}

      {state.status === 'live' && (
        <View style={{ flexDirection: 'row', gap: space.s }}>
          <Field
            name="chat"
            value={text}
            onChangeText={setText}
            placeholder="Say something"
            placeholderTextColor={ink.faint}
            returnKeyType="send"
            onSubmitEditing={chat}
            style={{ flex: 1, height: 44 }}
          />
          <Press onPress={chat} style={styles.send}>
            <Icon name="arrow.up" size={18} tint={ink.bg} />
          </Press>
        </View>
      )}

      <View style={{ gap: space.s }}>
        {[...state.events].reverse().slice(0, 60).map((e) => (
          <EventRow key={e.seq} e={e} who={who(e.author)} />
        ))}
      </View>

      <Press
        onPress={() => leaveSession(host && state.status !== 'closed')}
        style={[styles.leave, { marginTop: space.m }]}
      >
        <Text style={[type.label, { color: state.status === 'closed' ? ink.text : ink.danger }]}>
          {state.status === 'closed' ? 'Done' : host ? 'End session for everyone' : 'Leave session'}
        </Text>
      </Press>
    </View>
  );
}

function EventRow({ e, who }: { e: SessionEvent; who: string }) {
  const b = e.body as Record<string, any>;
  if (b.kind === 'queue.add') {
    return (
      <View style={styles.row}>
        <Cover url={b.cover} size={40} />
        <View style={{ flex: 1 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {b.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
            {who} added · {b.artist}
          </Text>
        </View>
      </View>
    );
  }
  const line =
    b.kind === 'chat' ? String(b.text) : b.kind === 'reaction' ? String(b.emoji) : b.kind === 'vote' ? 'voted' : b.kind;
  return (
    <View style={[styles.row, { paddingVertical: 2 }]}>
      <Text style={[type.label, { color: ink.dim, width: 84 }]} numberOfLines={1}>
        {who}
      </Text>
      <Text style={[b.kind === 'reaction' ? { fontSize: 20 } : type.bodyMedium, { color: ink.text, flex: 1 }]}>{line}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  card: { padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  code: { fontFamily: 'Figtree_800ExtraBold', fontSize: 40, letterSpacing: 6, color: ink.text },
  pill: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 10, height: 24, borderRadius: radius.pill, backgroundColor: ink.tile },
  dot: { width: 6, height: 6, borderRadius: 3 },
  reaction: { height: 44, minWidth: 44, borderRadius: radius.button, backgroundColor: ink.raised, alignItems: 'center', justifyContent: 'center' },
  input: { flex: 1, height: 44, borderRadius: radius.button, paddingHorizontal: space.l, backgroundColor: ink.raised, color: ink.text, fontFamily: 'Figtree_500Medium', fontSize: 15 },
  send: { width: 44, height: 44, borderRadius: 22, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  leave: { height: 44, borderRadius: radius.button, backgroundColor: ink.raised, alignItems: 'center', justifyContent: 'center' },
});
