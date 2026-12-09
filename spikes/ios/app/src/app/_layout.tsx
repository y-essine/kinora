import {
  Figtree_500Medium,
  Figtree_600SemiBold,
  Figtree_700Bold,
  Figtree_800ExtraBold,
  useFonts,
} from '@expo-google-fonts/figtree';
import { Stack, useRouter } from 'expo-router';
import { useEffect } from 'react';
import { StatusBar } from 'expo-status-bar';
import { StyleSheet, Text } from 'react-native';
import { GestureHandlerRootView } from 'react-native-gesture-handler';
import { SafeAreaProvider } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import { useDevNav, useDevScreens } from '../dev/devNav';
import { DjProvider } from '../state/dj';
import { useLibrarySync } from '../data/library';
import { Toasts } from '../ui/Toast';
import { ink, type } from '../ui/tokens';

export default function Root() {
  useFonts({ Figtree_500Medium, Figtree_600SemiBold, Figtree_700Bold, Figtree_800ExtraBold });
  const router = useRouter();
  // Dev: `kdev nav <screen>` and `?screen=` on web open these.
  useDevScreens({
    home: () => router.navigate('/'),
    search: (p) => router.navigate({ pathname: '/search', params: p }),
    library: () => router.navigate('/library'),
    session: () => router.navigate('/session'),
    player: () => router.navigate({ pathname: '/player', params: { view: 'player' } }),
    lyrics: () => router.navigate({ pathname: '/player', params: { view: 'lyrics' } }),
    decks: () => router.navigate({ pathname: '/player', params: { view: 'decks' } }),
    liked: () => router.navigate('/list/liked'),
    list: (p) => router.navigate({ pathname: '/list/[id]', params: { id: p.id ?? 'liked' } }),
    add: () => router.navigate('/add'),
  });
  useDevNav();
  useLibrarySync();
  useMixDefaults();
  const failed = Kinora.startError();

  return (
    <GestureHandlerRootView style={styles.root}>
      <SafeAreaProvider>
        <DjProvider>
          <StatusBar style="light" />
          {failed ? <Text style={[type.caption, styles.error]}>The DJ engine did not start: {failed}</Text> : null}
          <Stack screenOptions={{ headerShown: false, contentStyle: { backgroundColor: ink.bg } }}>
            <Stack.Screen name="(tabs)" />
            <Stack.Screen name="player" options={{ presentation: 'modal', contentStyle: { backgroundColor: '#111113' } }} />
            <Stack.Screen
              name="add"
              options={{ presentation: 'formSheet', sheetAllowedDetents: [0.6, 1], sheetGrabberVisible: false, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen name="list/[id]" />
          </Stack>
          <Toasts />
        </DjProvider>
      </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}

/**
 * Once per install: Blend over 4 bars, what mixes best so far. New installs get it from the engine; this
 * moves phones that kept the older default (Auto, 8 bars). A later pick by the user is left alone.
 */
function useMixDefaults() {
  useEffect(() => {
    if (Kinora.kept<number>('mixDefaults') === 1) return;
    Kinora.send({ cmd: 'fadeBars', bars: 4 });
    Kinora.send({ cmd: 'transition', transition: 'blend' });
    Kinora.keep('mixDefaults', 1);
  }, []);
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  error: { color: ink.danger, paddingHorizontal: 20, paddingTop: 60 },
});
