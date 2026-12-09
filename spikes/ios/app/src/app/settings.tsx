import { useLocalSearchParams } from 'expo-router';
import { SettingsScreen } from '../screens/SettingsScreen';

/**
 * Settings, pushed over the tabs. Dev builds only: `demo=1` previews a signed-in account with a pairing
 * code, `y=900` opens scrolled down (`kdev web-shot settings y=900`).
 */
export default function Settings() {
  const { demo, y } = useLocalSearchParams<{ demo?: string; y?: string }>();
  return <SettingsScreen demo={__DEV__ && !!demo} startAt={__DEV__ && y ? Number(y) || 0 : undefined} />;
}
