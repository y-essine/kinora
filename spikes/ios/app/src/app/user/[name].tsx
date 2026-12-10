import { useLocalSearchParams } from 'expo-router';
import { ProfileScreen } from '../../screens/social/ProfileScreen';

/** Someone's profile by Kinora name (my own name: my profile, with Edit). */
export default function User() {
  const { name } = useLocalSearchParams<{ name: string }>();
  return <ProfileScreen name={name} />;
}
