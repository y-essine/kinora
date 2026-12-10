import { apiBase, freshAccessToken } from '../api/client';
import type { SocketEvent } from './types';

/** Cloudflare closes a quiet WebSocket after 100 s. */
const PING_EVERY = 25_000;
const MAX_DELAY = 30_000;

export type SocketHandlers = {
  onEvent: (e: SocketEvent) => void;
  /** Each time the channel is live; `again` after a drop (the stores refetch what they may have missed). */
  onLive: (again: boolean) => void;
};
export type Socket = { stop: () => void };

/**
 * The account's realtime channel (`/v1/me/socket`), modelled on the session one (api/session.ts): says
 * hello with a fresh access token, pings, and reconnects by itself with a growing delay.
 */
export function openSocket(handlers: SocketHandlers): Socket {
  let ws: WebSocket | null = null;
  let stopped = false;
  let retry = 0;
  let wasLive = false;
  let pinger: ReturnType<typeof setInterval> | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const quiet = () => {
    if (pinger) clearInterval(pinger);
    if (timer) clearTimeout(timer);
    pinger = timer = null;
  };
  const again = () => {
    if (stopped) return;
    quiet();
    const delay = Math.min(MAX_DELAY, 1000 * 2 ** retry++) * (0.8 + Math.random() * 0.4);
    timer = setTimeout(() => void connect(), delay);
  };
  const connect = async () => {
    if (stopped) return;
    let token: string | null = null;
    try {
      token = await freshAccessToken();
    } catch {}
    if (stopped) return;
    if (!token) return again();
    const mine = new WebSocket(`${apiBase().replace(/^http/, 'ws')}/v1/me/socket`);
    ws = mine;
    mine.onopen = () => {
      mine.send(JSON.stringify({ t: 'hello', token }));
      pinger = setInterval(() => {
        if (mine.readyState === WebSocket.OPEN) mine.send(JSON.stringify({ t: 'ping' }));
      }, PING_EVERY);
    };
    mine.onmessage = (m) => {
      let e: SocketEvent;
      try {
        e = JSON.parse(String(m.data));
      } catch {
        return;
      }
      if (!e || typeof e !== 'object') return;
      if (e.t === 'ready') {
        // Signed in on the channel: it is live from here.
        retry = 0;
        handlers.onLive(wasLive);
        wasLive = true;
      } else if (e.t === 'error') {
        // Refused (a token that just expired): the server closes, and the next try takes a fresh one.
        mine.close();
      } else if (e.t !== 'pong') handlers.onEvent(e);
    };
    mine.onerror = () => {};
    mine.onclose = () => {
      if (ws !== mine) return;
      ws = null;
      again();
    };
  };
  void connect();

  return {
    stop() {
      stopped = true;
      quiet();
      const open = ws;
      ws = null;
      open?.close();
    },
  };
}
