import { useLocalSearchParams } from 'expo-router';
import { ListScreen } from '../../screens/ListScreen';

/** A list of one's own: `/list/liked` (favourites) or `/list/<playlist id>`. */
export default function List() {
  const { id } = useLocalSearchParams<{ id: string }>();
  return <ListScreen id={id} />;
}
