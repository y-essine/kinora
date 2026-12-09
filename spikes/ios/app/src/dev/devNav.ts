/**
 * Dev navigation: open any screen by name without tapping. A screen registers what "being shown"
 * means for it (`useDevScreens`), and something asks for it: the URL on web
 * (`?screen=player`, `?screen=search&q=house`) or `kdev nav` through the dev bridge (src/dev/bridge.ts).
 * Unknown screens are ignored. Nothing here runs unless one of those asks.
 *
 * With a new navigator (expo-router), register `router.push` handlers for its routes the same way.
 */
import { useEffect, useRef } from 'react';
import { Platform } from 'react-native';
import { startBridge } from './bridge';

export type Params = Record<string, string>;
type Handler = (params: Params) => void;

const handlers = new Map<string, Set<Handler>>();
let last: { screen: string; params: Params; at: number } | null = null;

/** The screen asked for last (what `kdev state` reports). */
export const currentScreen = () => last?.screen ?? null;

/** Shows `screen`; false when no screen of that name is registered. */
export function navigate(screen: string, params: Params = {}): boolean {
  const list = handlers.get(screen);
  if (!list || list.size === 0) return false;
  last = { screen, params, at: Date.now() };
  list.forEach((h) => h(params));
  return true;
}

function register(screen: string, handler: Handler): () => void {
  let list = handlers.get(screen);
  if (!list) handlers.set(screen, (list = new Set()));
  list.add(handler);
  // A screen that mounts because of the request that just came in still gets it.
  if (last && last.screen === screen && Date.now() - last.at < 2000) handler(last.params);
  return () => {
    list!.delete(handler);
  };
}

/** Registers handlers by screen name for as long as the component lives. */
export function useDevScreens(map: Record<string, Handler>) {
  const ref = useRef(map);
  ref.current = map;
  useEffect(() => {
    const offs = Object.keys(ref.current).map((name) => register(name, (p) => ref.current[name]?.(p)));
    return () => offs.forEach((off) => off());
  }, []);
}

/** Once, at the root: reads the URL on web and joins the dev bridge when there is one. */
export function useDevNav() {
  useEffect(() => {
    if (Platform.OS === 'web') {
      const query = new URLSearchParams(location.search);
      const screen = query.get('screen');
      if (screen) {
        const params: Params = {};
        query.forEach((value, key) => {
          if (key !== 'screen') params[key] = value;
        });
        navigate(screen, params);
      }
    }
    return startBridge(navigate, currentScreen);
  }, []);
}
