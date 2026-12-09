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

/** A song as the host's state names it (the engine's TrackView). */
export type HostTrack = { id: string; title: string; artist: string; cover: string | null; duration: number | null };
/**
 * What the host's engine plays, as it publishes it every couple of seconds (and at once on a track
 * change, seek or pause). Relayed by the server, never stored. `at` is the server time (ms) at which
 * `position` was true; a guest's expected position now is `position + (serverNow - at) * rate`.
 */
export type HostPlayback = {
  track: HostTrack | null;
  /** Seconds into `track`. */
  position: number;
  playing: boolean;
  /** The track's speed (1, except while the host's DJ stretches it through a mix). */
  rate: number;
  /** The host is in the middle of a mix (positions are looser there). */
  mixing: boolean;
  at: number;
};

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
// Cloudflare drops a quiet WebSocket after 100 s; a ping every 10 s also keeps the clock fresh
// (phones' clocks wander by a few ms a minute, and playback sync wants them within ~20 ms).
const PING_EVERY = 10_000;
/** The clock comes from the quickest of the recent pings: the less time on the wire, the less it can be off. */
const CLOCK_SAMPLES = 12;
const CLOCK_SAMPLE_AGE = 120_000;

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
  private samples: { offset: number; rtt: number; at: number }[] = [];
  private listeners = new Set<(s: LiveState) => void>();
  private eventListeners = new Set<(e: SessionEvent) => void>();
  private hostListeners = new Set<(p: HostPlayback) => void>();
  private stateSentAt = 0;
  /** The host's newest playback state (kept out of `state`: it changes every two seconds). */
  hostPlayback: HostPlayback | null = null;
  /** When it arrived, on this phone's clock (ms). */
  hostPlaybackAt = 0;
  /** False once the server said it does not know playback states (an older server). */
  playbackSupported = true;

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

  /** The host publishes what its engine plays (relayed to everyone, not stored). */
  sendPlayback(body: HostPlayback): boolean {
    if (!this.playbackSupported || this.ws?.readyState !== WebSocket.OPEN) return false;
    this.stateSentAt = Date.now();
    this.ws.send(JSON.stringify({ t: 'state', body }));
    return true;
  }

  /** Every playback state of the host as it arrives (and the one given at connect). */
  onHostPlayback(l: (p: HostPlayback) => void): () => void {
    this.hostListeners.add(l);
    return () => this.hostListeners.delete(l);
  }

  private takePlayback(frame: unknown) {
    const body = (frame as { body?: HostPlayback } | null)?.body;
    if (!body || typeof body.position !== 'number' || typeof body.at !== 'number') return;
    this.hostPlayback = body;
    this.hostPlaybackAt = Date.now();
    this.hostListeners.forEach((l) => l(body));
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
      for (let i = 0; i < 6; i++) this.timers.push(setTimeout(() => this.ping(), i * 150));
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
        if (m.state) this.takePlayback(m.state);
        break;
      }
      case 'state':
        this.takePlayback(m);
        break;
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
        if (rtt < 0 || rtt > 5000) break; // the phone's clock was set meanwhile, or the answer is too old to mean much
        this.samples = [...this.samples, { rtt, offset: m.s - (m.c + rtt / 2), at: now }]
          .filter((s) => now - s.at < CLOCK_SAMPLE_AGE)
          .slice(-CLOCK_SAMPLES);
        const best = this.samples.reduce((a, b) => (b.rtt < a.rtt ? b : a));
        const offset = Math.round(best.offset);
        if (offset !== this.state.offset || best.rtt !== this.state.rtt) this.set({ offset, rtt: best.rtt });
        break;
      }
      case 'error':
        // A server from before playback states answers them with this: stop sending, say nothing.
        if (m.message === 'unknown message' && Date.now() - this.stateSentAt < 3000) this.playbackSupported = false;
        else this.set({ error: m.message });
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
