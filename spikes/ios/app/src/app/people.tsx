import { useLocalSearchParams } from 'expo-router';
import { PeopleScreen } from '../screens/social/PeopleScreen';

/** Find people. Dev previews: `q=` starts with a search. */
export default function People() {
  const { q } = useLocalSearchParams<{ q?: string }>();
  return <PeopleScreen q={__DEV__ ? q : undefined} />;
}
