import { Share, StyleSheet, Text, View } from 'react-native';
import type { Mode, Session } from '../../api/session';
import { Icon } from '../../Icon';
import { useSnap } from '../../state/dj';
import { shownTrack } from '../../state/handover';
import { driftText, useSync, type Sync, type SyncState } from '../../sync/playbackSync';
import { AvatarStack } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { font, ink, radius, space, type } from '../../ui/tokens';
import { Chat } from './Chat';
import { useRoom, type Room } from './room';

export const MODE_NAME: Record<Mode, string> = { remote: 'Remote', party: 'Party', listen: 'Listen together' };
const HERE: Record<Mode, (n: number) => string> = {
  listen: (n) => `${n} listening`,
  party: (n) => `${n} here`,
  remote: (n) => (n === 1 ? '1 device' : `${n} devices`),
};
const LIVE = '#50DC78';
const WAIT = '#F5B63F';
/** How much of the room's history the chat keeps. */
const FEED = 200;

/**
 * Inside a session, top to bottom: who is here and the code to bring more in (alone: the code, large), what plays and how
 * well this phone follows it, the chat. The tab's title above it is the session's mode.
 */
export function LiveView({
  session,
  room,
  sync,
  me,
  onLeave,
  startInChat,
}: {
  session: Session;
  room: Room;
  sync?: Sync | null;
  me: string | undefined;
  onLeave: (closeForAll: boolean) => void;
  startInChat?: boolean;
}) {
  const state = useRoom(room);
  const following = useSync(sync);
  const snap = useSnap();

  const host = session.host === me;
  const live = state.status === 'live';
  const closed = state.status === 'closed';
  const nameOf = (id: string) => state.names[id] ?? (id === session.host ? 'Host' : 'Guest');
  const hostName = nameOf(session.host);
  // You first, then the host, then everyone else.
  const people = [...state.online]
    .sort((a, b) => Number(b === me) - Number(a === me) || Number(b === session.host) - Number(a === session.host))
    .map((id) => ({ id, name: nameOf(id) }));
  const alone = people.length <= 1;
  const status = live ? HERE[session.mode](Math.max(1, people.length)) : closed ? 'Ended' : state.status === 'offline' ? 'Reconnecting…' : 'Connecting…';
  const share = () => Share.share({ message: `Join my Kinora session: ${session.code}` });

  // A guest who follows sees the host's song (its own engine may still be loading it); anyone else, their own.
  const own = shownTrack(snap);
  const track = following?.role === 'guest' && following.following && following.track ? following.track : own;
  const line = following ? syncLine(following, hostName, alone) : null;

  if (closed) {
    return (
      <View style={styles.ended}>
        <Text style={[type.bodyMedium, { color: ink.dim }]}>{host ? 'You ended this session.' : `${hostName} ended this session.`}</Text>
        <Press haptic="light" onPress={() => onLeave(false)} style={styles.primary}>
          <Text style={[type.body, { color: ink.bg }]}>Done</Text>
        </Press>
      </View>
    );
  }

  return (
    <View>
      {alone ? (
        <View>
          {live ? null : <Text style={[type.label, styles.offline]}>{status}</Text>}
          <Press onPress={share} accessibilityLabel={`Share code ${session.code}`} scale={0.98}>
            <Text style={styles.code} numberOfLines={1} adjustsFontSizeToFit>
              {session.code}
            </Text>
          </Press>
          <Text style={[type.bodyMedium, styles.inviteHint]}>Friends enter this code in Session to join you.</Text>
          <Press haptic="light" onPress={share} style={styles.primary}>
            <Text style={[type.body, { color: ink.bg }]}>Share code</Text>
          </Press>
        </View>
      ) : (
        <View style={styles.people}>
          <AvatarStack people={people} size={36} max={4} />
          <Text style={[type.body, { color: live ? ink.text : ink.dim, flex: 1 }]} numberOfLines={1}>
            {status}
          </Text>
          <Press onPress={share} haptic="light" accessibilityLabel={`Share code ${session.code}`} style={styles.chip}>
            <Text style={styles.chipCode}>{session.code}</Text>
            <Icon name="square.and.arrow.up" size={13} tint={ink.dim} />
          </Press>
        </View>
      )}
      {state.error && live ? <Text style={[type.caption, { color: ink.danger, marginTop: space.s }]}>{state.error}</Text> : null}

      {track || line ? (
        <View style={styles.playing}>
          {track ? <Cover url={track.cover} size={64} radius={radius.card} recyclingKey={track.id} /> : null}
          <View style={{ flex: 1, minWidth: 0 }}>
            {track ? (
              <>
                <Text style={styles.title} numberOfLines={1}>
                  {track.title}
                </Text>
                <Text style={[type.bodyMedium, { color: ink.dim }]} numberOfLines={1}>
                  {track.artist}
                </Text>
              </>
            ) : null}
            {line ? (
              <View style={[styles.sync, track ? { marginTop: 6 } : null]}>
                {line.dot ? <View style={[styles.dot, { backgroundColor: line.dot }]} /> : null}
                <Text style={[type.label, { color: line.dot === LIVE ? ink.text : ink.dim, flexShrink: 1 }]} numberOfLines={1}>
                  {line.text}
                </Text>
              </View>
            ) : null}
          </View>
          {following?.role === 'guest' && sync ? (
            <Press
              haptic="select"
              accessibilityLabel={following.following ? 'Stop following' : 'Follow'}
              onPress={() => sync.setFollowing(!following.following)}
              style={[styles.follow, following.following && styles.followOn]}
            >
              <Text style={[type.label, { color: following.following ? ink.bg : ink.text }]}>{following.following ? 'Following' : 'Follow'}</Text>
            </Press>
          ) : session.mode === 'party' && track && live ? (
            <Press
              haptic="light"
              accessibilityLabel="Add playing song"
              onPress={() => room.send({ kind: 'queue.add', id: track.id, title: track.title, artist: track.artist, cover: track.cover })}
              style={styles.follow}
            >
              <Text style={[type.label, { color: ink.text }]}>Add to queue</Text>
            </Press>
          ) : null}
        </View>
      ) : host && session.mode !== 'remote' ? (
        <Text style={[type.bodyMedium, styles.nothing]}>
          {session.mode === 'listen' ? 'Play something. Everyone here hears it with you.' : 'Play something to get the party going.'}
        </Text>
      ) : null}

      <View style={styles.chat}>
        <Chat events={state.events.slice(-FEED)} me={me} nameOf={nameOf} canWrite={live} onSend={(body) => room.send(body)} startOpen={startInChat} />
      </View>

      <Press onPress={() => onLeave(host)} accessibilityLabel={host ? 'End session' : 'Leave session'} style={styles.leave}>
        <Text style={[type.body, { color: ink.danger }]}>{host ? 'End session for everyone' : 'Leave session'}</Text>
      </Press>
    </View>
  );
}

