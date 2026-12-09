import { Stack, useLocalSearchParams } from 'expo-router';
import { useMemo } from 'react';
import { Story } from '../recap/Story';
import { whatsNewSlides } from '../recap/whatsNewSlides';

/**
 * What's new: this version's features as story slides (src/recap/whatsNewSlides.tsx). Shown once after
 * an update by `useWhatsNew()`, and any time by `openWhatsNew()` (both in src/recap/open.ts).
 * Dev: `slide=N` starts there, `hold=1` stops the clock (kdev web-shot /whatsnew slide=2 hold=1).
 */
export default function WhatsNew() {
  const params = useLocalSearchParams<{ slide?: string; hold?: string }>();
  const slides = useMemo(whatsNewSlides, []);
  return (
    <>
      <Stack.Screen options={{ presentation: 'fullScreenModal', headerShown: false, animation: 'fade', gestureEnabled: false }} />
      <Story slides={slides} brand="What's new" start={Number(params.slide) || 0} hold={__DEV__ && !!params.hold} />
    </>
  );
}
