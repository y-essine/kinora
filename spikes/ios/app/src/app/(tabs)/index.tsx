import { HomeScreen } from '../../screens/HomeScreen';
import { useSnap } from '../../state/dj';

export default function Home() {
  const snap = useSnap();
  return <HomeScreen current={snap?.current?.id} />;
}
