import * as Haptics from 'expo-haptics';
import { useRouter } from 'expo-router';
import type { SymbolViewProps } from 'expo-symbols';
import { useState } from 'react';
import { Share, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import { removeFromPlaylist, toggleLike, useLiked } from '../data/library';
import { Icon } from '../Icon';
import { trackItem } from '../play';
import { useSnap } from '../state/dj';
import { closePlayer } from '../state/sheet';
import { sendSong } from '../state/socialActions';
import { songAsk, type SongAsk } from '../state/songActions';
import { Cover } from '../ui/Cover';
import { Press } from '../ui/Press';
import { toast } from '../ui/Toast';
import { ink, radius, space, type } from '../ui/tokens';
import { hasSession } from '../useDj';

/**
 * What can be done with one song. Three quick actions on top (what you reach for most), a short list
 * below, and the one removal that fits where the song was (queue, playlist, likes) set apart in red.
 * Every action closes the sheet and confirms with a toast.
 */
export function SongSheet() {
  const [ask] = useState<SongAsk | null>(() => songAsk());
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const snap = useSnap();
  const liked = useLiked(ask?.track.id);
  if (!ask) return null;
  const { track, place } = ask;
  const inQueue = place.kind === 'queue';
  const playing = place.kind === 'playing';
  const session = hasSession(snap);

  const done = (message?: string) => {
    router.back();
    if (message) setTimeout(() => toast(message), 250);
  };
  const send = (cmd: Kinora.Command, message: string) => {
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    const error = Kinora.send(cmd);
    done(error ?? message);
  };

  const quick: { icon: SymbolViewProps['name']; label: string; run: () => void }[] = inQueue
    ? [
        { icon: 'play.fill', label: 'Mix in now', run: () => send({ cmd: 'playNow', item: trackItem(track) }, 'Mixing it in') },
        { icon: 'text.line.first.and.arrowtriangle.forward', label: 'Play next', run: () => send({ cmd: 'moveTo', id: track.id, index: 0 }, 'Plays next') },
        { icon: 'heart' as const, label: liked ? 'Liked' : 'Like', run: () => (toggleLike(track), done(liked ? 'Removed from Liked songs' : 'Added to Liked songs')) },
      ]
    : playing
      ? []
      : [
          {
            icon: 'play.fill',
            label: session ? 'Mix in now' : 'Play',
            run: () => send(session ? { cmd: 'playNow', item: trackItem(track) } : { cmd: 'start', seed: track.id }, session ? 'Mixing it in' : 'Playing'),
          },
          { icon: 'text.line.first.and.arrowtriangle.forward', label: 'Play next', run: () => send(session ? { cmd: 'playNext', item: trackItem(track) } : { cmd: 'start', seed: track.id }, 'Plays next') },
          { icon: 'text.append', label: 'Add to queue', run: () => send(session ? { cmd: 'enqueue', item: trackItem(track) } : { cmd: 'start', seed: track.id }, 'Added to the queue') },
        ];

  const rows: { icon: SymbolViewProps['name']; label: string; run: () => void }[] = [
    { icon: 'text.badge.plus', label: 'Add to a playlist', run: () => router.replace(`/add?id=${encodeURIComponent(track.id)}`) },
    { icon: 'paperplane', label: 'Send to a friend', run: () => sendSong(track, true) },
    {
      icon: 'dot.radiowaves.left.and.right',
      label: 'Start a mix from this song',
      run: () => send({ cmd: 'start', seed: track.id }, 'Starting a mix from it'),
    },
    {
      icon: 'person',
      label: `More by ${track.artist}`,
      run: () => {
        router.back();
        closePlayer();
        setTimeout(() => router.navigate({ pathname: '/search', params: { q: track.artist } }), 200);
      },
    },
    {
      icon: 'square.and.arrow.up',
      label: 'Share',
      run: () => {
        router.back();
        setTimeout(() => Share.share({ message: `${track.title} · ${track.artist}\nhttps://music.youtube.com/watch?v=${track.id}` }), 300);
      },
    },
  ];

  const remove =
    place.kind === 'queue'
      ? { label: 'Remove from the queue', run: () => send({ cmd: 'remove', id: track.id }, 'Removed from the queue') }
      : place.kind === 'playlist'
        ? { label: `Remove from ${place.name}`, run: () => (removeFromPlaylist(place.id, track.id), done(`Removed from ${place.name}`)) }
        : place.kind === 'liked'
          ? { label: 'Remove from Liked songs', run: () => (toggleLike(track), done('Removed from Liked songs')) }
          : null;

  return (
    <View style={[styles.root, { paddingBottom: Math.max(insets.bottom, space.l) }]}>
      <View style={styles.head}>
        <Cover url={track.cover} size={56} recyclingKey={track.id} />
        <View style={{ flex: 1, minWidth: 0 }}>
          <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
            {track.title}
          </Text>
          <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]} numberOfLines={1}>
            {track.artist}
          </Text>
        </View>
        {!inQueue ? (
          <Press
            onPress={() => {
              Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
              toggleLike(track);
            }}
            accessibilityLabel={liked ? 'Remove from Liked songs' : 'Add to Liked songs'}
            style={styles.heart}
            scale={0.88}
          >
            <Icon name={liked ? 'heart.fill' : 'heart'} size={22} tint={liked ? ink.text : ink.dim} />
          </Press>
        ) : null}
      </View>

      {quick.length ? (
        <View style={styles.quick}>
          {quick.map((q) => (
            <Press key={q.label} onPress={q.run} haptic="select" scale={0.96} style={styles.tile} accessibilityLabel={q.label}>
              <Icon name={q.icon === 'heart' && liked ? 'heart.fill' : q.icon} size={20} />
              <Text style={[type.label, { color: ink.text }]} numberOfLines={1}>
                {q.label}
              </Text>
            </Press>
          ))}
        </View>
      ) : null}

      <View style={styles.list}>
        {rows.map((r, i) => (
          <Press key={r.label} onPress={r.run} scale={0.99} style={[styles.row, i > 0 && styles.rule]} accessibilityLabel={r.label}>
            <Icon name={r.icon} size={18} tint={ink.dim} />
            <Text style={[type.body, { color: ink.text, flex: 1 }]} numberOfLines={1}>
              {r.label}
            </Text>
          </Press>
        ))}
      </View>

      {remove ? (
        <Press onPress={remove.run} scale={0.99} style={styles.remove} accessibilityLabel={remove.label}>
          <Icon name="minus.circle" size={18} tint={ink.danger} />
          <Text style={[type.body, { color: ink.danger }]}>{remove.label}</Text>
        </Press>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  root: { paddingHorizontal: space.l, paddingTop: space.xl, gap: space.l, backgroundColor: ink.raised },
  head: { flexDirection: 'row', alignItems: 'center', gap: space.m },
  heart: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  quick: { flexDirection: 'row', gap: space.s },
  tile: {
    flex: 1,
    height: 72,
    borderRadius: radius.button,
    backgroundColor: 'rgba(255,255,255,0.07)',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 6,
  },
  list: { borderRadius: radius.button, backgroundColor: 'rgba(255,255,255,0.05)', overflow: 'hidden' },
  row: { flexDirection: 'row', alignItems: 'center', gap: space.m, height: 50, paddingHorizontal: space.l },
  rule: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: 'rgba(255,255,255,0.08)' },
  remove: { flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: space.s, height: 48 },
});
