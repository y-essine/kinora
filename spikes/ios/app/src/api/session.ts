import { useEffect, useState } from 'react';
import { api, apiBase, freshAccessToken } from './client';

/**
 * Sessions (spikes/backend/src/sessions.rs): Remote (your own devices), Party (friends queue and vote),
 * Listen together (everyone hears the same mix). The server stores and relays an ordered event log;
 * the host's engine decides what plays, and every device carries it out itself.
 */

export type Mode = 'remote' | 'party' | 'listen';
export type Session = { id: string; code: string; mode: Mode; host: string; closed: boolean };
export type SessionInfo = Session & { members: string[]; online: string[]; names: Record<string, string> };
export type SessionEvent = { seq: number; author: string; body: { kind: string; [k: string]: unknown }; at: string };

export const createSession = (mode: Mode) => api<Session>('POST', '/v1/sessions', { mode });
export const joinSession = (code: string) => api<Session>('POST', '/v1/sessions/join', { code: code.trim().toUpperCase() });
export const sessionInfo = (id: string) => api<SessionInfo>('GET', `/v1/sessions/${id}`);
export const closeSession = (id: string) => api<Session>('POST', `/v1/sessions/${id}/close`);

export type LiveState = {
  status: 'connecting' | 'live' | 'offline' | 'closed';
  you: string | null;
  host: string | null;
  mode: Mode | null;
  /** Who is connected now. */
  online: string[];
  /** Members' names by id (their chosen name, else the start of their email). */
  names: Record<string, string>;
  /** Every event seen, in order (the last 500 at most). */
  events: SessionEvent[];
  /** Server clock minus this phone's, in ms (best of the recent pings). */
  offset: number;
  /** Round trip of that best ping, in ms. */
  rtt: number | null;
  error: string | null;
};

const KEEP_EVENTS = 500;
// Cloudflare drops a quiet WebSocket after 100 s; a ping every 25 s also keeps the clock fresh.
const PING_EVERY = 25_000;

/**
 * One session's live channel: reconnects by itself (catching up from the last seq), drops events seen
 * twice around a reconnect, and estimates the server clock from ping/pong.
 */
export class LiveSession {
  state: LiveState = {
    status: 'connecting',
    you: null,
    host: null,
    mode: null,
    online: [],
    names: {},
    events: [],
    offset: 0,
    rtt: null,
    error: null,
  };
  private ws: WebSocket | null = null;
  private lastSeq = 0;
  private stopped = false;
  private retry = 0;
  private timers: ReturnType<typeof setTimeout>[] = [];
  private pinger: ReturnType<typeof setInterval> | null = null;
  private samples: { offset: number; rtt: number }[] = [];
  private listeners = new Set<(s: LiveState) => void>();
  private eventListeners = new Set<(e: SessionEvent) => void>();

  constructor(readonly id: string) {
    void this.connect();
  }

  /** Server time now (ms since the epoch), for scheduling a mix on every phone at once. */
  serverNow(): number {
    return Date.now() + this.state.offset;
  }

  send(body: { kind: string; [k: string]: unknown }): boolean {
    if (this.ws?.readyState !== WebSocket.OPEN) return false;
    this.ws.send(JSON.stringify({ t: 'event', body }));
    return true;
  }

  subscribe(l: (s: LiveState) => void): () => void {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }

  /** Each new event once, in order (not the catch-up history given at connect). */
  onEvent(l: (e: SessionEvent) => void): () => void {
    this.eventListeners.add(l);
    return () => this.eventListeners.delete(l);
  }

  stop() {
    this.stopped = true;
    this.clearTimers();
    this.ws?.close();
    this.ws = null;
  }

  /** Names of members not known yet (someone new joined). */
  private async learnNames(ids: string[]) {
    if (ids.every((id) => id in this.state.names)) return;
    try {
      const info = await sessionInfo(this.id);
      this.set({ names: { ...this.state.names, ...info.names } });
    } catch {}
  }

  private set(patch: Partial<LiveState>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((l) => l(this.state));
  }

  private clearTimers() {
    this.timers.forEach(clearTimeout);
    this.timers = [];
    if (this.pinger) clearInterval(this.pinger);
    this.pinger = null;
  }

  private async connect() {
    if (this.stopped) return;
    this.set({ status: this.state.status === 'live' ? 'connecting' : this.state.status });
    let token: string | null;
    try {
      token = await freshAccessToken();
    } catch {
      token = null;
    }
    if (this.stopped) return;
    if (!token) return this.again('Signed out or offline');
    const url = `${apiBase().replace(/^http/, 'ws')}/v1/sessions/${this.id}/ws?token=${encodeURIComponent(token)}`;
    const ws = new WebSocket(url);
    this.ws = ws;
    ws.onopen = () => {
      this.retry = 0;
      ws.send(JSON.stringify({ t: 'hello', after: this.lastSeq }));
      // A quick burst for a good first clock estimate, then a steady ping.
      for (let i = 0; i < 5; i++) this.timers.push(setTimeout(() => this.ping(), i * 150));
      this.pinger = setInterval(() => this.ping(), PING_EVERY);
    };
    ws.onmessage = (m) => this.receive(String(m.data));
    ws.onerror = () => {};
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.clearTimers();
      if (this.state.status !== 'closed') this.again(null);
    };
  }

  private again(error: string | null) {
    if (this.stopped || this.state.status === 'closed') return;
    this.set({ status: 'offline', error });
    const delay = Math.min(8000, 500 * 2 ** this.retry++);
    this.timers.push(setTimeout(() => void this.connect(), delay));
  }

  private ping() {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ t: 'ping', c: Date.now() }));
  }

  private receive(text: string) {
    let m: Record<string, any>;
    try {
      m = JSON.parse(text);
    } catch {
      return;
    }
    switch (m.t) {
      case 'welcome': {
        const fresh = (m.events as SessionEvent[]).filter((e) => e.seq > this.lastSeq);
        this.lastSeq = Math.max(this.lastSeq, m.seq, ...fresh.map((e) => e.seq));
        this.set({
          status: 'live',
          error: null,
          you: m.you,
          host: m.host,
          mode: m.mode,
          online: m.members,
          events: [...this.state.events, ...fresh].slice(-KEEP_EVENTS),
        });
        void this.learnNames([...m.members, ...fresh.map((e) => e.author)]);
        break;
      }
      case 'event': {
        const e: SessionEvent = { seq: m.seq, author: m.author, body: m.body, at: m.at };
        if (e.seq <= this.lastSeq) return;
        this.lastSeq = e.seq;
        this.set({ events: [...this.state.events, e].slice(-KEEP_EVENTS) });
        this.eventListeners.forEach((l) => l(e));
        break;
      }
      case 'presence':
        this.set({ online: m.members });
        void this.learnNames(m.members);
        break;
      case 'pong': {
        const now = Date.now();
        const rtt = now - m.c;
        this.samples = [...this.samples, { rtt, offset: m.s - (m.c + rtt / 2) }].slice(-8);
        const best = this.samples.reduce((a, b) => (b.rtt < a.rtt ? b : a));
        this.set({ offset: Math.round(best.offset), rtt: best.rtt });
        break;
      }
      case 'error':
        this.set({ error: m.message });
        break;
      case 'closed':
        this.set({ status: 'closed' });
        this.stop();
        break;
    }
  }
}

/** The live state of a session's channel (null id: none). */
export function useLiveSession(live: LiveSession | null): LiveState | null {
  const [s, setS] = useState(live?.state ?? null);
  useEffect(() => {
    setS(live?.state ?? null);
    return live?.subscribe(setS);
  }, [live]);
  return s;
}
