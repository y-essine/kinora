import { useEffect, useState } from 'react';
import { useSharedValue, withTiming, type SharedValue } from 'react-native-reanimated';
import { NEUTRAL, paletteNow, paletteOf, type Palette } from '../../modules/kinora/palette';
import { ease, motion } from './tokens';

/** The cover's palette, as plain colours (for rarely changing things). */
export function usePalette(url: string | null | undefined): Palette {
  const [palette, setPalette] = useState<Palette>(() => paletteNow(url) ?? NEUTRAL);
  useEffect(() => {
    let live = true;
    paletteOf(url).then((p) => live && setPalette(p));
    return () => {
      live = false;
    };
  }, [url]);
  return palette;
}

export type AnimatedPalette = { [K in keyof Palette]: SharedValue<string> };

/** The cover's palette as shared values that fade to the next cover's colours on the UI thread. */
export function useAnimatedPalette(url: string | null | undefined): AnimatedPalette {
  const start = paletteNow(url) ?? NEUTRAL;
  const sv: AnimatedPalette = {
    background: useSharedValue(start.background),
    surface: useSharedValue(start.surface),
    deep: useSharedValue(start.deep),
    muted: useSharedValue(start.muted),
    dim: useSharedValue(start.dim),
    accent: useSharedValue(start.accent),
  };
  useEffect(() => {
    let live = true;
    paletteOf(url).then((p) => {
      if (!live) return;
      for (const k of Object.keys(sv) as (keyof Palette)[])
        sv[k].value = withTiming(p[k], { duration: motion.colour, easing: ease });
    });
    return () => {
      live = false;
    };
  }, [url]);
  return sv;
}
