import { NativeTabs } from 'expo-router/native-tabs';
import { Platform, StyleSheet, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useSnap } from '../../state/dj';
import { MiniPlayer } from '../../ui/MiniPlayer';
import { ink } from '../../ui/tokens';
import { hasSession } from '../../useDj';

/** iOS 26 docks the mini player into the Liquid Glass tab bar; elsewhere it floats above it. */
const DOCKED = Platform.OS === 'ios' && Number.parseInt(String(Platform.Version), 10) >= 26;

export default function Tabs() {
  const snap = useSnap();
  const session = hasSession(snap);
  const insets = useSafeAreaInsets();
  return (
    <View style={styles.root}>
      <NativeTabs tintColor={ink.text} minimizeBehavior="onScrollDown">
        <NativeTabs.Trigger name="index">
          <NativeTabs.Trigger.Icon sf={{ default: 'house', selected: 'house.fill' }} />
          <NativeTabs.Trigger.Label>Home</NativeTabs.Trigger.Label>
        </NativeTabs.Trigger>
        <NativeTabs.Trigger name="library">
          <NativeTabs.Trigger.Icon sf={{ default: 'square.stack', selected: 'square.stack.fill' }} />
          <NativeTabs.Trigger.Label>Library</NativeTabs.Trigger.Label>
        </NativeTabs.Trigger>
        <NativeTabs.Trigger name="session">
          <NativeTabs.Trigger.Icon sf={{ default: 'person.2', selected: 'person.2.fill' }} />
          <NativeTabs.Trigger.Label>Session</NativeTabs.Trigger.Label>
        </NativeTabs.Trigger>
        <NativeTabs.Trigger name="search" role="search">
          <NativeTabs.Trigger.Icon sf="magnifyingglass" />
          <NativeTabs.Trigger.Label>Search</NativeTabs.Trigger.Label>
        </NativeTabs.Trigger>
        {DOCKED && session ? (
          <NativeTabs.BottomAccessory>
            <MiniPlayer docked />
          </NativeTabs.BottomAccessory>
        ) : null}
      </NativeTabs>
      {!DOCKED && session ? (
        <View style={[styles.floating, { bottom: Platform.OS === 'web' ? 8 + insets.bottom : 58 + insets.bottom }]}>
          <MiniPlayer />
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  floating: { position: 'absolute', left: 8, right: 8 },
});
