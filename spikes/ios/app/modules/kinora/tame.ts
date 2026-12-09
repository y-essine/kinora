import type { Palette } from './palette';

/**
 * Every role at the same perceived lightness, whatever the cover: the native side picks the hues, this
 * sets lightness and caps colourfulness in OKLCH (perceptual), so a pure blue cover's accent is as
 * readable on the dark player as a yellow one's, and no card turns into a neon slab. HSB "brightness"
 * can't do that: blue at 95 % brightness still looks nearly black.
 *
 * [OKLCH lightness, most chroma] per role.
 */
const ROLES: Record<keyof Palette, [number, number]> = {
  background: [0.3, 0.06],
  surface: [0.39, 0.07],
  deep: [0.17, 0.025],
  muted: [0.9, 0.035],
  dim: [0.25, 0.05],
  accent: [0.8, 0.13],
};

export function tame(p: Palette): Palette {
  const out = { ...p };
  for (const k of Object.keys(ROLES) as (keyof Palette)[]) {
    const [l, cmax] = ROLES[k];
    const [, c, h] = toOklch(p[k]);
    out[k] = fromOklch(l, Math.min(c, cmax), h);
  }
  return out;
}

const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = (v: number) => (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);

function toOklch(hex: string): [number, number, number] {
  const n = parseInt(hex.replace('#', '').slice(0, 6), 16);
  const r = lin(((n >> 16) & 255) / 255);
  const g = lin(((n >> 8) & 255) / 255);
  const b = lin((n & 255) / 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [L, Math.hypot(A, B), Math.atan2(B, A)];
}

function oklchToRgb(L: number, C: number, h: number): [number, number, number] {
  const A = C * Math.cos(h);
  const B = C * Math.sin(h);
  const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3;
  const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3;
  const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

/** The colour, with chroma lowered until it fits in sRGB (lightness and hue kept). */
function fromOklch(L: number, C: number, h: number): string {
  let lo = 0;
  let hi = C;
  let rgb = oklchToRgb(L, C, h);
  const inside = (c: number[]) => c.every((v) => v >= -0.0005 && v <= 1.0005);
  if (!inside(rgb)) {
    for (let i = 0; i < 20; i++) {
      const mid = (lo + hi) / 2;
      if (inside(oklchToRgb(L, mid, h))) lo = mid;
      else hi = mid;
    }
    rgb = oklchToRgb(L, lo, h);
  }
  const byte = (v: number) => Math.round(Math.min(1, Math.max(0, gam(Math.min(1, Math.max(0, v))))) * 255).toString(16).padStart(2, '0');
  return `#${byte(rgb[0])}${byte(rgb[1])}${byte(rgb[2])}`.toUpperCase();
}
