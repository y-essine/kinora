import { requireOptionalNativeModule } from 'expo';
import { useEffect, useState } from 'react';
import type { AccentName } from '../ui/tokens';

/**
 * The app's icon: Mono (the default; iOS swaps it for Paper in Light mode by itself), Acid or Signal.
 * Through expo-alternate-app-icons, read as an optional module: a binary built before the package was
 * added and the web preview have none, and then the icon just can't be changed (`supported` is false).
 */
type Native = {
  supportsAlternateIcons?: boolean;
  getAppIconName(): string | null;
  setAlternateAppIcon(name: string | null): Promise<string | null>;
};

/** The alternate icons' names, as in app.json's expo-alternate-app-icons plugin. Mono is the primary icon: null. */
const NATIVE_NAME: Record<AccentName, string | null> = { mono: null, acid: 'Acid', signal: 'Signal' };

function load(): Native | null {
  try {
    return requireOptionalNativeModule<Native>('ExpoAlternateAppIcons');
  } catch {
    return null;
  }
}

const native = load();

function read(): AccentName {
  try {
    const name = native?.getAppIconName();
    return name === 'Acid' ? 'acid' : name === 'Signal' ? 'signal' : 'mono';
  } catch {
    return 'mono';
  }
}

export const appIconSupported: boolean = !!native && native.supportsAlternateIcons !== false;

let icon: AccentName = read();
const listeners = new Set<(i: AccentName) => void>();

/** Changes the icon (iOS shows its own "You have changed the icon" notice). Null when done, else why not. */
export async function setAppIcon(next: AccentName): Promise<string | null> {
  if (!native || !appIconSupported) return 'This build can’t change its icon.';
  if (next === icon) return null;
  try {
    await native.setAlternateAppIcon(NATIVE_NAME[next]);
  } catch (e) {
    return e instanceof Error && e.message ? e.message : 'The icon did not change.';
  }
  icon = next;
  listeners.forEach((l) => l(next));
  return null;
}

export function useAppIcon(): AccentName {
  const [i, setI] = useState(icon);
  useEffect(() => {
    listeners.add(setI);
    setI(icon);
    return () => {
      listeners.delete(setI);
    };
  }, []);
  return i;
}
