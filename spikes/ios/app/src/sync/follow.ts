/**
 * Listen together, the guest's side: given what the host plays (its newest published state) and what
 * this phone plays, decide what to do so both are at the same place of the same song. Pure: no engine,
 * no clock of its own (every time comes in as server ms), so it runs in the simulation next to it
 * (follow.sim.mjs) exactly as on the phone.
 *
 * The rules that keep it calm:
 * - drift is the median of the last few engine reports, never one sample;
 * - nothing is measured for a moment after a seek (the engine is still landing);
 * - a seek aims ahead by how long seeks take on this phone, learned from where the last ones landed;
 * - corrections are spaced out, more so when they keep missing;
 * - once in sync, only a drift past OUT moves it again (inside it, it is left alone).
 */
import type { HostPlayback, HostTrack } from '../api/session';

export type OwnPlayback = {
  trackId: string | null;
  /** Seconds into it, true at `at`. */
  position: number;
  phase: 'idle' | 'starting' | 'playing' | 'paused' | 'mixing' | 'error';
  /** Server time (ms) of this sample. */
  at: number;
};

export type Action =
  | { do: 'load'; track: HostTrack }
  | { do: 'seek'; seconds: number }
  | { do: 'play' }
  | { do: 'pause' };

/**
 * waiting: nothing heard from the host yet · away: the host went quiet · idle: the host plays nothing ·
 * loading: getting the host's song · catching: on it, not at its place yet · synced · paused: the host paused.
 */
export type FollowStatus = 'waiting' | 'away' | 'idle' | 'loading' | 'catching' | 'synced' | 'paused';

export type Step = { actions: Action[]; status: FollowStatus; driftMs: number | null };

/** Seconds. */
export const TUNING = {
  /** In sync within this; past it, a correction. */
  out: 0.3,
  /** Right after loading or correcting, keep correcting down to this (a few tries), then leave it be. */
  tight: 0.12,
  tightTries: 3,
  /** While the host is mid-mix its song is stretched and positions are loose: only a real jump counts. */
  outMixing: 1.2,
  /** No measuring this long after a seek. */
  settle: 1.2,
  /** At least this long between corrections; grows by half each time one misses, up to the cap. */
  cooldown: 2.5,
  cooldownCap: 10,
  /** Engine reports in the median. */
  window: 5,
  /** A playing engine that has not reported for this long is stalled (buffering). */
  stalled: 1.5,
  /** The host publishes every two seconds: silent for this long, it is away. */
  away: 8,
  /** Ask for the song again if it has not arrived by then. */
  loadRetry: 15,
  /** This close to the end of the host's song, a different song here is not chased (the next one is about to come). */
  tail: 3,
  /** A first guess of how long a seek takes to be heard. */
  lead: 0.15,
  leadCap: 3,
};

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
};

/** Where the host is now. */
export function expectedPosition(host: HostPlayback, now: number): number {
  return host.playing ? host.position + ((now - host.at) / 1000) * (host.rate || 1) : host.position;
}

export class Follower {
  /** How long a seek takes to be heard on this phone (learned). */
  lead = TUNING.lead;
  private drifts: number[] = [];
  private lastSample = 0;
  private seekAt = -Infinity;
  /** A seek whose landing has not been measured yet. */
  private judging = false;
  private misses = 0;
  private tries = 0;
  private locked = false;
  private playAt = -Infinity;
  private loading: { id: string; at: number } | null = null;
  private trackId: string | null = null;

  /** Forget everything measured (the follower was off for a while). */
  reset() {
    this.drifts = [];
    this.seekAt = -Infinity;
    this.judging = false;
    this.misses = 0;
    this.tries = 0;
    this.locked = false;
    this.loading = null;
    this.trackId = null;
  }

