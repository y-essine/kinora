import { useLocalSearchParams } from 'expo-router';
import { FollowList } from '../screens/social/FollowList';

/** `?name=&kind=followers|following`: who follows someone, or who they follow. */
export default function Follows() {
  const { name, kind } = useLocalSearchParams<{ name: string; kind?: string }>();
  return <FollowList name={name} kind={kind === 'following' ? 'following' : 'followers'} />;
}
