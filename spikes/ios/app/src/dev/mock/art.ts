/** Placeholder cover art: a generated gradient as a data URL, so previews never touch the network. */

function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function art(seed: string, w = 320, h = 320): string {
  const n = hash(seed);
  const a = n % 360;
  const b = (a + 40 + ((n >>> 8) % 90)) % 360;
  const cx = 20 + ((n >>> 4) % 60);
  const cy = 20 + ((n >>> 12) % 60);
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMidYMid slice">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0" stop-color="hsl(${a} 62% 46%)"/><stop offset="1" stop-color="hsl(${b} 70% 22%)"/></linearGradient></defs>` +
    `<rect width="${w}" height="${h}" fill="url(#g)"/>` +
    `<circle cx="${(cx * w) / 100}" cy="${(cy * h) / 100}" r="${Math.min(w, h) * 0.34}" fill="hsl(${b} 85% 72% / 0.30)"/>` +
    `<circle cx="${((100 - cx) * w) / 100}" cy="${((100 - cy) * h) / 100}" r="${Math.min(w, h) * 0.18}" fill="hsl(${a} 90% 80% / 0.22)"/>` +
    `</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export { hash };
