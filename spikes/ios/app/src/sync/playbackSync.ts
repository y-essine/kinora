/**
 * Listen together: guests hear what the host hears, when the host hears it.
 *
 * The host's phone publishes what its engine plays (the shown song, its position, playing or not,
 * stamped with the server's clock) every two seconds and at once when that changes. A guest's phone
 * follows: it loads the host's song, seeks to where the host is and keeps correcting (src/sync/follow.ts
 * decides, this file carries it out on the engine). While it catches up its volume is ducked, and
 * its own DJ is told to cut instead of mixing so it never blends on its own.
 *
 * What is not accounted for: the delay of each phone's audio output (Bluetooth adds 100-300 ms).
 */
import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';
import type { Snapshot } from '../../modules/kinora';
import type { HostPlayback, HostTrack, LiveSession, Session } from '../api/session';
import { handedOver, holdDecks, shownTrack } from '../state/handover';
import { Follower, type Action, type FollowStatus, type OwnPlayback } from './follow';

export type SyncStatus = FollowStatus | 'off' | 'hosting' | 'unsupported';
export type SyncState = {
  role: 'host' | 'guest' | null;
  /** A guest's choice: follow the host, or play on its own. */
  following: boolean;
  status: SyncStatus;
  /** This phone's position minus the host's, in ms (negative: behind). Null while not measured. */
  driftMs: number | null;
  /** What the host plays. */
  track: HostTrack | null;
};
/** What the live view needs of it (the dev demo has a stand-in). */
export type Sync = { state: SyncState; subscribe(l: (s: SyncState) => void): () => void; setFollowing(on: boolean): void };

const PUBLISH_EVERY = 2000;
/** The host's position is this far from where its last state said it would be: it seeked. */
const JUMP = 0.35;
const DUCKED = 0.25;
const RESTORE = 'sync.restore';
type Restore = { master: number; fadeBars: number };

const playing = (s: Snapshot) => s.phase === 'playing' || s.phase === 'mixing';

export class PlaybackSync implements Sync {
  state: SyncState = { role: null, following: true, status: 'off', driftMs: null, track: null };
  private listeners = new Set<(s: SyncState) => void>();
  private cleanups: (() => void)[] = [];
  private stopped = false;

  // Host.
  private sent: HostPlayback | null = null;
  private sentAt = 0;
  private releaseDecks: (() => void) | null = null;

  // Guest.
  private follower = new Follower();
  private own: OwnPlayback | null = null;
  private restore: Restore | null = null;
  private ducked = false;
  private ramp: ReturnType<typeof setInterval> | null = null;
  private level = 1;
  private rampedAt = 0;
  private shownAt = 0;

  constructor(
    private live: LiveSession,
    private session: Session,
  ) {
    // A session that ended badly (the app was closed while a guest was ducked): put things back.
    const left = Kinora.kept<Restore>(RESTORE);
    if (left) this.putBack(left);
    if (session.mode !== 'listen') return;
    const role = () => {
      const you = live.state.you;
      if (!you || this.state.role) return;
      if (you === session.host) this.beHost();
      else this.beGuest();
    };
    this.cleanups.push(live.subscribe(role));
    this.cleanups.push(
      live.subscribe((s) => {
        if (s.status === 'closed') this.stop();
      }),
    );
    role();
  }

  subscribe(l: (s: SyncState) => void): () => void {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }

  setFollowing(on: boolean) {
    if (this.state.role !== 'guest' || on === this.state.following) return;
    if (on) {
      this.follower.reset();
      this.set({ following: true, status: 'waiting' });
      this.takeOver();
      this.guestStep();
    } else {
      this.handBack();
      this.set({ following: false, status: 'off', driftMs: null });
    }
  }

  stop() {
    if (this.stopped) return;
    this.stopped = true;
    this.cleanups.forEach((c) => c());
    this.cleanups = [];
    this.releaseDecks?.();
    this.releaseDecks = null;
    if (this.state.role === 'guest' && this.state.following) this.handBack();
  }

  private set(patch: Partial<SyncState>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((l) => l(this.state));
  }

  // ---- Host: publish what plays ----

