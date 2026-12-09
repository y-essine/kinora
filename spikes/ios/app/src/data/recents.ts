import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';

/** The searches that led to something played, newest first. Shared so Settings can clear what Search shows. */
const KEY = 'recent-searches';
const MAX = 12;

let recent: string[] = Kinora.kept<string[]>(KEY) ?? [];
const listeners = new Set<(r: string[]) => void>();

function save(next: string[]) {
  recent = next;
  Kinora.keep(KEY, next);
  listeners.forEach((l) => l(next));
}

export function rememberSearch(q: string) {
  if (!q) return;
  save([q, ...recent.filter((r) => r.toLowerCase() !== q.toLowerCase())].slice(0, MAX));
}

export const clearRecentSearches = () => save([]);

export function useRecentSearches(): string[] {
  const [r, setR] = useState(recent);
  useEffect(() => {
    listeners.add(setR);
    setR(recent);
    return () => {
      listeners.delete(setR);
    };
  }, []);
  return r;
}