  /**
   * `hostAge`: ms since the host's state arrived. `now`: server ms. Call it on every engine report
   * and a couple of times a second besides (so a silent engine or host is noticed).
   */
  step(host: HostPlayback | null, hostAge: number, own: OwnPlayback, now: number): Step {
    const actions: Action[] = [];
    const done = (status: FollowStatus, driftMs: number | null = null): Step => ({ actions, status, driftMs });
    if (!host) return done('waiting');
    if (hostAge > TUNING.away * 1000) return done('away');
    const track = host.track;
    if (!track) return done('idle');

    const expected = expectedPosition(host, now);
    const length = track.duration ?? 0;
    const ending = host.playing && length > 0 && expected > length - TUNING.tail;

    if (own.trackId !== track.id || own.phase === 'idle' || own.phase === 'error') {
      this.forget();
      // The host's song is about to end and this phone already moved on (or never had it): wait for the next.
      if (ending) return done('catching');
      if (!this.loading || this.loading.id !== track.id || now - this.loading.at > TUNING.loadRetry * 1000) {
        this.loading = { id: track.id, at: now };
        actions.push({ do: 'load', track });
      }
      return done('loading');
    }
    if (this.trackId !== track.id) {
      // Just arrived on the host's song: measure from scratch.
      this.forget();
      this.trackId = track.id;
    }
    this.loading = null;
    if (own.phase === 'starting') return done('loading');

    const ownPlaying = own.phase === 'playing' || own.phase === 'mixing';
    if (!host.playing) {
      if (ownPlaying) actions.push({ do: 'pause' });
      if (Math.abs(own.position - host.position) > TUNING.out && now - this.seekAt > 1000) {
        this.seekAt = now;
        this.judging = false;
        this.drifts = [];
        actions.push({ do: 'seek', seconds: Math.max(0, host.position) });
      }
      this.locked = false;
      return done('paused');
    }

    if (!ownPlaying) {
      if (now - this.playAt > 1500) {
        this.playAt = now;
        actions.push({ do: 'play' });
      }
      this.drifts = [];
      return done('catching');
    }
    if (ending) return done(this.locked ? 'synced' : 'catching', this.measured());

    const age = now - own.at;
    if (age > TUNING.stalled * 1000) {
      // Playing, but silent: buffering. Whatever was measured is stale.
      this.drifts = [];
      this.locked = false;
      return done('catching');
    }
    const settling = now - this.seekAt < TUNING.settle * 1000;
    if (!settling && own.at !== this.lastSample) {
      this.lastSample = own.at;
      this.drifts.push(own.position + age / 1000 - expected);
      if (this.drifts.length > TUNING.window) this.drifts.shift();
    }
    if (settling || this.drifts.length < 3) return done(this.locked ? 'synced' : 'catching', this.locked ? this.measured() : null);

    const drift = median(this.drifts);
    const off = Math.abs(drift);
    if (this.judging && this.drifts.length >= TUNING.window) {
      // Where the last seek landed says how long seeks take here.
      this.judging = false;
      if (off < 2) this.lead = Math.min(TUNING.leadCap, Math.max(0, this.lead - drift * 0.9));
      this.misses = off > TUNING.out ? this.misses + 1 : 0;
    }

    const out = host.mixing ? TUNING.outMixing : TUNING.out;
    const limit = this.locked || this.tries >= TUNING.tightTries || host.mixing ? out : TUNING.tight;
    if (off <= limit) {
      if (off <= out) {
        this.locked = true;
        this.misses = 0;
      }
      return done('synced', drift * 1000);
    }
    this.locked = false;
    const cooldown = Math.min(TUNING.cooldownCap, TUNING.cooldown * 1.5 ** this.misses);
    if (now - this.seekAt > cooldown * 1000 && this.drifts.length >= TUNING.window) {
      this.seekAt = now;
      this.judging = true;
      this.tries++;
      this.drifts = [];
      actions.push({ do: 'seek', seconds: Math.max(0, expected + this.lead) });
    }
    return done(off <= out ? 'synced' : 'catching', drift * 1000);
  }

  private measured(): number | null {
    return this.drifts.length >= 3 ? median(this.drifts) * 1000 : null;
  }

  private forget() {
    this.drifts = [];
    this.judging = false;
    this.tries = 0;
    this.misses = 0;
    this.locked = false;
    this.trackId = null;
    this.seekAt = -Infinity;
  }
}
