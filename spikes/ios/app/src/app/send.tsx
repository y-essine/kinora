import { useLocalSearchParams } from 'expo-router';
import { useSnap } from '../state/dj';
import { SendToFriend } from '../screens/social/SendToFriend';

/** The friend picker sheet (opened with sendSong / newMessage). Dev previews: `track=1` sends the playing song. */
export default function Send() {
  const { track } = useLocalSearchParams<{ track?: string }>();
  const snap = useSnap();
  return <SendToFriend demoTrack={__DEV__ && track ? (snap?.current ?? undefined) : undefined} />;
}
