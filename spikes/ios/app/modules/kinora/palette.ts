import { requireOptionalNativeModule } from 'expo';
import { tame } from './tame';

/** A cover's colours, each already at a lightness white text reads on. */
export type Palette = {
  /** The player's top: a dark tint of the cover's main colour. */
  background: string;
  /** Lighter, for the lyrics and cards on the player. */
  surface: string;
  /** Near black, where the player's gradient ends. */
  deep: string;
  /** Secondary text on background/surface. */
  muted: string;
  /** Lines still to come in the lyrics, on surface. */
  dim: string;
  /** The cover's most vivid colour. */
  accent: string;
};

export const NEUTRAL: Palette = {
  background: '#2C2C30',
  surface: '#4A4A50',
  deep: '#111113',
  muted: '#D8D6D2',
  dim: '#1E1E21',
  accent: '#F4F2EE',
};

const native = requireOptionalNativeModule<{ colors(url: string): Promise<Palette | null> }>('KinoraPalette');
const known = new Map<string, Palette>();

/** What is known already, without waiting. */
export function paletteNow(url: string | null | undefined): Palette | undefined {
  return url ? known.get(url) : undefined;
}

export async function paletteOf(url: string | null | undefined): Promise<Palette> {
  if (!url) return NEUTRAL;
  const hit = known.get(url);
  if (hit) return hit;
  let found: Palette | null = null;
  try {
    found = native ? await native.colors(url) : guess(url);
  } catch {
    found = null;
  }
  const palette = found ? tame(found) : NEUTRAL;
  known.set(url, palette);
  return palette;
}

/** Without the native module (web preview, an older binary): a stable hue from the address. */
function guess(url: string): Palette {
  let h = 0;
  for (let i = 0; i < url.length; i++) h = (h * 31 + url.charCodeAt(i)) >>> 0;
  const hue = h % 360;
  const hsl = (s: number, l: number) => {
    const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
    const f = (n: number) => {
      const k = (n + hue / 30) % 12;
      const c = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
      return Math.round(c * 255).toString(16).padStart(2, '0');
    };
    return `#${f(0)}${f(8)}${f(4)}`.toUpperCase();
  };
  return {
    background: hsl(55, 24),
    surface: hsl(50, 38),
    deep: hsl(40, 7),
    muted: hsl(30, 90),
    dim: hsl(60, 12),
    accent: hsl(85, 62),
  };
}
