import { useRouter } from 'expo-router';
import type { SymbolViewProps } from 'expo-symbols';
import type { ReactNode } from 'react';
import { ActionSheetIOS, Platform, StyleSheet, Text, View, type StyleProp, type ViewStyle } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Icon } from '../../Icon';
import { follow, unfollow } from '../../social/store';
import { shownName, type Track, type UserCard } from '../../social/types';
import { Avatar } from '../../ui/Avatar';
import { Cover } from '../../ui/Cover';
import { Press } from '../../ui/Press';
import { Skeleton } from '../../ui/Skeleton';
import { ink, radius, space, type } from '../../ui/tokens';

export const BAR = 44;

/** Opens someone's profile. */
export function useOpenProfile() {
  const router = useRouter();
  return (name: string) => router.push({ pathname: '/user/[name]', params: { name } });
}

/** A round button holding one symbol (back, more, new message). */
export function RoundButton({ icon, label, onPress, dot }: { icon: SymbolViewProps['name']; label: string; onPress: () => void; dot?: boolean }) {
  return (
    <Press onPress={onPress} haptic="select" accessibilityLabel={label} hitSlop={6} style={styles.round}>
      <Icon name={icon} size={16} weight="bold" />
      {dot ? <View style={styles.roundDot} /> : null}
    </Press>
  );
}

/**
 * A pushed screen: a bar (back, an optional centred title, actions) over its content. `large` puts the
 * title under the bar in the display size, as Settings does.
 */
export function Screen({
  title,
  large,
  center,
  actions,
  children,
  style,
}: {
  title?: string;
  large?: boolean;
  /** Something else than text in the middle of the bar (the chat's person). */
  center?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  style?: StyleProp<ViewStyle>;
}) {
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const back = () => (router.canGoBack() ? router.back() : router.replace('/'));
  return (
    <View style={[styles.screen, style]}>
      <View style={[styles.bar, { marginTop: insets.top }]}>
        <RoundButton icon="chevron.left" label="Back" onPress={back} />
        <View style={styles.barMiddle}>
          {center ??
            (title && !large ? (
              <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
                {title}
              </Text>
            ) : null)}
        </View>
        <View style={styles.barActions}>{actions ?? <View style={{ width: 36 }} />}</View>
      </View>
      {large && title ? (
        <Text style={[type.display, styles.large]} accessibilityRole="header">
          {title}
        </Text>
      ) : null}
      {children}
    </View>
  );
}

/** A sheet's top: a title and Done. */
export function SheetHead({ title, onDone, done = 'Done' }: { title: string; onDone: () => void; done?: string }) {
  return (
    <View style={styles.sheetHead}>
      <Text style={[type.heading, { color: ink.text, flex: 1 }]} numberOfLines={1}>
        {title}
      </Text>
      <Press onPress={onDone} accessibilityLabel={done} hitSlop={8} style={styles.sheetDone}>
        <Text style={[type.body, { color: ink.text }]}>{done}</Text>
      </Press>
    </View>
  );
}

/** Follow / Follow back / Requested / Following. Leaving asks first; a request is taken back at once. */
export function FollowButton({ user, wide }: { user: UserCard; wide?: boolean }) {
  const state = user.rel.following;
  const primary = state === 'none';
  const label = state === 'yes' ? 'Following' : state === 'requested' ? 'Requested' : user.rel.follows_me ? 'Follow back' : 'Follow';
  const press = () => {
    if (state === 'none') return void follow(user);
    if (state === 'requested') return void unfollow(user);
    confirmSheet(`Unfollow ${shownName(user)}?`, user.public ? undefined : 'Their profile is private: you would have to ask again to follow them.', 'Unfollow', () => void unfollow(user));
  };
  return (
    <Press onPress={press} haptic="light" accessibilityLabel={`${label} ${user.name}`} style={[styles.follow, wide && styles.followWide, primary ? styles.followOn : styles.followOff]}>
      <Text style={[type.label, { color: primary ? ink.bg : ink.text }]}>{label}</Text>
    </Press>
  );
}

/** A destructive confirmation as an action sheet (on web, where there is none, it just runs). */
export function confirmSheet(title: string, message: string | undefined, action: string, run: () => void) {
  if (Platform.OS !== 'ios') return run();
  ActionSheetIOS.showActionSheetWithOptions(
    { title, message, options: [action, 'Cancel'], destructiveButtonIndex: 0, cancelButtonIndex: 1, userInterfaceStyle: 'dark' },
    (i) => i === 0 && run(),
  );
}

/** A person in a list: avatar, name, a quiet second line, and something at the end. */
export function PersonRow({
  user,
  sub,
  trailing,
  onPress,
  size = 48,
}: {
  user: UserCard;
  sub?: string;
  trailing?: ReactNode;
  onPress?: () => void;
  size?: number;
}) {
  const open = useOpenProfile();
  const second = sub ?? (user.display ? user.name : null);
  return (
    <Press onPress={onPress ?? (() => open(user.name))} scale={0.985} accessibilityLabel={shownName(user)} style={styles.person}>
      <Avatar name={shownName(user)} seed={user.seed} size={size} />
      <View style={styles.personText}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {shownName(user)}
        </Text>
        {second ? (
          <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
            {second}
          </Text>
        ) : null}
      </View>
      {trailing}
    </Press>
  );
}

/** A song in a list: cover, title, artist, and something at the end. */
export function TrackRow({ track, onPress, onLongPress, trailing, size = 48 }: { track: Track; onPress: () => void; onLongPress?: () => void; trailing?: ReactNode; size?: number }) {
  return (
    <Press onPress={onPress} onLongPress={onLongPress} scale={0.985} accessibilityLabel={`${track.title}, ${track.artist}`} style={styles.track}>
      <Cover url={track.cover} size={size} recyclingKey={track.id} />
      <View style={styles.personText}>
        <Text style={[type.body, { color: ink.text }]} numberOfLines={1}>
          {track.title}
        </Text>
        <Text style={[type.caption, { color: ink.dim }]} numberOfLines={1}>
          {track.artist}
        </Text>
      </View>
      {trailing}
    </Press>
  );
}