/** The one line that says how this phone and the host's go together. */
function syncLine(s: SyncState, hostName: string, alone: boolean): { text: string; dot?: string } | null {
  if (s.role === 'host') {
    if (s.status === 'unsupported') return { text: 'Kinora’s server can’t sync playback yet' };
    return s.track ? { text: alone ? 'Friends who join hear this with you' : 'Everyone hears this with you', dot: LIVE } : null;
  }
  if (s.role !== 'guest') return null;
  const drift = s.driftMs;
  switch (s.status) {
    case 'off':
      return { text: `Not following ${hostName}` };
    case 'waiting':
      return { text: `Waiting for ${hostName}…` };
    case 'away':
      return { text: `${hostName} is away`, dot: ink.faint };
    case 'idle':
      return { text: `${hostName} isn’t playing anything` };
    case 'paused':
      return { text: `${hostName} paused`, dot: ink.faint };
    case 'loading':
      return { text: 'Catching up…', dot: WAIT };
    case 'catching':
      return { text: drift == null || Math.abs(drift) < 300 ? 'Catching up…' : `Catching up… ${driftText(drift)} ${drift < 0 ? 'behind' : 'ahead'}`, dot: WAIT };
    case 'synced':
      return { text: drift == null ? `In sync with ${hostName}` : `In sync with ${hostName} · ±${driftText(Math.max(10, Math.abs(drift)))}`, dot: LIVE };
    default:
      return null;
  }
}

const styles = StyleSheet.create({
  offline: { color: ink.dim, marginBottom: space.s },
  dot: { width: 7, height: 7, borderRadius: 4 },
  chip: { flexDirection: 'row', alignItems: 'center', gap: space.s, height: 32, paddingHorizontal: space.m, borderRadius: radius.pill, backgroundColor: ink.tile },
  chipCode: { fontFamily: font.bold, fontSize: 13, letterSpacing: 1.6, color: ink.text },

  code: { fontFamily: font.heavy, fontSize: 52, lineHeight: 58, letterSpacing: 6, color: ink.text },
  inviteHint: { color: ink.dim, marginTop: space.xs },
  primary: { height: 52, marginTop: space.xl, borderRadius: radius.pill, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },

  people: { flexDirection: 'row', alignItems: 'center', gap: space.m, marginTop: space.xs },

  playing: { flexDirection: 'row', alignItems: 'center', gap: space.m, marginTop: space.huge },
  title: { fontFamily: font.heavy, fontSize: 17, letterSpacing: -0.2, color: ink.text, marginBottom: 1 },
  sync: { flexDirection: 'row', alignItems: 'center', gap: 6 },
  follow: { height: 36, paddingHorizontal: space.l, borderRadius: radius.pill, backgroundColor: ink.press, alignItems: 'center', justifyContent: 'center' },
  followOn: { backgroundColor: ink.text },
  nothing: { color: ink.dim, marginTop: space.huge },

  chat: { marginTop: space.huge, paddingTop: space.l, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  leave: { alignSelf: 'center', height: 44, marginTop: space.huge, paddingHorizontal: space.l, justifyContent: 'center' },
  ended: { marginTop: space.s },
});
