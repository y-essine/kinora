import { useRouter } from 'expo-router';
import { useState } from 'react';
import { ActionSheetIOS, ActivityIndicator, Alert, FlatList, Platform, RefreshControl, ScrollView, StyleSheet, Text, View } from 'react-native';
import { Icon } from '../../Icon';
import { playItem, trackItem } from '../../play';
import { activity, count, live } from '../../social/format';
import { useMe, useProfile, useSocialUser } from '../../social/hooks';
import { block, openConversation, removeFollower, report } from '../../social/store';
import { shownName, type Now, type Profile, type ProfilePlaylist, type Track } from '../../social/types';
import { showSong } from '../../state/songActions';
import { Avatar } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { Skeleton } from '../../ui/Skeleton';
import { toast } from '../../ui/Toast';
import { ink, radius, space, type } from '../../ui/tokens';
import { playSame } from './FriendsNow';
import { Empty, FollowButton, Offline, Screen, SignedOut } from './parts';

/**
 * Someone's profile (or, with my own name, mine): who they are, follow and message, what they play now
 * and their likes and playlists when the profile is visible to me; a lock otherwise.
 */
export function ProfileScreen({ name }: { name: string }) {
  const user = useSocialUser();
  const router = useRouter();
  const mine = !!user?.name && user.name.toLowerCase() === name.toLowerCase();
  const me = useMe();
  const { profile: fetched, failed, reload } = useProfile(name);
  // My own card stays in step with what I change (edits, accepted requests).
  const profile = fetched && mine && me ? { ...fetched, ...me } : fetched;
  const [refreshing, setRefreshing] = useState(false);
  const [messaging, setMessaging] = useState(false);

  if (!user) {
    return (
      <Screen>
        <SignedOut />
      </Screen>
    );
  }

  const message = async () => {
    if (!profile || messaging) return;
    setMessaging(true);
    const c = await openConversation(profile.name);
    setMessaging(false);
    if (c) router.push({ pathname: '/chat/[id]', params: { id: c.id } });
  };

  const more = () => {
    if (!profile || Platform.OS !== 'ios') return;
    const who = shownName(profile);
    const options = [...(profile.rel.follows_me ? ['Remove follower'] : []), 'Block', 'Report', 'Cancel'];
    ActionSheetIOS.showActionSheetWithOptions({ options, destructiveButtonIndex: options.indexOf('Block'), cancelButtonIndex: options.length - 1, userInterfaceStyle: 'dark' }, (i) => {
      const picked = options[i];
      if (picked === 'Remove follower')
        Alert.alert(`Remove ${who}?`, 'They stop following you, and aren’t told.', [
          { text: 'Cancel', style: 'cancel' },
          { text: 'Remove', style: 'destructive', onPress: () => void removeFollower(profile) },
        ]);
      if (picked === 'Block')
        Alert.alert(`Block ${who}?`, 'You stop following each other, and neither of you can find, see or message the other. They aren’t told.', [
          { text: 'Cancel', style: 'cancel' },
          {
            text: 'Block',
            style: 'destructive',
            onPress: async () => {
              if (!(await block(profile))) return;
              router.back();
              setTimeout(() => toast(`${who} is blocked`), 300);
            },
          },
        ]);
      if (picked === 'Report')
        Alert.prompt(`Report ${who}`, 'What is wrong? Only Kinora sees this.', [
          { text: 'Cancel', style: 'cancel' },
          {
            text: 'Send',
            onPress: async (reason?: string) => {
              if (await report(profile, reason?.trim() || 'No reason given')) toast('Thanks. We’ll take a look.');
            },
          },
        ]);
    });
  };

  const refresh = async () => {
    setRefreshing(true);
    await reload();
    setRefreshing(false);
  };

  return (
    <Screen
      actions={
        mine ? (
          <Press onPress={() => router.push('/settings')} accessibilityLabel="Settings" hitSlop={6} style={styles.more}>
            <Icon name="gearshape" size={19} />
          </Press>
        ) : profile ? (
          <Press onPress={more} accessibilityLabel="More" hitSlop={6} style={styles.more}>
            <Icon name="ellipsis" size={18} />
          </Press>
        ) : undefined
      }
    >
      {profile === null ? (
        <Empty icon="person.slash" title="This account isn’t available" body="It may have been removed, or the name is different." />
      ) : profile === undefined ? (
        failed ? (
          <Offline onRetry={reload} />
        ) : (
          <Loading />
        )
      ) : (
        <ScrollView showsVerticalScrollIndicator={false} contentContainerStyle={styles.content} refreshControl={<RefreshControl refreshing={refreshing} onRefresh={refresh} tintColor={ink.dim} />}>
          <View style={styles.head}>
            <Avatar name={shownName(profile)} seed={profile.seed} size={96} />
            <Text style={[type.display, styles.name]} numberOfLines={1}>
              {shownName(profile)}
            </Text>
            <View style={styles.handle}>
              <Text style={[type.bodyMedium, { color: ink.dim }]}>{profile.name}</Text>
              {profile.public ? null : <Icon name="lock.fill" size={11} tint={ink.dim} />}
              {!mine && profile.rel.follows_me ? (
                <View style={styles.chip}>
                  <Text style={[type.micro, { color: ink.dim }]}>Follows you</Text>
                </View>
              ) : null}
            </View>
            {profile.bio ? (
              <Text style={[type.bodyMedium, styles.bio]} numberOfLines={4}>
                {profile.bio}
              </Text>
            ) : null}

            <View style={styles.counts}>
              <Count n={profile.followers} label={profile.followers === 1 ? 'follower' : 'followers'} onPress={() => router.push({ pathname: '/follows', params: { name: profile.name, kind: 'followers' } })} />
              <View style={styles.countRule} />
              <Count n={profile.following} label="following" onPress={() => router.push({ pathname: '/follows', params: { name: profile.name, kind: 'following' } })} />
            </View>

            <View style={styles.actions}>
              {mine ? (
                <Press onPress={() => router.push('/profile-edit')} haptic="light" style={[styles.button, styles.buttonQuiet]}>
                  <Text style={[type.label, { color: ink.text }]}>Edit profile</Text>
                </Press>
              ) : (
                <>
                  <FollowButton user={profile} wide />
                  <Press onPress={message} haptic="light" accessibilityLabel={`Message ${profile.name}`} style={[styles.button, styles.buttonQuiet]}>
                    {messaging ? <ActivityIndicator size="small" color={ink.dim} /> : <Text style={[type.label, { color: ink.text }]}>Message</Text>}
                  </Press>
                </>
              )}
            </View>
          </View>

          {profile.visible ? <Music profile={profile} mine={mine} /> : <Locked profile={profile} />}
        </ScrollView>
      )}
    </Screen>
  );
}

