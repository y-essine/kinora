import { useRef, useState } from 'react';
import { Share, StyleSheet, Text, View } from 'react-native';
import Animated, { FadeIn, FadeInDown, useAnimatedStyle } from 'react-native-reanimated';
import type { Mode, Session, SessionEvent } from '../../api/session';
import { Icon } from '../../Icon';
import { useSnap } from '../../state/dj';
import { Avatar, AvatarStack } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Fade } from '../../ui/Fade';
import { Field } from '../../ui/Field';
import { Press } from '../../ui/Press';
import { ease, font, ink, motion, radius, space, type } from '../../ui/tokens';
import { useAnimatedPalette } from '../../ui/usePalette';
import { useRoom, type Room } from './room';

const MODE_NAME: Record<Mode, string> = { remote: 'Remote', party: 'Party', listen: 'Listen together' };
const HERE: Record<Mode, (n: number) => string> = {
  listen: (n) => `${n} listening`,
  party: (n) => `${n} in the party`,
  remote: (n) => (n === 1 ? '1 device' : `${n} devices`),
};
const REACTIONS = ['🔥', '🙌', '💀', '❤️'];
const LIVE = '#50DC78';
/** How much of the room's history the feed shows. */
const FEED = 40;

const rise = FadeInDown.duration(motion.base).easing(ease);
const fade = FadeIn.duration(motion.base).easing(ease);

