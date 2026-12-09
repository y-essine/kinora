import { Stack, useLocalSearchParams } from 'expo-router';
import { useMemo, useState } from 'react';
import { allPlays, flushPlays } from '../data/plays';
import { recapSlides } from '../recap/RecapSlides';
import { Story } from '../recap/Story';
import { summarize, type Period } from '../recap/stats';

/**
 * Kinora Wrapped: a listening recap as story slides, from the play log (src/data/plays.ts). Opens on
 * this month when it has enough behind it, else on all time; the intro switches between the two when
 * they differ. `openRecap()` (src/recap/open.ts) opens it.
 * Params: `period=month|all`; dev: `slide=N` starts there, `hold=1` stops the clock (kdev web-shot /recap slide=3 hold=1).
 */
export default function Recap() {
  const params = useLocalSearchParams<{ period?: string; slide?: string; hold?: string }>();
  // As it was when opened: the numbers do not move under the slides while music plays.
  const [logs] = useState(() => (flushPlays(), allPlays()));
  const month = useMemo(() => summarize(logs, 'month'), [logs]);
  const all = useMemo(() => summarize(logs, 'all'), [logs]);
  // Two periods only when all time holds more than this month does.
  const both = all.seconds > month.seconds && month.seconds > 0;
  const [period, setPeriod] = useState<Period>(() =>
    params.period === 'all' || params.period === 'month' ? params.period : month.enough || !all.enough ? 'month' : 'all',
  );
  const recap = period === 'month' ? month : all;
  const slides = useMemo(() => recapSlides(recap, both ? { period, pick: setPeriod } : null), [recap, both, period]);

  return (
    <>
      <Stack.Screen options={{ presentation: 'fullScreenModal', headerShown: false, animation: 'fade', gestureEnabled: false }} />
      <Story slides={slides} brand="Kinora Wrapped" start={Number(params.slide) || 0} hold={__DEV__ && !!params.hold} />
    </>
  );
}
