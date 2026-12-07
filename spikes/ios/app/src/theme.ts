import { Easing } from 'react-native-reanimated';

export const color = {
  bg: '#0A0A0B',
  raised: '#151517',
  line: '#232327',
  text: '#F4F2EE',
  dim: '#9A978F',
  faint: '#5C5A55',
  amber: '#F5A524',
  amberDim: '#7A5414',
  red: '#FF6B5E',
};

/** Short ease-out timings (no springs). */
export const motion = { fast: 140, base: 220, slow: 280 };

export function clock(seconds: number | null | undefined): string {
  if (seconds == null || !isFinite(seconds) || seconds < 0) return '–:––';
  const s = Math.floor(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Fast out, gentle settle; for things leaving: a plain ease-in. No springs. */
export const ease = Easing.bezier(0.2, 0, 0, 1);
export const easeIn = Easing.bezier(0.4, 0, 1, 1);