  private beHost() {
    this.set({ role: 'host', status: 'hosting' });
    this.cleanups.push(Kinora.onChange((s) => this.hostReport(s)));
    // A paused engine says nothing: still tell the room every two seconds (and whoever just joined).
    const beat = setInterval(() => {
      if (Date.now() - this.sentAt >= PUBLISH_EVERY) this.hostReport(Kinora.snapshot());
    }, 500);
    this.cleanups.push(() => clearInterval(beat));
    this.hostReport(Kinora.snapshot());
  }

  private hostReport(snap: Snapshot | null) {
    if (!snap || this.stopped) return;
    const now = this.live.serverNow();
    const mixing = snap.phase === 'mixing';
    // The deck view (the incoming song's own position) is only needed, and only held, through a mix.
    if (mixing && !this.releaseDecks) this.releaseDecks = holdDecks();
    if (!mixing && this.releaseDecks) {
      this.releaseDecks();
      this.releaseDecks = null;
    }
    const track = shownTrack(snap);
    const over = handedOver(snap);
    const last = this.sent;
    const due = Date.now() - this.sentAt >= PUBLISH_EVERY;
    const changed = !last || last.track?.id !== track?.id || last.playing !== playing(snap) || last.mixing !== mixing;
    let position = snap.position;
    let rate = 1;
    if (over) {
      // After the handover the shown song is the incoming one, on its own deck: read it only when it will be sent.
      if (!due && !changed) return;
      const deck = Kinora.decks()?.decks.find((d) => d.role === 'incoming');
      if (!deck) return;
      position = deck.position;
      rate = deck.rate || 1;
    }
    const jumped = !!last && !changed && Math.abs(position - (last.playing ? last.position + ((now - last.at) / 1000) * last.rate : last.position)) > JUMP;
    if (!due && !changed && !jumped) return;
    const next: HostPlayback = {
      track: track ? { id: track.id, title: track.title, artist: track.artist, cover: track.cover, duration: track.duration } : null,
      position: Math.round(position * 1000) / 1000,
      playing: playing(snap),
      rate,
      mixing,
      at: now,
    };
    if (this.live.sendPlayback(next)) {
      this.sent = next;
      this.sentAt = Date.now();
    } else {
      this.sentAt = Date.now() - PUBLISH_EVERY + 500; // offline: try again in half a second
    }
    const status: SyncStatus = this.live.playbackSupported ? 'hosting' : 'unsupported';
    if (status !== this.state.status || next.track?.id !== this.state.track?.id) this.set({ status, track: next.track });
  }

  // ---- Guest: follow it ----

  private beGuest() {
    this.set({ role: 'guest', status: 'waiting' });
    this.cleanups.push(this.live.onHostPlayback(() => this.guestStep()));
    this.cleanups.push(
      Kinora.onChange((s) => {
        this.takeOwn(s);
        this.guestStep();
      }),
    );
    // The engine is silent while paused or stalled, and the host may go quiet: look twice a second anyway.
    const beat = setInterval(() => this.guestStep(), 500);
    this.cleanups.push(() => clearInterval(beat));
    this.takeOwn(Kinora.snapshot());
    if (this.state.following) this.takeOver();
    this.guestStep();
  }

  private takeOwn(snap: Snapshot | null) {
    if (!snap) return;
    // The slider still works while following: what the user sets is what comes back afterwards.
    if (this.restore && !this.ducked && !this.ramp && Date.now() - this.rampedAt > 800 && Math.abs(snap.master - this.restore.master) > 0.01) {
      this.restore = { ...this.restore, master: snap.master };
      Kinora.keep(RESTORE, this.restore);
    }
    this.own = { trackId: shownTrack(snap)?.id ?? null, position: snap.position, phase: snap.phase, at: this.live.serverNow() };
  }

  /** Following starts: this phone's DJ cuts (no mixes of its own), and what it was set to is remembered. */
  private takeOver() {
    const snap = Kinora.snapshot();
    if (!snap || this.restore) return;
    this.restore = { master: snap.master, fadeBars: snap.fade_bars };
    this.level = snap.master;
    Kinora.keep(RESTORE, this.restore);
    if (snap.fade_bars !== 0) Kinora.send({ cmd: 'fadeBars', bars: 0 });
  }