/** Rows breathing while a list loads. */
export function RowsSkeleton({ rows = 5, round = true }: { rows?: number; round?: boolean }) {
  return (
    <View>
      {Array.from({ length: rows }, (_, i) => (
        <View key={i} style={styles.person}>
          <Skeleton width={48} height={48} radius={round ? 24 : radius.tile} />
          <View style={{ flex: 1, gap: 7 }}>
            <Skeleton width={`${46 + ((i * 17) % 30)}%`} height={13} />
            <Skeleton width={`${28 + ((i * 11) % 24)}%`} height={11} />
          </View>
        </View>
      ))}
    </View>
  );
}

/** Nothing here (yet): a symbol, a line, a sentence and at most one thing to do. */
export function Empty({
  icon,
  title,
  body,
  action,
  onAction,
  style,
}: {
  icon: SymbolViewProps['name'];
  title: string;
  body?: string;
  action?: string;
  onAction?: () => void;
  style?: StyleProp<ViewStyle>;
}) {
  return (
    <View style={[styles.empty, style]}>
      <View style={styles.emptyIcon}>
        <Icon name={icon} size={24} tint={ink.dim} />
      </View>
      <Text style={[type.heading, styles.emptyTitle]}>{title}</Text>
      {body ? <Text style={[type.bodyMedium, styles.emptyBody]}>{body}</Text> : null}
      {action && onAction ? (
        <Press onPress={onAction} haptic="light" style={styles.emptyAction}>
          <Text style={[type.label, { color: ink.bg }]}>{action}</Text>
        </Press>
      ) : null}
    </View>
  );
}

/** A fetch failed and there is nothing to show instead. */
export function Offline({ onRetry }: { onRetry: () => void }) {
  return <Empty icon="wifi.slash" title="Can’t reach Kinora" body="Check the connection and try again." action="Try again" onAction={onRetry} />;
}

/** The social screens without a Kinora account: one calm prompt to pick a name. */
export function SignedOut({ title = 'Find your people', body }: { title?: string; body?: string }) {
  const router = useRouter();
  return (
    <Empty
      icon="person.2"
      title={title}
      body={body ?? 'Pick a Kinora name to follow friends, see what they’re playing and send each other songs.'}
      action="Pick a name"
      onAction={() => router.dismissTo('/session')}
      style={{ marginTop: space.huge * 2 }}
    />
  );
}

/** A count on a dark pill (unread messages). */
export function Badge({ n }: { n: number }) {
  if (n <= 0) return null;
  return (
    <View style={styles.badge}>
      <Text style={[type.micro, { color: ink.bg, fontSize: 11 }]}>{n > 99 ? '99+' : n}</Text>
    </View>
  );
}

/** Small uppercase heading over a group of rows. */
export function Overline({ children, style }: { children: string; style?: StyleProp<ViewStyle> }) {
  return (
    <View style={[styles.overline, style]}>
      <Text style={[type.overline, { color: ink.dim }]}>{children}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: ink.bg },
  bar: { height: BAR, flexDirection: 'row', alignItems: 'center', paddingHorizontal: space.l, gap: space.m },
  barMiddle: { flex: 1, minWidth: 0, alignItems: 'center', justifyContent: 'center' },
  barActions: { flexDirection: 'row', alignItems: 'center', gap: space.s },
  large: { color: ink.text, paddingHorizontal: space.xl, marginTop: space.xs, marginBottom: space.s },
  round: { width: 36, height: 36, borderRadius: 18, backgroundColor: ink.elevated, alignItems: 'center', justifyContent: 'center' },
  roundDot: { position: 'absolute', top: 1, right: 1, width: 10, height: 10, borderRadius: 5, backgroundColor: ink.text, borderWidth: 2, borderColor: ink.bg },

  sheetHead: { flexDirection: 'row', alignItems: 'center', height: 56, paddingHorizontal: space.l, marginTop: space.s },
  sheetDone: { height: 44, paddingLeft: space.l, justifyContent: 'center' },

  follow: { height: 34, minWidth: 96, paddingHorizontal: space.l, borderRadius: radius.pill, alignItems: 'center', justifyContent: 'center' },
  followWide: { flex: 1, height: 44 },
  followOn: { backgroundColor: ink.text },
  followOff: { backgroundColor: ink.tile },

  person: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, minHeight: 64 },
  personText: { flex: 1, minWidth: 0, gap: 2 },
  track: { flexDirection: 'row', alignItems: 'center', gap: space.m, paddingHorizontal: space.l, height: 60 },

  empty: { alignItems: 'center', paddingHorizontal: space.huge, marginTop: space.huge * 1.5 },
  emptyIcon: { width: 64, height: 64, borderRadius: 32, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
  emptyTitle: { color: ink.text, textAlign: 'center', marginTop: space.l },
  emptyBody: { color: ink.dim, textAlign: 'center', marginTop: space.s, lineHeight: 21, maxWidth: 300 },
  emptyAction: { height: 44, paddingHorizontal: space.xxl, borderRadius: radius.pill, backgroundColor: ink.text, justifyContent: 'center', marginTop: space.xl },

  badge: { minWidth: 20, height: 20, paddingHorizontal: 6, borderRadius: 10, backgroundColor: ink.text, alignItems: 'center', justifyContent: 'center' },
  overline: { paddingHorizontal: space.xl, paddingTop: space.xl, paddingBottom: space.s },
});
