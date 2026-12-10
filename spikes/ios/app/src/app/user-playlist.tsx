import { useLocalSearchParams } from 'expo-router';
import { FriendPlaylist } from '../screens/social/FriendPlaylist';

/** `?name=&id=&title=`: one of someone's playlists. */
export default function UserPlaylist() {
  const { name, id, title } = useLocalSearchParams<{ name: string; id: string; title?: string }>();
  return <FriendPlaylist owner={name} id={id} title={title} />;
}