  /** Following ends: volume and mix length as they were. */
  private handBack() {
    if (this.ramp) clearInterval(this.ramp);
    this.ramp = null;
    this.ducked = false;
    if (this.restore) this.putBack(this.restore);
    this.restore = null;
  }

  private putBack(r: Restore) {
    const snap = Kinora.snapshot();
    if (snap) {
      if (Math.abs(snap.master - r.master) > 0.01) Kinora.send({ cmd: 'volume', level: r.master });
      if (snap.fade_bars === 0 && r.fadeBars !== 0) Kinora.send({ cmd: 'fadeBars', bars: r.fadeBars });
    }
    Kinora.keep(RESTORE, null);
  }

  private guestStep() {
    if (this.stopped || !this.state.following || !this.own) return;
    const host = this.live.hostPlayback;
    const now = this.live.serverNow();
    // A paused engine keeps its last sample; a playing one that stops reporting is caught by the follower.
    const step = this.follower.step(host, Date.now() - this.live.hostPlaybackAt, this.own, now);
    step.actions.forEach((a) => this.act(a));
    this.duck(step.status === 'loading' || step.status === 'catching');

    const drift = step.driftMs == null ? null : Math.round(step.driftMs / 10) * 10;
    const track = host?.track ?? null;
    const moved = step.status !== this.state.status || track?.id !== this.state.track?.id;
    // The number on screen changes once a second at most.
    if (moved || (drift !== this.state.driftMs && Date.now() - this.shownAt > 1000)) {
      this.shownAt = Date.now();
      this.set({ status: step.status, driftMs: drift, track });
    }
  }

  private act(a: Action) {
    switch (a.do) {
      case 'load': {
        const snap = Kinora.snapshot();
        const t = a.track;
        const has = !!snap && snap.phase !== 'idle' && !!snap.current;
        if (has)
          Kinora.send({
            cmd: 'playNow',
            item: { kind: 'video', iid: t.id, title: t.title, subtitle: t.artist, cover: t.cover ?? '', thumb: t.cover ?? '', seconds: t.duration ?? 0, badge: '', wide: false },
          });
        else Kinora.send({ cmd: 'start', seed: t.id });
        // A new session may come with the saved mix length: cut, as long as this phone follows.
        setTimeout(() => {
          if (!this.stopped && this.state.following && Kinora.snapshot()?.fade_bars) Kinora.send({ cmd: 'fadeBars', bars: 0 });
        }, 1500);
        break;
      }
      case 'seek':
        Kinora.send({ cmd: 'seek', seconds: a.seconds });
        break;
      case 'play':
        Kinora.send({ cmd: 'play' });
        break;
      case 'pause':
        Kinora.send({ cmd: 'pause' });
        break;
    }
  }

  /** Quieter while catching up, back when in sync: a short ramp, never a jump. */
  private duck(on: boolean) {
    if (on === this.ducked || !this.restore) return;
    this.ducked = on;
    const target = on ? this.restore.master * DUCKED : this.restore.master;
    if (this.ramp) clearInterval(this.ramp);
    const from = this.level;
    let i = 0;
    this.ramp = setInterval(() => {
      i++;
      this.level = from + ((target - from) * i) / 6;
      Kinora.send({ cmd: 'volume', level: this.level });
      if (i >= 6 && this.ramp) {
        clearInterval(this.ramp);
        this.ramp = null;
        this.rampedAt = Date.now();
      }
    }, 40);
  }
}

export function useSync(sync: Sync | null | undefined): SyncState | null {
  const [s, setS] = useState(sync?.state ?? null);
  useEffect(() => {
    setS(sync?.state ?? null);
    return sync?.subscribe(setS);
  }, [sync]);
  return s;
}

/** "40 ms", "1.2 s". */
export function driftText(ms: number): string {
  const off = Math.abs(ms);
  return off < 1000 ? `${Math.round(off / 10) * 10} ms` : `${(off / 1000).toFixed(1)} s`;
}