function Count({ n, label, onPress }: { n: number; label: string; onPress: () => void }) {
  return (
    <Press onPress={onPress} scale={0.97} accessibilityLabel={`${n} ${label}`} style={styles.count}>
      <Text style={[type.heading, { color: ink.text }]}>{count(n)}</Text>
      <Text style={[type.caption, { color: ink.dim }]}>{label}</Text>
    </Press>
  );
}

function Locked({ profile }: { profile: Profile }) {
  const asked = profile.rel.following === 'requested';
  return (
    <View style={styles.locked}>
      <View style={styles.lock}>
        <Icon name="lock.fill" size={20} tint={ink.dim} />
      </View>
      <Text style={[type.body, { color: ink.text, marginTop: space.l }]}>This profile is private</Text>
      <Text style={[type.bodyMedium, styles.lockedBody]}>
        {asked ? `Your request is with ${shownName(profile)}. You’ll see their music once they accept.` : 'Follow to see their music.'}
      </Text>
    </View>
  );
}

function Music({ profile, mine }: { profile: Profile; mine: boolean }) {
  const likes = profile.likes ?? [];
  const playlists = profile.playlists ?? [];
  const play = async (t: Track) => {
    const error = await playItem(trackItem(t));
    if (error) toast(error);
  };
  return (
    <View>
      {profile.now ? <NowCard now={profile.now} /> : null}

      {likes.length > 0 ? (
        <View style={styles.section}>
          <Text style={[type.heading, styles.sectionTitle]}>Liked songs</Text>
          <FlatList
            horizontal
            data={likes}
            keyExtractor={(t) => t.id}
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={styles.shelf}
            renderItem={({ item }) => (
              <Press onPress={() => play(item)} onLongPress={() => showSong(item)} haptic="select" scale={0.98} accessibilityLabel={`${item.title}, ${item.artist}`} style={{ width: 120 }}>
                <Cover url={item.cover} size={120} radius={radius.card} recyclingKey={item.id} />
                <Text style={[type.label, { color: ink.text, marginTop: space.s }]} numberOfLines={1}>
                  {item.title}
                </Text>
                <Text style={[type.caption, { color: ink.dim, marginTop: 1 }]} numberOfLines={1}>
                  {item.artist}
                </Text>
              </Press>
            )}
          />
        </View>
      ) : null}

      {playlists.length > 0 ? (
        <View style={styles.section}>
          <Text style={[type.heading, styles.sectionTitle]}>Playlists</Text>
          {playlists.map((p) => (
            <PlaylistRow key={p.id} playlist={p} owner={profile.name} />
          ))}
        </View>
      ) : null}

      {likes.length + playlists.length === 0 && !profile.now ? (
        <Text style={[type.bodyMedium, styles.nothing]}>{mine ? 'Songs you like and playlists you make show here.' : 'No likes or playlists yet.'}</Text>
      ) : null}
    </View>
  );
}

