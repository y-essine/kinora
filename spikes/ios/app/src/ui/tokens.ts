import { Easing } from 'react-native-reanimated';
import type { TextStyle } from 'react-native';

/**
 * Kinora's look ("Glass"): near-black, type-led, and the cover's own colours on the player
 * (see modules/kinora/palette.ts). One accent, picked with the app icon (Mono / Acid / Signal).
 */
export const ink = {
  bg: '#0B0B0D',
  raised: '#151517',
  elevated: '#1D1D20',
  tile: 'rgba(255,255,255,0.08)',
  press: 'rgba(255,255,255,0.14)',
  line: 'rgba(255,255,255,0.08)',
  text: '#F4F2EE',
  dim: '#A3A09A',
  faint: '#6E6B66',
  scrim: 'rgba(0,0,0,0.5)',
  danger: '#FF6B5E',
};

export type AccentName = 'mono' | 'acid' | 'signal';
export const accents: Record<AccentName, { accent: string; onAccent: string }> = {
  mono: { accent: '#F4F2EE', onAccent: '#0B0B0D' },
  acid: { accent: '#C8FF2E', onAccent: '#0B0B0D' },
  signal: { accent: '#FF2D3B', onAccent: '#FFFFFF' },
};

export const font = {
  medium: 'Figtree_500Medium',
  semibold: 'Figtree_600SemiBold',
  bold: 'Figtree_700Bold',
  heavy: 'Figtree_800ExtraBold',
};

/** Type scale. Use these, never ad-hoc sizes. */
export const type = {
  display: { fontFamily: font.heavy, fontSize: 28, letterSpacing: -0.6 },
  title: { fontFamily: font.heavy, fontSize: 23, letterSpacing: -0.4 },
  heading: { fontFamily: font.heavy, fontSize: 21, letterSpacing: -0.4 },
  lyric: { fontFamily: font.heavy, fontSize: 26, lineHeight: 32, letterSpacing: -0.4 },
  body: { fontFamily: font.semibold, fontSize: 15 },
  bodyMedium: { fontFamily: font.medium, fontSize: 15 },
  label: { fontFamily: font.bold, fontSize: 13 },
  caption: { fontFamily: font.medium, fontSize: 12 },
  micro: { fontFamily: font.bold, fontSize: 10, letterSpacing: 0.2 },
  overline: { fontFamily: font.semibold, fontSize: 11, letterSpacing: 0.7, textTransform: 'uppercase' },
} satisfies Record<string, TextStyle>;

export const space = { xs: 4, s: 8, m: 12, l: 16, xl: 20, xxl: 24, huge: 32 };
export const radius = { tile: 6, card: 8, sheet: 16, button: 12, pill: 999 };

/** Motion: short ease-out, no springs, no overshoot. */
export const motion = { press: 110, fast: 140, base: 220, slow: 280, colour: 450 };
export const ease = Easing.bezier(0.2, 0, 0, 1);
export const easeIn = Easing.bezier(0.4, 0, 1, 1);

/** Pressed things shrink this much. */
export const PRESS_SCALE = 0.97;
