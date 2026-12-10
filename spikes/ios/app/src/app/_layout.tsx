import {
  Figtree_500Medium,
  Figtree_600SemiBold,
  Figtree_700Bold,
  Figtree_800ExtraBold,
  useFonts,
} from '@expo-google-fonts/figtree';
import { DarkTheme, Stack, ThemeProvider, useRouter } from 'expo-router';
import { useEffect } from 'react';
import { StatusBar } from 'expo-status-bar';
import { StyleSheet, Text } from 'react-native';
import { GestureHandlerRootView } from 'react-native-gesture-handler';
import { SafeAreaProvider } from 'react-native-safe-area-context';
import * as Kinora from '../../modules/kinora';
import { useDevNav, useDevScreens } from '../dev/devNav';
import { DjProvider } from '../state/dj';
import { useLibrarySync } from '../data/library';
import { useAppUpdates } from '../data/ota';
import { useWhatsNew } from '../recap/open';
import { useSocial } from '../social/hooks';
import { PlayerSheet } from '../ui/PlayerSheet';
import { closePlayer, openPlayer } from '../state/sheet';
import { Toasts } from '../ui/Toast';
import { ink, type } from '../ui/tokens';

export default function Root() {
  useFonts({ Figtree_500Medium, Figtree_600SemiBold, Figtree_700Bold, Figtree_800ExtraBold });
  const router = useRouter();
  // Dev: `kdev nav <screen>` and `?screen=` on web open these.
  useDevScreens({
    home: () => (closePlayer(), router.navigate('/')),
    search: (p) => (closePlayer(), router.navigate({ pathname: '/search', params: p })),
    library: () => (closePlayer(), router.navigate('/library')),
    session: () => (closePlayer(), router.navigate('/session')),
    player: () => openPlayer('player'),
    recap: (p) => (closePlayer(), router.navigate({ pathname: '/recap', params: p })),
    whatsnew: (p) => (closePlayer(), router.navigate({ pathname: '/whatsnew', params: p })),
    lyrics: () => openPlayer('lyrics'),
    decks: () => openPlayer('decks'),
    close: () => closePlayer(),
    liked: () => router.navigate('/list/liked'),
    list: (p) => router.navigate({ pathname: '/list/[id]', params: { id: p.id ?? 'liked' } }),
    add: () => router.navigate('/add'),
    settings: (p) => (closePlayer(), router.navigate({ pathname: '/settings', params: p })),
    // Social (the web preview answers from src/dev/mock/social.ts; `social=signedout|empty|flaky|incoming`).
    messages: () => (closePlayer(), router.navigate('/messages')),
    'message-requests': () => (closePlayer(), router.navigate('/messages/requests')),
    chat: (p) => (closePlayer(), router.navigate({ pathname: '/chat/[id]', params: { id: p.id ?? 'c-mia', ...(p.send ? { send: p.send } : {}) } })),
    profile: (p) => (closePlayer(), router.navigate({ pathname: '/user/[name]', params: { name: p.name ?? 'mia' } })),
    me: () => (closePlayer(), router.navigate({ pathname: '/user/[name]', params: { name: 'sam' } })),
    'profile-edit': () => (closePlayer(), router.navigate('/profile-edit')),
    'follow-requests': () => (closePlayer(), router.navigate('/follow-requests')),
    people: (p) => (closePlayer(), router.navigate({ pathname: '/people', params: p })),
    follows: (p) => (closePlayer(), router.navigate({ pathname: '/follows', params: { name: p.name ?? 'sam', kind: p.kind ?? 'followers' } })),
    'user-playlist': (p) => (closePlayer(), router.navigate({ pathname: '/user-playlist', params: { name: p.name ?? 'mia', id: p.id ?? 'u-mia-pl0', title: p.title ?? 'After hours' } })),
    blocked: () => (closePlayer(), router.navigate('/blocked')),
    send: (p) => (closePlayer(), router.navigate({ pathname: '/send', params: p })),
    'pick-song': () => (closePlayer(), router.navigate('/pick-song')),
  });
  useDevNav();
  useLibrarySync();
  useMixDefaults();
  useWhatsNew();
  useAppUpdates();
  const failed = Kinora.startError();

  return (
    <GestureHandlerRootView style={styles.root}>
      <SafeAreaProvider>
        <ThemeProvider value={THEME}>
        <DjProvider>
          <StatusBar style="light" />
          <Social />
          {failed ? <Text style={[type.caption, styles.error]}>The DJ engine did not start: {failed}</Text> : null}
          <Stack screenOptions={{ headerShown: false, contentStyle: { backgroundColor: ink.bg } }}>
            <Stack.Screen name="(tabs)" />
            <Stack.Screen
              name="add"
              options={{ presentation: 'formSheet', sheetAllowedDetents: [0.6, 1], sheetGrabberVisible: false, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen
              name="song"
              options={{ presentation: 'formSheet', sheetAllowedDetents: 'fitToContents', sheetGrabberVisible: true, sheetCornerRadius: 24, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen
              name="send"
              options={{ presentation: 'formSheet', sheetAllowedDetents: [0.7, 1], sheetGrabberVisible: true, sheetCornerRadius: 24, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen
              name="pick-song"
              options={{ presentation: 'formSheet', sheetAllowedDetents: [0.7, 1], sheetGrabberVisible: true, sheetCornerRadius: 24, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen
              name="profile-edit"
              options={{ presentation: 'formSheet', sheetAllowedDetents: [1], sheetGrabberVisible: false, sheetCornerRadius: 24, contentStyle: { backgroundColor: ink.raised } }}
            />
            <Stack.Screen name="messages/index" />
            <Stack.Screen name="messages/requests" />
            <Stack.Screen name="chat/[id]" />
            <Stack.Screen name="user/[name]" />
            <Stack.Screen name="user-playlist" />
            <Stack.Screen name="follows" />
            <Stack.Screen name="follow-requests" />
            <Stack.Screen name="people" />
            <Stack.Screen name="blocked" />
            <Stack.Screen name="list/[id]" />
            <Stack.Screen name="settings" />
            <Stack.Screen name="recap" options={{ presentation: 'fullScreenModal', headerShown: false, animation: 'fade', gestureEnabled: false }} />
            <Stack.Screen name="whatsnew" options={{ presentation: 'fullScreenModal', headerShown: false, animation: 'fade', gestureEnabled: false }} />
          </Stack>
          <PlayerSheet />
          <Toasts />
        </DjProvider>
        </ThemeProvider>
      </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}

/** Inside the engine's provider: the social layer needs what plays (to tell friends). */
function Social() {
  useSocial();
  return null;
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

/** Dark everywhere native: headers, search bars and their keyboards follow the navigation theme. */
const THEME = { ...DarkTheme, colors: { ...DarkTheme.colors, background: ink.bg, card: ink.bg, text: ink.text, primary: ink.text } };

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.bg },
  error: { color: ink.danger, paddingHorizontal: 20, paddingTop: 60 },
});
