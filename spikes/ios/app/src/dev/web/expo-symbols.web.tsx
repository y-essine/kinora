/**
 * SF Symbols in the browser: expo-symbols renders nothing on web, so Metro (scripts/kdev/metro-web.js)
 * swaps this in for it. A hand-drawn SVG stand-in per symbol the app uses; any other name gets a dot.
 */
import type { CSSProperties, ReactElement } from "react";

type Props = {
  name: string;
  size?: number;
  tintColor?: string;
  weight?: string;
  style?: unknown;
};

const FILL = { fill: 'currentColor', stroke: 'none' } as const;
const LINE = { fill: 'none', stroke: 'currentColor', strokeLinecap: 'round', strokeLinejoin: 'round' } as const;

const glyphs: Record<string, { w?: number; body: ReactElement }> = {
  'play.fill': { body: <path d="M7 4.6v14.8a1 1 0 0 0 1.5.9l12-7.4a1 1 0 0 0 0-1.7l-12-7.4A1 1 0 0 0 7 4.6z" {...FILL} /> },
  'pause.fill': {
    body: (
      <g {...FILL}>
        <rect x="5.5" y="4" width="4.5" height="16" rx="1.4" />
        <rect x="14" y="4" width="4.5" height="16" rx="1.4" />
      </g>
    ),
  },
  'forward.fill': {
    body: (
      <g {...FILL}>
        <path d="M2.5 5.6v12.8a.9.9 0 0 0 1.4.8l8.2-6.4a.9.9 0 0 0 0-1.4L3.9 4.8a.9.9 0 0 0-1.4.8z" />
        <path d="M12.5 5.6v12.8a.9.9 0 0 0 1.4.8l8.2-6.4a.9.9 0 0 0 0-1.4l-8.2-6.6a.9.9 0 0 0-1.4.8z" />
      </g>
    ),
  },
  'backward.fill': {
    body: (
      <g {...FILL} transform="translate(24 0) scale(-1 1)">
        <path d="M2.5 5.6v12.8a.9.9 0 0 0 1.4.8l8.2-6.4a.9.9 0 0 0 0-1.4L3.9 4.8a.9.9 0 0 0-1.4.8z" />
        <path d="M12.5 5.6v12.8a.9.9 0 0 0 1.4.8l8.2-6.4a.9.9 0 0 0 0-1.4l-8.2-6.6a.9.9 0 0 0-1.4.8z" />
      </g>
    ),
  },
  magnifyingglass: {
    body: (
      <g {...LINE} strokeWidth="2.4">
        <circle cx="10.5" cy="10.5" r="6.5" />
        <path d="M15.5 15.5L21 21" />
      </g>
    ),
  },
  'plus.magnifyingglass': {
    body: (
      <g {...LINE} strokeWidth="2.2">
        <circle cx="10.5" cy="10.5" r="6.5" />
        <path d="M15.5 15.5L21 21M10.5 7.5v6M7.5 10.5h6" />
      </g>
    ),
  },
  'minus.magnifyingglass': {
    body: (
      <g {...LINE} strokeWidth="2.2">
        <circle cx="10.5" cy="10.5" r="6.5" />
        <path d="M15.5 15.5L21 21M7.5 10.5h6" />
      </g>
    ),
  },
  plus: { body: <path d="M12 4.5v15M4.5 12h15" {...LINE} strokeWidth="2.6" /> },
  xmark: { body: <path d="M6 6l12 12M18 6L6 18" {...LINE} strokeWidth="2.6" /> },
  checkmark: { body: <path d="M5 12.5l4.5 4.5L19 7" {...LINE} strokeWidth="2.8" /> },
  'chevron.left': { body: <path d="M15 4.5L7.5 12l7.5 7.5" {...LINE} strokeWidth="2.8" /> },
  'chevron.down': { body: <path d="M4.5 9L12 16.5 19.5 9" {...LINE} strokeWidth="2.8" /> },
  'chevron.up': { body: <path d="M4.5 15L12 7.5 19.5 15" {...LINE} strokeWidth="2.8" /> },
  'line.3.horizontal': { body: <path d="M4 7h16M4 12h16M4 17h16" {...LINE} strokeWidth="2.4" /> },
  'list.bullet': {
    body: (
      <g>
        <path d="M9 7h11M9 12h11M9 17h11" {...LINE} strokeWidth="2.2" />
        <g {...FILL}>
          <circle cx="4.5" cy="7" r="1.4" />
          <circle cx="4.5" cy="12" r="1.4" />
          <circle cx="4.5" cy="17" r="1.4" />
        </g>
      </g>
    ),
  },
  infinity: {
    body: (
      <path
        d="M12 12c-1.6-2.4-3.2-4-5.2-4a4 4 0 0 0 0 8c2 0 3.6-1.6 5.2-4s3.2-4 5.2-4a4 4 0 0 1 0 8c-2 0-3.6-1.6-5.2-4z"
        {...LINE}
        strokeWidth="2.4"
      />
    ),
  },
  'person.crop.circle': {
    body: (
      <g {...LINE} strokeWidth="1.8">
        <circle cx="12" cy="12" r="9.5" />
        <circle cx="12" cy="9.6" r="3.2" />
        <path d="M5.8 18.6c1.4-2.6 3.6-3.8 6.2-3.8s4.8 1.2 6.2 3.8" />
      </g>
    ),
  },
  'person.crop.circle.fill': {
    body: (
      <g>
        <circle cx="12" cy="12" r="10" {...FILL} />
        <circle cx="12" cy="9.6" r="3.4" fill="#0A0A0B" />
        <path d="M5.2 18.4c1.5-2.8 3.8-4 6.8-4s5.3 1.2 6.8 4a9.6 9.6 0 0 1-13.6 0z" fill="#0A0A0B" />
      </g>
    ),
  },
};

export function SymbolView({ name, size = 20, tintColor = '#fff', style }: Props) {
  const glyph = glyphs[name] ?? { body: <circle cx="12" cy="12" r="3" {...FILL} /> };
  const css: CSSProperties = {
    width: size,
    height: size,
    color: tintColor,
    flexShrink: 0,
    display: 'block',
    ...(typeof style === 'object' && style ? (style as CSSProperties) : {}),
  };
  return (
    <svg viewBox="0 0 24 24" style={css} data-symbol={name} aria-hidden>
      {glyph.body}
    </svg>
  );
}

export type SymbolViewProps = Props;
