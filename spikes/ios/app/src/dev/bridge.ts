/**
 * The dev bridge: the app joins `kdev serve` (a small Node server on the laptop, port 8093) by
 * WebSocket, so the laptop can drive it: `kdev nav`, `kdev state`, `kdev logs`.
 *
 * - Only in dev: __DEV__, or a build whose bundle id ends in ".dev" ("Kinora Dev"), or on web a page
 *   opened with ?bridge=1. Anywhere else this does nothing at all.
 * - Commands: nav, state, press (a Press by its text), type (into a Field), tree (what can be pressed),
 *   reload (fresh JS from Metro), perf (timing spans, see perf.ts), eval (dev builds only, from the laptop
 *   that runs the bridge).
 * - Zero cost while the server is absent: one quiet connection attempt now and then (not in the
 *   background); console mirroring is only wired while connected.
 */
import { requireOptionalNativeModule } from 'expo';
import { AppState, NativeModules, Platform } from 'react-native';
import * as Kinora from '../../modules/kinora';
import { reloadAppAsync } from 'expo';
import type { Params } from './devNav';
import { markRoot, perfOp } from './perf';
import { press, tree, type } from './registry';

const PORT = 8093;
const RETRY_MS = [2000, 4000, 8000, 15000];

type DevInfo = { bundleId?: string; host?: string };
const native = requireOptionalNativeModule<{ devInfo?: () => DevInfo }>('Kinora');

/** ws:// address of the laptop's server, or null when this build should not connect. */
function target(): string | null {
  if (Platform.OS === 'web') {
    const flag = new URLSearchParams(location.search).get('bridge');
    return flag ? `ws://${flag === '1' ? location.hostname : flag}:${PORT}` : null;
  }
  let info: DevInfo = {};
  try {
    info = native?.devInfo?.() ?? {};
  } catch {}
  const dev = __DEV__ || !!info.bundleId?.endsWith('.dev');
  if (!dev) return null;
  // ip.txt's host (written by scripts/ios-install.sh), else the Metro host this bundle came from.
  const script: string = NativeModules.SourceCode?.scriptURL ?? '';
  const host = info.host || /^https?:\/\/([^:/]+)/.exec(script)?.[1];
  return host ? `ws://${host}:${PORT}` : null;
}

const LEVELS = ['log', 'info', 'warn', 'error', 'debug'] as const;

function text(arg: unknown): string {
  if (typeof arg === 'string') return arg;
  if (arg instanceof Error) return arg.stack ?? arg.message;
  try {
    return JSON.stringify(arg) ?? String(arg);
  } catch {
    return String(arg);
  }
}

/** Starts (and keeps) the connection; returns how to stop it. */
export function startBridge(navigate: (screen: string, params: Params) => boolean, screen: () => string | null): () => void {
  // Called from the root's first effect: the end of "app start" for `kdev perf`.
  markRoot();
  const url = target();
  if (!url) return () => {};

  let socket: WebSocket | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let tries = 0;
  let stopped = false;
  let restore: (() => void) | null = null;

  const send = (message: object) => {
    try {
      if (socket?.readyState === 1) socket.send(JSON.stringify(message));
    } catch {}
  };

  // Mirror the console to the laptop while connected (and put it back when not).
  function mirror(): () => void {
    const original: Record<string, (...args: unknown[]) => void> = {};
    let inside = false;
    for (const level of LEVELS) {
      original[level] = console[level].bind(console);
      console[level] = (...args: unknown[]) => {
        original[level](...args);
        if (inside) return;
        inside = true;
        try {
          send({ t: 'log', level, msg: args.map(text).join(' ').slice(0, 4000) });
        } finally {
          inside = false;
        }
      };
    }
    return () => {
      for (const level of LEVELS) console[level] = original[level];
    };
  }

  function state() {
    let decks: unknown = null;
    try {
      decks = Kinora.decks();
    } catch {}
    return { platform: Platform.OS, screen: screen(), snapshot: Kinora.snapshot(), decks };
  }

  function onMessage(raw: unknown) {
    let m: { t?: string; id?: number; screen?: string; params?: Params };
    try {
      m = JSON.parse(String(raw));
    } catch {
      return;
    }
    if (m.t === 'nav' && typeof m.screen === 'string') {
      const params: Params = {};
      for (const [k, v] of Object.entries(m.params ?? {})) params[k] = String(v);
      send({ t: 'ack', id: m.id, ok: navigate(m.screen, params) });
    } else if (m.t === 'state') {
      send({ t: 'state', id: m.id, state: state() });
    } else if (m.t === 'do') {
      const reply = (ok: boolean, value: unknown) => send({ t: 'result', id: m.id, ok, value });
      const d = m as unknown as { op: string; label?: string; nth?: number; field?: string; text?: string; submit?: boolean; code?: string; action?: string };
      try {
        if (d.op === 'press') reply(true, press(d.label ?? '', d.nth ?? 0));
        else if (d.op === 'type') reply(true, type(d.field ?? '', d.text ?? '', !!d.submit));
        else if (d.op === 'tree') reply(true, tree());
        else if (d.op === 'perf') reply(true, perfOp(d.action));
        else if (d.op === 'reload') {
          reply(true, 'reloading');
          setTimeout(() => reloadAppAsync('kdev reload'), 50);
        } else if (d.op === 'eval') {
          // eslint-disable-next-line no-new-func
          const f = new Function('Kinora', 'Platform', `return (async () => { ${d.code} })()`);
          Promise.resolve(f(Kinora, Platform)).then(
            (v) => reply(true, v === undefined ? null : JSON.parse(JSON.stringify(v) ?? 'null')),
            (e) => reply(false, String(e?.stack ?? e)),
          );
        } else reply(false, `unknown op ${d.op}`);
      } catch (e) {
        reply(false, String((e as Error)?.stack ?? e));
      }
    } else if (m.t === 'ping') {
      send({ t: 'pong' });
    }
  }

  function retry() {
    if (stopped) return;
    const wait = RETRY_MS[Math.min(tries, RETRY_MS.length - 1)];
    tries++;
    timer = setTimeout(connect, wait);
  }

  function connect() {
    timer = null;
    if (stopped) return;
    // Nothing to ask the laptop for while the app is in the background.
    if (Platform.OS !== 'web' && AppState.currentState !== 'active') return retry();
    let ws: WebSocket;
    try {
      ws = new WebSocket(url!);
    } catch {
      return retry();
    }
    socket = ws;
    ws.onopen = () => {
      tries = 0;
      restore = mirror();
      send({ t: 'hello', platform: Platform.OS, dev: __DEV__ });
    };
    ws.onmessage = (e) => onMessage(e.data);
    ws.onerror = () => {};
    ws.onclose = () => {
      restore?.();
      restore = null;
      socket = null;
      retry();
    };
  }

  const appState = Platform.OS === 'web' ? null : AppState.addEventListener('change', (s) => {
    if (s === 'active' && !socket && !timer) {
      tries = 0;
      connect();
    }
  });
  connect();

  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    appState?.remove();
    try {
      socket?.close();
    } catch {}
    restore?.();
  };
}