/** Inside a session: its code to share, who is here, what plays, and the room's chat. */
export function LiveView({ session, room, me, onLeave }: { session: Session; room: Room; me: string | undefined; onLeave: (closeForAll: boolean) => void }) {
  const state = useRoom(room);
  const snap = useSnap();
  const [text, setText] = useState('');
  const track = snap?.current;
  const palette = useAnimatedPalette(track?.cover);
  const tint = useAnimatedStyle(() => ({ backgroundColor: palette.background.value }));
  // Only what arrives after opening the room animates in; its history is just there.
  const seen = useRef(state.events.at(-1)?.seq ?? 0);

  const host = session.host === me;
  const live = state.status === 'live';
  const closed = state.status === 'closed';
  const who = (id: string) => (id === me ? 'You' : state.names[id] ?? (id === session.host ? 'Host' : 'Guest'));
  const nameOf = (id: string) => state.names[id] ?? (id === session.host ? 'Host' : 'Guest');
  const status = live ? 'Live' : closed ? 'Ended' : state.status === 'offline' ? 'Reconnecting…' : 'Connecting…';
  const canSuggest = session.mode === 'party' || host;
  // You first, then the host, then everyone else.
  const people = [...state.online]
    .sort((a, b) => Number(b === me) - Number(a === me) || Number(b === session.host) - Number(a === session.host))
    .map((id) => ({ id, name: nameOf(id) }));
  const events = state.events.slice(-FEED);

  const chat = () => {
    if (text.trim() && room.send({ kind: 'chat', text: text.trim().slice(0, 500) })) setText('');
  };
  const share = () => Share.share({ message: `Join my Kinora session: ${session.code}` });

  return (
    <View style={{ gap: space.xl }}>
      <Animated.View style={[styles.hero, tint]}>
        <Fade colors={HERO_SHADE} to={[0.6, 1]} />
        <View style={styles.heroTop}>
          <Text style={[type.overline, { color: 'rgba(255,255,255,0.72)' }]}>{MODE_NAME[session.mode]}</Text>
          <View style={styles.status}>
            <View style={[styles.dot, { backgroundColor: live ? LIVE : ink.dim }]} />
            <Text style={[type.micro, { color: ink.text }]}>{status}</Text>
          </View>
        </View>
        <Press onPress={share} accessibilityLabel={`Share code ${session.code}`} scale={0.98} style={{ marginTop: space.xl }}>
          <Text style={styles.code} numberOfLines={1} adjustsFontSizeToFit>
            {session.code}
          </Text>
        </Press>
        <Text style={[type.bodyMedium, styles.heroHint]}>
          {closed ? 'This session has ended.' : 'Friends join with this code, in Session.'}
        </Text>
        {!closed ? (
          <Press haptic="light" onPress={share} style={styles.invite}>
            <Icon name="square.and.arrow.up" size={16} tint={ink.bg} />
            <Text style={[type.body, { color: ink.bg }]}>Share code</Text>
          </Press>
        ) : null}
        {state.error && live ? <Text style={[type.caption, styles.heroError]}>{state.error}</Text> : null}
      </Animated.View>

      <View style={styles.people}>
        {people.length > 0 ? <AvatarStack people={people} size={40} /> : null}
        <View style={{ flex: 1 }}>
          <Text style={[type.body, { color: ink.text }]}>{people.length > 0 ? HERE[session.mode](people.length) : 'Nobody here yet'}</Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
            {people.length > 0 ? people.map((p) => who(p.id)).join(', ') : 'Share the code to bring people in'}
          </Text>
        </View>
        {state.rtt != null ? <Text style={[type.micro, { color: ink.faint }]}>{state.rtt} ms</Text> : null}
      </View>

      {track ? (
        <View style={styles.playing}>
          <Cover url={track.cover} size={48} />
          <View style={{ flex: 1 }}>
            <Text style={[type.overline, { color: ink.faint }]}>Playing here</Text>
            <Text style={[type.body, { color: ink.text, marginTop: 2 }]} numberOfLines={1}>
              {track.title}
            </Text>
            <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
              {track.artist}
            </Text>
          </View>
          {live && canSuggest ? (
            <Press
              haptic="light"
              accessibilityLabel="Add playing song"
              onPress={() => room.send({ kind: 'queue.add', id: track.id, title: track.title, artist: track.artist, cover: track.cover })}
              style={styles.add}
            >
              <Icon name="plus" size={14} />
              <Text style={[type.label, { color: ink.text }]}>Add</Text>
            </Press>
          ) : null}
        </View>
      ) : null}

      <View style={{ gap: space.m }}>
        <Text style={[type.overline, { color: ink.dim }]}>Room</Text>
        {events.length === 0 ? (
          <Text style={[type.bodyMedium, styles.quiet]}>Quiet so far. Say hi, or drop a reaction.</Text>
        ) : (
          <View>
            {events.map((e, i) => (
              <Animated.View key={e.seq} entering={e.seq > seen.current ? rise : undefined}>
                <EventRow e={e} prev={events[i - 1]} next={events[i + 1]} mine={e.author === me} name={nameOf(e.author)} who={who(e.author)} />
              </Animated.View>
            ))}
          </View>
        )}

        {live ? (
          <Animated.View entering={fade} style={{ gap: space.m, marginTop: space.xs }}>
            <View style={styles.reactions}>
              {REACTIONS.map((r) => (
                <Press key={r} haptic="select" scale={0.92} accessibilityLabel={`React ${r}`} onPress={() => room.send({ kind: 'reaction', emoji: r })} style={styles.reaction}>
                  <Text style={styles.emoji}>{r}</Text>
                </Press>
              ))}
            </View>
            <View style={styles.composer}>
              <Field
                name="chat"
                value={text}
                onChangeText={setText}
                placeholder="Say something"
                returnKeyType="send"
                submitBehavior="submit"
                onSubmitEditing={chat}
                style={styles.input}
              />
              <Press onPress={chat} haptic="light" disabled={!text.trim()} accessibilityLabel="Send" style={[styles.send, !text.trim() && styles.sendOff]}>
                <Icon name="arrow.up" size={18} tint={text.trim() ? ink.bg : ink.faint} weight="bold" />
              </Press>
            </View>
          </Animated.View>
        ) : null}
      </View>

      <Press onPress={() => onLeave(host && !closed)} style={[styles.leave, closed && styles.done]}>
        <Text style={[type.body, { color: closed ? ink.bg : ink.danger }]}>
          {closed ? 'Done' : host ? 'End session for everyone' : 'Leave session'}
        </Text>
      </Press>
    </View>
  );
}

const isChat = (e: SessionEvent | undefined, author: string) => e?.body.kind === 'chat' && e.author === author;

