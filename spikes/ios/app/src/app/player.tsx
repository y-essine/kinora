import { useLocalSearchParams } from 'expo-router';
import { PlayerScreen, type PlayerView } from '../screens/PlayerScreen';

export default function Player() {
  const { view } = useLocalSearchParams<{ view?: PlayerView }>();
  return <PlayerScreen initial={view ?? 'player'} />;
}