/** What they play: tap to play the same song here. */
function NowCard({ now }: { now: Now }) {
  const on = live(now);
  return (
    <Press onPress={() => playSame(now)} onLongPress={() => showSong(now.track)} haptic="select" scale={0.985} accessibilityLabel={`Play ${now.track.title}`} style={styles.now}>
      <Cover url={now.track.cover} size={56} recyclingKey={now.track.id} />
      <View style={{ flex: 1, minWidth: 0 }}>
        <View style={styles.nowLabel}>
          {on ? <Icon name="waveform" size={11} tint={ink.dim} /> : null}
          <Text style={[type.overline, { color: ink.dim }]}>{on ? 'Listening now' : `Last played · ${activity(now)}`}</Text>
        </View>
        <Text style={[type.body, { color: ink.text, marginTop: 3 }]} numberOfLines={1}>
          {now.track.title}
        </Text>
        <Text style={[type.caption, { color: ink.dim, marginTop: 1 }]} numberOfLines={1}>
          {now.track.artist}
        </Text>
      </View>
      <View style={styles.nowPlay}>
        <Icon name="play.fill" size={14} tint={ink.bg} />
      </View>
    </Press>
  );
}

function PlaylistRow({ playlist, owner }: { playlist: ProfilePlaylist; owner: string }) {
  const router = useRouter();
  return (
    <Press
      onPress={() => router.push({ pathname: '/user-playlist', params: { name: owner, id: playlist.id, title: playlist.name } })}
      scale={0.985}
      accessibilityLabel={`${playlist.name}, ${playlist.count} songs`}
      style={styles.playlist}
    >
      <Cover url={playlist.cover} size={52} />
      <View style={{ flex: 1, minWidth: 0 }}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {playlist.name}
        </Text>
        <Text style={[type.caption, { color: ink.dim, marginTop: 2 }]}>
          {playlist.count} {playlist.count === 1 ? 'song' : 'songs'}
        </Text>
      </View>
      <Icon name="chevron.right" size={13} tint={ink.faint} weight="bold" />
    </Press>
  );
}

function Loading() {
  return (
    <View style={[styles.head, { paddingTop: space.l }]}>
      <Skeleton width={96} height={96} radius={48} />
      <Skeleton width={180} height={26} style={{ marginTop: space.l }} />
      <Skeleton width={90} height={14} style={{ marginTop: space.s }} />
      <Skeleton width={220} height={44} radius={radius.pill} style={{ marginTop: space.xxl }} />
    </View>
  );
}

const styles = StyleSheet.create({
  more: { width: 36, height: 36, alignItems: 'center', justifyContent: 'center' },
  content: { paddingBottom: space.huge * 2 },
  head: { alignItems: 'center', paddingHorizontal: space.xl, paddingTop: space.s },
  name: { color: ink.text, marginTop: space.l, maxWidth: '100%' },
  handle: { flexDirection: 'row', alignItems: 'center', gap: 6, marginTop: 2 },
  chip: { height: 20, paddingHorizontal: space.s, borderRadius: radius.pill, backgroundColor: ink.tile, justifyContent: 'center', marginLeft: 2 },
  bio: { color: ink.text, textAlign: 'center', marginTop: space.m, lineHeight: 21, maxWidth: 320 },
  counts: { flexDirection: 'row', alignItems: 'center', marginTop: space.l },
  count: { alignItems: 'center', paddingHorizontal: space.xxl, paddingVertical: space.xs, gap: 1 },
  countRule: { width: StyleSheet.hairlineWidth, height: 24, backgroundColor: ink.line },
  actions: { flexDirection: 'row', alignSelf: 'stretch', gap: space.s, marginTop: space.l },
  button: { flex: 1, height: 44, borderRadius: radius.pill, alignItems: 'center', justifyContent: 'center' },
  buttonQuiet: { backgroundColor: ink.tile },

  locked: { alignItems: 'center', marginTop: space.huge, marginHorizontal: space.l, paddingVertical: space.huge, paddingHorizontal: space.xl, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: ink.line },
  lock: { width: 56, height: 56, borderRadius: 28, borderWidth: 1.5, borderColor: ink.line, alignItems: 'center', justifyContent: 'center' },
  lockedBody: { color: ink.dim, textAlign: 'center', marginTop: space.xs, lineHeight: 21, maxWidth: 280 },

  now: { flexDirection: 'row', alignItems: 'center', gap: space.m, marginHorizontal: space.l, marginTop: space.xxl, padding: space.m, borderRadius: radius.button, borderCurve: 'continuous', backgroundColor: ink.tile },
  nowLabel: { flexDirection: 'row', alignItems: 'center', gap: 5 },
  nowPlay: { width: 36, height: 36, borderRadius: 18, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center', marginRight: space.xs },

  section: { marginTop: 28 },
  sectionTitle: { color: ink.text, paddingHorizontal: space.l, marginBottom: space.m },
  shelf: { gap: 14, paddingHorizontal: space.l },
  playlist: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 64 },
  nothing: { color: ink.faint, textAlign: 'center', marginTop: space.huge, paddingHorizontal: space.xxl },
});
