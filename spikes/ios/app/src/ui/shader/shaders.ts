/**
 * SkSL fragment shaders for the story screens (Wrapped, What's new), ported from Orbit's Recap. Each runs
 * per pixel, per frame, on the GPU through React Native Skia (ShaderView.tsx).
 * Uniforms shared by all: u_res (canvas size in px), u_time (seconds), c0..c3 (palette, 0..1 RGB).
 */

const COMMON = `
uniform float2 u_res;
uniform float u_time;
uniform half3 c0;
uniform half3 c1;
uniform half3 c2;
uniform half3 c3;

float hash(float2 p) {
  p = fract(p * float2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
float noise(float2 p) {
  float2 i = floor(p);
  float2 f = fract(p);
  float2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + float2(1.0, 0.0)), u.x),
             mix(hash(i + float2(0.0, 1.0)), hash(i + float2(1.0, 1.0)), u.x), u.y);
}
float fbm(float2 p) {
  float v = 0.0;
  float a = 0.5;
  for (int i = 0; i < 5; i++) {
    v += a * noise(p);
    p = p * 2.02 + float2(1.7, 9.2);
    a *= 0.5;
  }
  return v;
}
// Film grain, re-seeded every frame so it shimmers like print texture.
half3 grain(half3 col, float2 xy, float amt) {
  return col + half((hash(xy + fract(u_time * 7.0) * 97.0) - 0.5) * amt);
}
`;

// 1. Liquid mesh gradient: fbm domain warping (Inigo Quilez style), four-color palette.
export const FLOW = `${COMMON}
half4 main(float2 xy) {
  float2 uv = xy / u_res.y;
  float t = u_time * 0.12;
  float2 q = float2(fbm(uv * 1.1 + t), fbm(uv * 1.1 + float2(5.2, 1.3) - t));
  float2 r = float2(fbm(uv * 1.1 + 3.0 * q + float2(1.7, 9.2) + t * 1.3),
                    fbm(uv * 1.1 + 3.0 * q + float2(8.3, 2.8) - t));
  float f = fbm(uv * 1.1 + 2.6 * r);
  // The warped fbm lands in ~0.15..0.52 (median ~0.3, measured), so the palette spans that band.
  float k = f + 0.25 * (r.x - 0.5);
  half3 col = c0;
  col = mix(col, c1, half(smoothstep(0.17, 0.27, k)));
  col = mix(col, c2, half(smoothstep(0.29, 0.37, k)));
  col = mix(col, c3, half(smoothstep(0.39, 0.47, k)));
  return half4(grain(col, xy, 0.07), 1.0);
}`;

// 2. Pulse rings: hard-edged concentric bands radiating from a point, wobbling with angle.
export const RINGS = `${COMMON}
half4 main(float2 xy) {
  float2 p = (xy - float2(0.5, 0.62) * u_res) / u_res.y;
  float d = length(p);
  float a = atan(p.y, p.x);
  d += 0.035 * sin(a * 5.0 + u_time * 1.2) * smoothstep(0.0, 0.5, d);
  d += 0.02 * fbm(p * 4.0 + u_time * 0.3);
  float w = sin(d * 30.0 - u_time * 2.6);
  half band = half(smoothstep(-0.05, 0.05, w));
  half3 col = mix(c0, c1, band);
  float core = smoothstep(0.32, 0.0, d);
  col = mix(col, c2, half(core));
  col = mix(col, c3, half(smoothstep(0.55, 1.1, d) * 0.6));
  return half4(grain(col, xy, 0.06), 1.0);
}`;

// 3. Metaballs: six drifting blobs summed into a field, thresholded with a soft glowing rim.
export const BLOBS = `${COMMON}
half4 main(float2 xy) {
  float2 p = xy / u_res.y;
  float2 center = float2(0.5 * u_res.x / u_res.y, 0.5);
  float t = u_time * 0.55;
  float field = 0.0;
  for (int i = 0; i < 6; i++) {
    float fi = float(i);
    float2 c = center + float2(0.32 * sin(t * (0.7 + fi * 0.13) + fi * 1.7),
                               0.36 * cos(t * (0.6 + fi * 0.11) + fi * 2.3));
    float2 dd = p - c;
    field += (0.0035 + 0.0012 * fi) / dot(dd, dd);
  }
  half3 col = mix(c0, c3, half(fbm(p * 2.0 + t * 0.2) * 0.5));
  col = mix(col, c2, half(smoothstep(0.35, 0.9, field) * 0.75));
  col = mix(col, c1, half(smoothstep(0.95, 1.05, field)));
  return half4(grain(col, xy, 0.07), 1.0);
}`;

// 4. Op-art stripes: diagonal bands bent by sine waves and noise.
export const STRIPES = `${COMMON}
half4 main(float2 xy) {
  float2 p = (xy - 0.5 * u_res) / u_res.y;
  float ca = cos(0.5);
  float sa = sin(0.5);
  p = float2(ca * p.x - sa * p.y, sa * p.x + ca * p.y);
  float y = p.y + 0.09 * sin(p.x * 5.0 + u_time * 0.9) + 0.12 * fbm(p * 2.5 + u_time * 0.15);
  float s = fract(y * 9.0);
  half band = half(smoothstep(0.47, 0.5, s) - smoothstep(0.97, 1.0, s));
  half3 base = mix(c0, c3, half(smoothstep(-0.6, 0.6, p.x)));
  half3 col = mix(base, c1, band);
  col = mix(col, c2, half(smoothstep(0.35, 0.0, length(p - float2(0.1, -0.2))) * 0.8));
  return half4(grain(col, xy, 0.06), 1.0);
}`;

// 5. Level meters: a row of bars that rise and fall on their own, like a spectrum with no music in it.
export const BARS = `${COMMON}
half4 main(float2 xy) {
  float2 uv = xy / u_res;
  float n = 13.0;
  float i = floor(uv.x * n);
  float fx = fract(uv.x * n);
  float level = noise(float2(i * 0.61, u_time * 0.55 + i * 1.7));
  float h = 0.14 + 0.5 * level * (0.65 + 0.35 * sin(i * 0.9 + u_time * 0.6));
  float y = 1.0 - uv.y;
  float edge = 1.5 / u_res.y;
  float side = smoothstep(0.1, 0.14, fx) * (1.0 - smoothstep(0.86, 0.9, fx));
  float bar = side * (1.0 - smoothstep(h - edge, h + edge, y));
  half3 base = mix(c0, c3, half(smoothstep(0.0, 1.0, uv.y)));
  half3 lit = mix(c1, c2, half(clamp(y / max(h, 0.001), 0.0, 1.0)));
  half3 col = mix(base, lit, half(bar));
  // A faint echo of each bar above it, where the level just was.
  float ghost = side * (1.0 - smoothstep(h + 0.05 - edge, h + 0.05 + edge, y)) * (1.0 - bar);
  col = mix(col, c1, half(ghost * 0.16));
  return half4(grain(col, xy, 0.06), 1.0);
}`;

export type Palette = [string, string, string, string];

/** '#RRGGBB' -> [r, g, b] in 0..1, for half3 uniforms. */
export const rgb = (hex: string): [number, number, number] => {
  const n = parseInt(hex.slice(1), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
};
