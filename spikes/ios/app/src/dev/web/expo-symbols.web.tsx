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
  'heart.fill': { body: <path d="M12 20.5s-8-4.9-8-11a4.5 4.5 0 0 1 8-2.8 4.5 4.5 0 0 1 8 2.8c0 6.1-8 11-8 11z" {...FILL} /> },
  'person.fill': { body: <g {...FILL}><circle cx="12" cy="8" r="4" /><path d="M4 20.5c0-4.4 3.6-7 8-7s8 2.6 8 7z" /></g> },
  person: { body: <g {...LINE} strokeWidth="1.8"><circle cx="12" cy="8" r="4" /><path d="M4 20.5c0-4.4 3.6-7 8-7s8 2.6 8 7z" /></g> },
  'slider.horizontal.3': { body: <g {...LINE} strokeWidth="1.8"><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></g> },
  'text.badge.plus': { body: <g {...LINE} strokeWidth="1.8"><path d="M4 7h10M4 12h10M4 17h7M18 14v6M15 17h6" /></g> },
  'clock.arrow.circlepath': { body: <g {...LINE} strokeWidth="1.8"><path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3M4.5 4v3.5H8" /><path d="M12 8v4.5l3 1.8" /></g> },
  'circle.lefthalf.filled': { body: <g><circle cx="12" cy="12" r="8" {...LINE} strokeWidth="1.8" /><path d="M12 4a8 8 0 0 0 0 16z" {...FILL} /></g> },
  'appletvremote.gen4': { body: <g {...LINE} strokeWidth="1.8"><rect x="7" y="2.5" width="10" height="19" rx="3" /><circle cx="12" cy="8" r="2" /></g> },
  'person.3': { body: <g {...LINE} strokeWidth="1.7"><circle cx="12" cy="8" r="3" /><circle cx="5" cy="10" r="2.2" /><circle cx="19" cy="10" r="2.2" /><path d="M7 19c0-3 2.2-5 5-5s5 2 5 5M1.5 18c0-2 1.4-3.5 3.5-3.5M22.5 18c0-2-1.4-3.5-3.5-3.5" /></g> },
  headphones: { body: <g {...LINE} strokeWidth="1.8"><path d="M4 15v-3a8 8 0 0 1 16 0v3" /><rect x="3" y="14" width="4" height="7" rx="1.5" /><rect x="17" y="14" width="4" height="7" rx="1.5" /></g> },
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
  'square.and.arrow.up': { body: <g {...LINE} strokeWidth="2"><path d="M12 15V3.5M8 7l4-4 4 4" /><path d="M8 10.5H6.5A1.5 1.5 0 0 0 5 12v7a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19v-7a1.5 1.5 0 0 0-1.5-1.5H16" /></g> },
  'arrow.counterclockwise': { body: <g {...LINE} strokeWidth="2.2"><path d="M5 12a7 7 0 1 0 2.2-5.1" /><path d="M4.5 4v3.6H8" /></g> },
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
  'chevron.right': { body: <path d="M9 4.5l7.5 7.5L9 19.5" {...LINE} strokeWidth="2.8" /> },
  gearshape: {
    body: (
      <g {...LINE} strokeWidth="1.8">
        <circle cx="12" cy="12" r="3.2" />
        <path d="M12 2.8l1.6 2.6 3-.6 1 2.9 2.9 1-.6 3 2.3 1.9-2.3 1.9.6 3-2.9 1-1 2.9-3-.6L12 23.2l-1.6-2.6-3 .6-1-2.9-2.9-1 .6-3L1.8 12.4l2.3-1.9-.6-3 2.9-1 1-2.9 3 .6z" transform="translate(1.2 1.2) scale(0.9)" />
      </g>
    ),
  },
  'play.rectangle.fill': {
    body: (
      <g>
        <rect x="2.5" y="5" width="19" height="14" rx="3.2" {...FILL} />
        <path d="M10 9v6l5.2-3z" fill="#0B0B0D" />
      </g>
    ),
  },
  'rectangle.portrait.and.arrow.right': {
    body: <path d="M13 4H7.5A1.5 1.5 0 0 0 6 5.5v13A1.5 1.5 0 0 0 7.5 20H13M11 12h10M17.5 8.5L21 12l-3.5 3.5" {...LINE} strokeWidth="1.8" />,
  },
  iphone: {
    body: (
      <g {...LINE} strokeWidth="1.8">
        <rect x="7" y="2.5" width="10" height="19" rx="2.6" />
        <path d="M10.8 5.2h2.4" />
      </g>
    ),
  },
  shuffle: { body: <path d="M3 7h3.5c5 0 6 10 11 10H21M3 17h3.5c1.6 0 2.8-1 3.8-2.4M21 7h-3.5c-1.6 0-2.8 1-3.8 2.4M18 4l3 3-3 3M18 14l3 3-3 3" {...LINE} strokeWidth="1.9" /> },
  // Social
  paperplane: { body: <path d="M21 3.5L10.5 14M21 3.5l-6.6 17-3.9-6.5L4 10.1z" {...LINE} strokeWidth="1.9" /> },
  'paperplane.fill': { body: <path d="M21.6 2.9a.6.6 0 0 0-.8-.5L2.9 9.5a.6.6 0 0 0 0 1.1l6.9 3 3 6.9a.6.6 0 0 0 1.1 0zM10.6 13.4l6.1-6.1" {...FILL} /> },
  'person.badge.plus': { body: <g {...LINE} strokeWidth="1.8"><circle cx="10" cy="8" r="4" /><path d="M2.5 20.5c0-4.2 3.3-7 7.5-7 1.4 0 2.7.3 3.8.9M19 14v6M16 17h6" /></g> },
  'person.2': { body: <g {...LINE} strokeWidth="1.8"><circle cx="9" cy="8.5" r="3.5" /><path d="M2.5 19.5c0-3.6 2.9-6 6.5-6s6.5 2.4 6.5 6" /><circle cx="17" cy="9.5" r="2.7" /><path d="M17.5 14c2.5.2 4.2 2 4.2 4.8" /></g> },
  'person.slash': { body: <g {...LINE} strokeWidth="1.8"><circle cx="12" cy="8" r="4" /><path d="M4 20.5c0-4.4 3.6-7 8-7s8 2.6 8 7M4 3l16 18" /></g> },
  'lock.fill': { body: <g><rect x="5" y="10.5" width="14" height="10.5" rx="2.6" {...FILL} /><path d="M8 11V7.5a4 4 0 0 1 8 0V11" {...LINE} strokeWidth="2.2" /></g> },
  globe: { body: <g {...LINE} strokeWidth="1.7"><circle cx="12" cy="12" r="9" /><path d="M3 12h18M12 3c2.8 3 2.8 15 0 18M12 3c-2.8 3-2.8 15 0 18" /></g> },
  'music.note': { body: <g><path d="M10 17.5V5.2l9-2v11.3" {...LINE} strokeWidth="2" /><ellipse cx="7.3" cy="17.8" rx="3" ry="2.4" {...FILL} /><ellipse cx="16.3" cy="14.8" rx="3" ry="2.4" {...FILL} /></g> },
  'arrow.up': { body: <path d="M12 20V4.5M5.5 11L12 4.5l6.5 6.5" {...LINE} strokeWidth="2.8" /> },
  'text.append': { body: <g {...LINE} strokeWidth="2"><path d="M4 6.5h16M4 11.5h16M4 16.5h8M18 14.5v6M15 17.5h6" /></g> },
  'text.line.first.and.arrowtriangle.forward': { body: <g><path d="M10 6.5h10M4 12h16M4 17.5h16" {...LINE} strokeWidth="2" /><path d="M3.5 3.8v5.4l4.3-2.7z" {...FILL} /></g> },
  ellipsis: { body: <g {...FILL}><circle cx="5" cy="12" r="1.9" /><circle cx="12" cy="12" r="1.9" /><circle cx="19" cy="12" r="1.9" /></g> },
  waveform: { body: <path d="M4 10v4M8 6.5v11M12 3.5v17M16 7.5v9M20 10v4" {...LINE} strokeWidth="2.2" /> },
  tray: { body: <g {...LINE} strokeWidth="1.8"><path d="M3.5 13.5l2.6-7.6A2 2 0 0 1 8 4.5h8a2 2 0 0 1 1.9 1.4l2.6 7.6v4a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" /><path d="M3.5 13.5H8a1 1 0 0 1 1 1 3 3 0 0 0 6 0 1 1 0 0 1 1-1h4.5" /></g> },
  'square.and.pencil': { body: <g {...LINE} strokeWidth="1.9"><path d="M11 5H6.5A2.5 2.5 0 0 0 4 7.5v10A2.5 2.5 0 0 0 6.5 20h10a2.5 2.5 0 0 0 2.5-2.5V13" /><path d="M9.5 14.5l.6-3L18.6 3a1.7 1.7 0 0 1 2.4 2.4l-8.5 8.5z" /></g> },
  'hand.raised': { body: <path d="M8 11.5V6a1.4 1.4 0 0 1 2.8 0v5M10.8 10.5V4.4a1.4 1.4 0 0 1 2.8 0v6.1M13.6 10.5V5.6a1.4 1.4 0 0 1 2.8 0v6.9M16.4 12.5V8.5a1.4 1.4 0 0 1 2.8 0v6.5c0 3.6-2.6 6.5-6.4 6.5-3 0-4.6-1.3-6-3.6l-2.6-4.3a1.4 1.4 0 0 1 2.3-1.6L8 13.5" {...LINE} strokeWidth="1.7" /> },
  'exclamationmark.circle.fill': { body: <g><circle cx="12" cy="12" r="10" {...FILL} /><path d="M12 7v6" stroke="#0B0B0D" strokeWidth="2.4" strokeLinecap="round" /><circle cx="12" cy="16.6" r="1.3" fill="#0B0B0D" /></g> },
  'wifi.slash': { body: <g {...LINE} strokeWidth="1.9"><path d="M2.5 9.5a14 14 0 0 1 19 0M6 13a9 9 0 0 1 12 0M9.3 16.3a4.2 4.2 0 0 1 5.4 0M4 3l16 18" /><circle cx="12" cy="19.3" r="0.8" /></g> },
  heart: { body: <path d="M12 20.5s-8-4.9-8-11a4.5 4.5 0 0 1 8-2.8 4.5 4.5 0 0 1 8 2.8c0 6.1-8 11-8 11z" {...LINE} strokeWidth="1.9" /> },
  'dot.radiowaves.left.and.right': { body: <g {...LINE} strokeWidth="1.9"><circle cx="12" cy="12" r="1.6" /><path d="M8 8a5.6 5.6 0 0 0 0 8M16 8a5.6 5.6 0 0 1 0 8M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14" /></g> },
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