function EventRow({ e, prev, next, mine, name, who }: { e: SessionEvent; prev?: SessionEvent; next?: SessionEvent; mine: boolean; name: string; who: string }) {
  const b = e.body as Record<string, any>;
  if (b.kind === 'chat') {
    // Messages in a row from one person read as one group: the name once, the avatar at the end.
    const first = !isChat(prev, e.author);
    const last = !isChat(next, e.author);
    if (mine) {
      return (
        <View style={[styles.line, styles.mine, { marginTop: first ? space.m : 3 }]}>
          <View style={[styles.bubble, styles.bubbleMine, last && { borderBottomRightRadius: 6 }]}>
            <Text style={[type.bodyMedium, styles.bubbleText, { color: ink.bg }]}>{String(b.text)}</Text>
          </View>
        </View>
      );
    }
    return (
      <View style={[styles.line, { marginTop: first ? space.m : 3 }]}>
        <View style={styles.gutter}>{last ? <Avatar name={name} seed={e.author} size={28} /> : null}</View>
        <View style={styles.theirs}>
          {first ? <Text style={[type.caption, styles.author]}>{who}</Text> : null}
          <View style={[styles.bubble, styles.bubbleTheirs, last && { borderBottomLeftRadius: 6 }]}>
            <Text style={[type.bodyMedium, styles.bubbleText, { color: ink.text }]}>{String(b.text)}</Text>
          </View>
        </View>
      </View>
    );
  }
  if (b.kind === 'queue.add') {
    return (
      <View style={styles.added}>
        <Cover url={b.cover} size={44} />
        <View style={{ flex: 1 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {b.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
            {b.artist}
          </Text>
        </View>
        <View style={styles.addedBy}>
          <Avatar name={name} seed={e.author} size={20} />
          <Text style={[type.caption, { color: ink.dim }]}>{who} added</Text>
        </View>
      </View>
    );
  }
  const reaction = b.kind === 'reaction';
  return (
    <View style={styles.note}>
      <Text style={[type.caption, { color: ink.dim }]}>
        {who}
        {reaction ? '' : b.kind === 'vote' ? ' voted' : ` · ${b.kind}`}
      </Text>
      {reaction ? <Text style={styles.noteEmoji}>{String(b.emoji)}</Text> : null}
    </View>
  );
}

const HERO_SHADE = ['rgba(255,255,255,0.12)', 'rgba(11,11,13,0)', 'rgba(11,11,13,0.45)'];

const styles = StyleSheet.create({
  hero: { padding: space.xl, borderRadius: 24, overflow: 'hidden', borderWidth: StyleSheet.hairlineWidth, borderColor: 'rgba(255,255,255,0.14)' },
  heroTop: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' },
  status: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 10, height: 26, borderRadius: radius.pill, backgroundColor: 'rgba(0,0,0,0.28)' },
  dot: { width: 7, height: 7, borderRadius: 4 },
  code: { fontFamily: font.heavy, fontSize: 54, lineHeight: 60, letterSpacing: 7, color: ink.text },
  heroHint: { color: 'rgba(255,255,255,0.72)', marginTop: space.xs },
  heroError: { color: ink.danger, marginTop: space.m },
  invite: {
    marginTop: space.xl,
    height: 48,
    borderRadius: radius.pill,
    backgroundColor: ink.text,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'center',
    gap: space.s,
  },
  people: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.xs },
  playing: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: space.m,
    padding: space.m,
    borderRadius: radius.sheet,
    backgroundColor: 'rgba(255,255,255,0.06)',
  },
  add: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    height: 36,
    paddingHorizontal: 14,
    borderRadius: radius.pill,
    backgroundColor: ink.press,
  },
  quiet: { color: ink.faint, textAlign: 'center', paddingVertical: space.xxl },
  line: { flexDirection: 'row', alignItems: 'flex-end', gap: space.s },
  mine: { justifyContent: 'flex-end' },
  gutter: { width: 28 },
  theirs: { flexShrink: 1, alignItems: 'flex-start', maxWidth: '78%' },
  author: { color: ink.dim, marginLeft: space.m, marginBottom: 4 },
  bubble: { paddingHorizontal: 14, paddingVertical: 9, borderRadius: 19 },
  bubbleMine: { backgroundColor: ink.text, maxWidth: '78%' },
  bubbleTheirs: { backgroundColor: 'rgba(255,255,255,0.1)' },
  bubbleText: { lineHeight: 20 },
  added: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: space.m,
    marginTop: space.m,
    padding: space.s,
    paddingRight: space.m,
    borderRadius: radius.button,
    backgroundColor: 'rgba(255,255,255,0.06)',
  },
  addedBy: { flexDirection: 'row', alignItems: 'center', gap: 6 },
  note: {
    alignSelf: 'center',
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    marginTop: space.m,
    height: 30,
    paddingHorizontal: space.m,
    borderRadius: radius.pill,
    backgroundColor: 'rgba(255,255,255,0.06)',
  },
  noteEmoji: { fontSize: 16 },
  reactions: { flexDirection: 'row', gap: space.s },
  reaction: { flex: 1, height: 48, borderRadius: radius.pill, backgroundColor: 'rgba(255,255,255,0.07)', alignItems: 'center', justifyContent: 'center' },
  emoji: { fontSize: 22 },
  composer: { flexDirection: 'row', alignItems: 'center', gap: space.s },
  input: { flex: 1, height: 48, borderRadius: radius.pill, paddingHorizontal: space.xl, fontFamily: font.medium, fontSize: 16 },
  send: { width: 48, height: 48, borderRadius: 24, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  sendOff: { backgroundColor: 'rgba(255,255,255,0.1)' },
  leave: { height: 52, borderRadius: radius.pill, backgroundColor: 'rgba(255,107,94,0.12)', alignItems: 'center', justifyContent: 'center' },
  done: { backgroundColor: ink.text },
});
