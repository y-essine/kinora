/**
 * What the dev bridge can touch: every Press (by its text or accessibility label) and every Field (by its
 * name or placeholder). `kdev tree` lists them, `kdev press TEXT` presses one, `kdev type FIELD TEXT` types.
 * Registered only in dev builds (see `devEnabled`); in the real app these are no-ops.
 */
import { requireOptionalNativeModule } from 'expo';
import { isValidElement, type ReactNode } from 'react';
import { Platform } from 'react-native';

const native = requireOptionalNativeModule<{ devInfo?: () => { bundleId?: string } }>('Kinora');

/** A dev build: Metro's dev mode, "Kinora Dev" (bundle id *.dev), or a web page with ?bridge. */
export const devEnabled: boolean = (() => {
  if (__DEV__) return true;
  if (Platform.OS === 'web') return typeof location !== 'undefined' && location.search.includes('bridge');
  try {
    return !!native?.devInfo?.()?.bundleId?.endsWith('.dev');
  } catch {
    return false;
  }
})();

type Pressable = { label: () => string; press: () => void };
type Field = { name: () => string; set: (text: string) => void; submit?: () => void };

const presses = new Set<Pressable>();
const fields = new Set<Field>();

export function registerPress(p: Pressable): () => void {
  if (!devEnabled) return () => {};
  presses.add(p);
  return () => presses.delete(p);
}

export function registerField(f: Field): () => void {
  if (!devEnabled) return () => {};
  fields.add(f);
  return () => fields.delete(f);
}

/** The visible text inside some React children (for a Press without an accessibility label). */
export function textOf(node: ReactNode): string {
  if (node == null || typeof node === 'boolean') return '';
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (Array.isArray(node)) return node.map(textOf).filter(Boolean).join(' ');
  if (isValidElement(node)) {
    const props = node.props as { children?: ReactNode; name?: string; accessibilityLabel?: string };
    if (props.accessibilityLabel) return props.accessibilityLabel;
    const inner = textOf(props.children);
    // An icon alone: its symbol name, so icon buttons can be pressed too ("kdev press play.fill").
    return inner || (typeof props.name === 'string' ? props.name : '');
  }
  return '';
}

const norm = (s: string) => s.toLowerCase().replace(/\s+/g, ' ').trim();

/** Exact match first, then the first that contains it; `nth` picks among several. */
function find<T>(items: T[], key: (t: T) => string, want: string, nth = 0): T | undefined {
  const w = norm(want);
  const exact = items.filter((i) => norm(key(i)) === w);
  const loose = exact.length ? exact : items.filter((i) => norm(key(i)).includes(w));
  return loose[nth];
}

export function press(label: string, nth = 0): string {
  const p = find([...presses], (x) => x.label(), label, nth);
  if (!p) return `no pressable matching "${label}"`;
  p.press();
  return `pressed "${p.label()}"`;
}

export function type(name: string, text: string, submit: boolean): string {
  const f = find([...fields], (x) => x.name(), name);
  if (!f) return `no field matching "${name}"`;
  f.set(text);
  if (submit) setTimeout(() => f.submit?.(), 50);
  return `typed into "${f.name()}"${submit ? ' and submitted' : ''}`;
}

export function tree(): { presses: string[]; fields: string[] } {
  return { presses: [...presses].map((p) => p.label() || '(unlabelled)'), fields: [...fields].map((f) => f.name()) };
}
